//! `graft doctor`: report whether this host can run grafts.
//!
//! Doctor is read-only apart from the reflink probe, which creates and
//! removes a hidden scratch directory on the repository's filesystem (inside
//! `.git` when it is a directory, so `git status` never sees it).

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use graft_core::{CopyWarning, GraftHome, HomeSource};
use graft_fs::{Availability, FsType};

use crate::{Environment, Output};

/// Arguments for `graft doctor`.
#[derive(Debug, clap::Args)]
pub(crate) struct Args {
    /// Directory to check, usually inside the repository that will become a
    /// Root. Defaults to the current directory.
    path: Option<PathBuf>,
    /// Print the report as JSON.
    #[arg(long)]
    json: bool,
    /// Also write a diagnostics bundle for a bug report: this report plus
    /// Roots, recent graftd log lines and crash files, as one JSON file
    /// (secret-looking values redacted). Defaults to
    /// `$GRAFT_HOME/reports/report-<time>.json`.
    #[arg(long)]
    report: bool,
    /// Write the bundle to this file (or directory) instead; implies
    /// `--report`.
    #[arg(long, value_name = "FILE")]
    report_to: Option<PathBuf>,
    /// Skip the space accounting, which walks every Root, graft and layer
    /// (slow for a large tree).
    #[arg(long)]
    no_space: bool,
}

/// Doctor's findings, as text rows and as JSON fields.
#[derive(Default)]
struct Report {
    text: String,
    fields: serde_json::Map<String, serde_json::Value>,
}

impl Report {
    /// Adds a row: a fixed-width label column then the value; `key` names
    /// it in the JSON.
    fn row(&mut self, key: &str, label: &str, value: impl std::fmt::Display) {
        let value = value.to_string();
        let _ = writeln!(self.text, "{label:<14}{value}");
        self.fields.insert(key.to_owned(), value.into());
    }
}

/// The repository (or plain directory) doctor inspected.
struct Target {
    /// Canonical path to the repository's top level, or the directory itself.
    top: PathBuf,
    /// Whether a `.git` entry was found at `top`.
    is_git: bool,
    /// Where to run the reflink probe.
    probe_dir: PathBuf,
}

/// Walks up from `start` to the first directory containing `.git`.
fn find_target(start: &Path) -> std::io::Result<Target> {
    let start = start.canonicalize()?;
    for dir in start.ancestors() {
        let dot_git = dir.join(".git");
        if let Ok(meta) = std::fs::symlink_metadata(&dot_git) {
            let probe_dir = if meta.is_dir() {
                dot_git
            } else {
                dir.to_owned()
            };
            return Ok(Target {
                top: dir.to_owned(),
                is_git: true,
                probe_dir,
            });
        }
    }
    Ok(Target {
        top: start.clone(),
        is_git: false,
        probe_dir: start,
    })
}

/// The closest ancestor of `path` (or `path` itself) that exists.
fn existing_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors().find(|p| p.exists())
}

fn describe(a: &Availability) -> String {
    match a {
        Availability::Available { detail } => format!("available ({detail})"),
        Availability::Unavailable { reason } => format!("unavailable ({reason})"),
    }
}

fn describe_reflink(result: &std::io::Result<bool>, fs: Option<&FsType>) -> String {
    let mechanism = graft_fs::REFLINK_MECHANISM.unwrap_or("none");
    match result {
        Ok(true) => format!("supported ({mechanism})"),
        Ok(false) => "not supported (grafts will copy files instead)".to_owned(),
        Err(e) => {
            let hint = match fs.and_then(FsType::reflink_expected) {
                Some(true) => format!(
                    "; {} normally supports reflinks",
                    fs.map_or("", FsType::name)
                ),
                _ => String::new(),
            };
            format!("unknown (probe failed: {e}{hint})")
        }
    }
}

/// How often `graft new` warns about copying instead of reflinking.
fn describe_copy_warning(mode: CopyWarning) -> &'static str {
    match mode {
        CopyWarning::Once => {
            "once per Root and reason, then only in `graft new`'s counts ([fs] copy_warning)"
        }
        CopyWarning::Always => "on every graft that copies files ([fs] copy_warning)",
        CopyWarning::Never => "off; `graft new`'s counts still show copies ([fs] copy_warning)",
    }
}

/// Runs doctor, writes the bundle if asked, and returns the output and exit
/// code. The exit code is failure only for problems that will stop Graft
/// from working (an unusable `$GRAFT_HOME`, an invalid config, a path that
/// cannot be inspected), not for missing optional capabilities such as
/// reflinks or FUSE.
///
/// # Errors
///
/// If `--report` was given and the bundle cannot be written.
pub(crate) fn run(args: &Args, env: &Environment) -> anyhow::Result<(Output, ExitCode)> {
    let (mut report, healthy) = inspect(args, env);
    report.fields.insert("healthy".to_owned(), healthy.into());
    let code = if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    };
    if args.report || args.report_to.is_some() {
        let dest = args.report_to.as_deref();
        let path = crate::diagnostics::write_bundle(dest, env, &report.fields)?;
        let _ = writeln!(
            report.text,
            "\nreport written to {}\nread it before sharing it: it names paths on this machine",
            path.display()
        );
        report
            .fields
            .insert("report".to_owned(), path.display().to_string().into());
    }
    let Report { text, fields } = report;
    Ok((
        Output::stdout(text).json_if(args.json, || fields.into()),
        code,
    ))
}

/// Gathers doctor's findings; the flag is false when Graft cannot work.
fn inspect(args: &Args, env: &Environment) -> (Report, bool) {
    let mut out = Report::default();
    let mut healthy = true;

    let _ = writeln!(out.text, "graft {}\n", env!("CARGO_PKG_VERSION"));
    out.fields
        .insert("version".to_owned(), env!("CARGO_PKG_VERSION").into());
    out.row(
        "platform",
        "platform",
        format_args!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
    );

    let start = args.path.clone().unwrap_or_else(|| PathBuf::from("."));
    let target = match find_target(&start) {
        Ok(t) => Some(t),
        Err(e) => {
            healthy = false;
            out.row(
                "repository",
                "repository",
                format_args!("error: cannot inspect {}: {e}", start.display()),
            );
            None
        }
    };

    if let Some(t) = &target {
        let kind = if t.is_git {
            ""
        } else {
            " (not a git repository; checked this directory)"
        };
        out.row(
            "repository",
            "repository",
            format_args!("{}{kind}", t.top.display()),
        );
        let repo_fs = report_fs(&mut out, "repository_filesystem", &t.top);
        let reflink = graft_fs::probe_reflink(&t.probe_dir);
        out.row(
            "reflink",
            "  reflink",
            describe_reflink(&reflink, repo_fs.as_ref()),
        );
        report_deps(&mut out, &t.top);
    }

    let repo = target.as_ref().map(|t| t.top.as_path());
    match &env.home {
        Ok(home) => report_home(&mut out, home, repo),
        Err(e) => {
            healthy = false;
            out.row("graft_home", "graft home", format_args!("error: {e}"));
        }
    }
    if !report_config(&mut out, env) {
        healthy = false;
    }

    let unreadable_target = match &env.home {
        Ok(home) => report_registry(&mut out, home, repo, args.no_space),
        Err(_) => false,
    };
    if unreadable_target {
        healthy = false;
    }

    out.row("fuse", "fuse", describe(&graft_fs::fuse_availability()));
    let backing = if graft_fs::backing_enabled() {
        "root's working tree, when the file hashes to its blob (GRAFT_FS_BACKING=off disables)"
    } else {
        "off (GRAFT_FS_BACKING): every file comes from the object store"
    };
    out.row("backing", "graft reads", backing);
    out.row(
        "nfs_client",
        "nfs client",
        describe(&graft_fs::nfs_client_availability()),
    );

    let sandbox = match graft_sandbox::mechanism() {
        (m, Ok(())) => format!("available ({m})"),
        (m, Err(why)) => format!("unavailable ({m}: {why}); graft run will refuse to start"),
    };
    out.row("sandbox", "sandbox", sandbox);
    (out, healthy)
}

/// Where config was loaded from, and how `graft new` warns about copies.
/// Returns whether the config is usable (invalid config is unhealthy).
fn report_config(out: &mut Report, env: &Environment) -> bool {
    let (Ok(home), Some(config)) = (&env.home, &env.config) else {
        return true;
    };
    let path = home.config_file();
    let status = match config {
        Ok(_) if path.is_file() => "loaded".to_owned(),
        Ok(_) => "not present, using defaults".to_owned(),
        Err(e) => format!("error: {e}"),
    };
    let ok = config.is_ok();
    out.row(
        "config",
        "config",
        format_args!("{} ({status})", path.display()),
    );
    if let Ok(c) = config {
        out.row(
            "copy_warning",
            "  copy warn",
            describe_copy_warning(c.fs.copy_warning),
        );
    }
    ok
}

/// The dependency trees under `top`, each package manager's store and
/// whether a graft there will keep the tree trusted (ADR 0084).
fn report_deps(out: &mut Report, top: &Path) {
    let trees = crate::deps::scan(top);
    out.row("deps", "deps", crate::deps::describe(&trees, top));
    out.fields
        .insert("dependency_trees".to_owned(), crate::deps::json(&trees));
    if let Some(line) = crate::outside_deps::describe(top) {
        out.row("outside_deps", "  path deps", line);
    }
}

/// Every Root this host knows: its schema state, then what it and its
/// grafts occupy. Returns whether the Root doctor was asked about cannot be
/// opened by this build.
fn report_registry(
    out: &mut Report,
    home: &GraftHome,
    target: Option<&Path>,
    no_space: bool,
) -> bool {
    let unreadable = report_roots(out, home, target);
    report_space(out, home, no_space);
    unreadable
}

/// What every Root's database says about its schema, read without opening
/// (and so without migrating) any of them. Returns whether the Root of the
/// repository doctor was asked about is one this graft cannot open, which is
/// a problem that stops Graft working there.
fn report_roots(out: &mut Report, home: &GraftHome, target: Option<&Path>) -> bool {
    let supported = graft_store::SCHEMA_VERSION;
    let roots = match graft_store::inspect_roots(home) {
        Ok(roots) => roots,
        Err(e) => {
            out.row("roots", "roots", format_args!("error: {e}"));
            return false;
        }
    };
    let _ = writeln!(
        out.text,
        "{:<14}{}",
        "roots",
        match roots.len() {
            0 => "none registered; run `graft init` in a repository".to_owned(),
            1 => format!("1 registered; this graft writes schema v{supported}"),
            n => format!("{n} registered; this graft writes schema v{supported}"),
        }
    );
    let mut fields = Vec::new();
    let mut broken_target = false;
    for root in &roots {
        // The Root doctor was asked about, or one under the directory it was
        // pointed at: either way, Graft cannot work on what was asked about.
        let is_target = target.is_some_and(|target| {
            root.path
                .as_deref()
                .is_some_and(|path| path.starts_with(target))
        });
        let _ = writeln!(out.text, "  root        {}", describe_root(root, supported));
        let readable = matches!(
            root.standing(),
            Some(graft_store::Standing::Current | graft_store::Standing::Older)
        );
        if is_target && !readable {
            broken_target = true;
        }
        fields.push(serde_json::json!({
            "id": root.id.map(|id| id.to_string()),
            "path": root.path.as_ref().map(|p| p.display().to_string()),
            "schema_version": root.found,
            "supported_schema_version": supported,
            "standing": crate::diagnostics::standing(root.found),
            "written_by": root.written_by(),
            "written_at": root.writer.as_ref().and_then(|w| w.opened.clone()),
            "error": root.error,
            "database": root.database().display().to_string(),
        }));
    }
    out.fields.insert("roots".to_owned(), fields.into());
    broken_target
}

/// One Root's line, and how its schema compares with this graft.
fn describe_root(root: &graft_store::RootSchema, supported: u32) -> String {
    let name = root.path.as_ref().map_or_else(
        || root.dir.display().to_string(),
        |p| p.display().to_string(),
    );
    let writer = match root.written_by() {
        Some(version) => format!("written by graft {version}"),
        None => "no writing graft recorded".to_owned(),
    };
    let writer = match root.writer.as_ref().and_then(|w| w.opened.as_deref()) {
        Some(opened) => format!("{writer}, last opened {opened}"),
        None => writer,
    };
    match root.standing() {
        Some(graft_store::Standing::Current) => {
            format!("{name}: schema v{supported}, current ({writer})")
        }
        Some(graft_store::Standing::Older) => {
            let found = root.found.unwrap_or_default();
            let loses = match root.written_by() {
                Some(v) if v != env!("CARGO_PKG_VERSION") => {
                    format!("graft {v} will no longer be able to open it")
                }
                _ => "older grafts will no longer be able to open it".to_owned(),
            };
            format!(
                "{name}: schema v{found}, older than this graft's v{supported}; the next command \
                 that opens it migrates it, one way ({loses}): {writer}"
            )
        }
        Some(graft_store::Standing::Newer) => {
            let found = root.found.unwrap_or_default();
            format!(
                "{name}: schema v{found}, newer than this graft's v{supported}; this graft cannot \
                 open it ({writer}); upgrade graft"
            )
        }
        None => format!(
            "{name}: cannot read {}: {}",
            root.database().display(),
            root.error.as_deref().unwrap_or("unknown error")
        ),
    }
}

/// What every Root and its grafts occupy, graft by graft, and which of
/// those bytes pruning a graft would free (ADR 0085).
fn report_space(out: &mut Report, home: &GraftHome, skip: bool) {
    if skip {
        out.row(
            "space",
            "space",
            "not measured (--no-space); `graft ls` shows each graft's disk use",
        );
        return;
    }
    let roots = match graft_store::inspect_roots(home) {
        Ok(roots) => roots,
        Err(e) => {
            out.row("space", "space", format_args!("error: {e}"));
            return;
        }
    };
    let now = graft_core::Timestamp::now().as_millis();
    let mut json = Vec::new();
    for root in &roots {
        let space = crate::space::measure(root);
        let rendered = crate::space::render(root, &space, now);
        out.text.push_str(&rendered.text);
        json.push(rendered.json);
    }
    if roots.is_empty() {
        out.row("space", "space", "no Root registered, so no graft data");
    }
    out.fields.insert("space".to_owned(), json.into());
}

fn report_fs(out: &mut Report, key: &str, path: &Path) -> Option<FsType> {
    match graft_fs::filesystem_type(path) {
        Ok(fs) => {
            out.row(key, "  filesystem", &fs);
            Some(fs)
        }
        Err(e) => {
            out.row(key, "  filesystem", format_args!("unknown ({e})"));
            None
        }
    }
}

fn report_home(out: &mut Report, home: &GraftHome, repo: Option<&Path>) {
    let source = match home.source() {
        HomeSource::Env => "from $GRAFT_HOME",
        HomeSource::PlatformDefault => "default",
        HomeSource::LegacyDefault => "default before 0.2, kept because it exists",
    };
    let exists = if home.path().is_dir() {
        "exists"
    } else {
        "not created yet"
    };
    out.row(
        "graft_home",
        "graft home",
        format_args!("{} ({source}, {exists})", home.path().display()),
    );
    if home.path().to_string_lossy().contains(char::is_whitespace) {
        // ADR 0022: the macOS default has a space; scripts must quote.
        out.row(
            "graft_home_spaces",
            "  spaces",
            "graft paths contain a space: some build tools reject paths with spaces, so quote \
             them in scripts (cd \"$(graft path NAME)\") and set GRAFT_HOME to a path without one",
        );
    }

    // Graft never creates $GRAFT_HOME just to inspect it; measure the
    // filesystem it will be created on instead.
    let Some(existing) = existing_ancestor(home.path()) else {
        out.row(
            "graft_home_filesystem",
            "  filesystem",
            "unknown (no existing ancestor)",
        );
        return;
    };
    report_fs(out, "graft_home_filesystem", existing);
    if let Some(repo) = repo {
        let same = match graft_fs::same_filesystem(existing, repo) {
            Ok(true) => "yes".to_owned(),
            Ok(false) => {
                "no (reflinks cannot cross filesystems; grafts will copy files)".to_owned()
            }
            Err(e) => format!("unknown ({e})"),
        };
        out.row("same_filesystem", "  same fs", same);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_repository_top_from_a_subdirectory() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        std::fs::create_dir_all(top.join(".git")).unwrap();
        std::fs::create_dir_all(top.join("src/deep")).unwrap();
        let t = find_target(&top.join("src/deep")).unwrap();
        assert!(t.is_git);
        assert_eq!(t.top, top);
        assert_eq!(t.probe_dir, top.join(".git"));
    }

    #[test]
    fn a_dot_git_file_probes_in_the_top_level() {
        let dir = tempfile::tempdir().unwrap();
        let top = dir.path().canonicalize().unwrap();
        std::fs::write(top.join(".git"), "gitdir: elsewhere\n").unwrap();
        let t = find_target(&top).unwrap();
        assert!(t.is_git);
        assert_eq!(t.probe_dir, top);
    }

    #[test]
    fn existing_ancestor_skips_missing_components() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("a/b/c");
        assert_eq!(existing_ancestor(&missing), Some(dir.path()));
    }

    #[test]
    fn reflink_descriptions() {
        assert!(describe_reflink(&Ok(true), None).starts_with("supported"));
        assert!(describe_reflink(&Ok(false), None).starts_with("not supported"));
        let err = Err(std::io::Error::other("boom"));
        let text = describe_reflink(&err, Some(&FsType::Apfs));
        assert!(
            text.contains("boom") && text.contains("apfs normally"),
            "{text}"
        );
    }
}
