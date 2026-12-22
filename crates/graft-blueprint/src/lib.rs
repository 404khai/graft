//! Blueprints: the declarative recipe for a graft's environment.
//!
//! A Blueprint lives in `graft.toml` at the top of the repository. This
//! crate parses it. For now that means the `[[layer]]` entries used by the
//! layer cache, the `[sandbox]` table used by `graft run`, and the
//! `[blueprint.<name>]` tables that give a graft its own ports, services,
//! env files and environment (ADR 0015), with [`template`]s.
//!
//! ```toml
//! [[layer]]
//! path = "node_modules"                         # directory the build produces
//! inputs = ["package.json", "package-lock.json"] # files whose contents key it
//! build = "npm ci"                              # run in the graft's top level
//! toolchain = "node --version"                  # optional: output is part of the key
//!
//! [sandbox]
//! write = ["~/.cargo", "~/.npm"]  # extra writable paths for `graft run`
//!
//! [shell]
//! program = "bash"                # the shell every repository command runs under
//! ```
//!
//! Every error carries the file, line and column it refers to.

#![forbid(unsafe_code)]

use std::fmt;
use std::path::{Component, Path, PathBuf};

use serde::Deserialize;
use toml::Spanned;

mod blueprint;
mod starter;
mod suggest;
pub mod template;

pub use blueprint::{
    BlueprintSpec, EnvFileSpec, GRAFT_VARIABLES, PortSpec, ServiceKind, ServiceSpec,
    parse_blueprints, unknown_variable,
};
pub use starter::{RadarHint, init_template};
pub use suggest::{RadarSuggestion, append_radar_test, suggest_radar_test};

/// The Blueprint's file name, relative to the repository's top level.
pub const BLUEPRINT_FILE: &str = "graft.toml";

/// A `graft.toml` problem, located in the file.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub struct BlueprintError {
    /// The file, as given to the parser.
    pub file: String,
    /// 1-based line.
    pub line: usize,
    /// 1-based column, in characters.
    pub column: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for BlueprintError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.column, self.message
        )
    }
}

/// One `[[layer]]`: a directory tree built once per input hash and shared
/// by every graft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerSpec {
    /// Where the layer lives in a graft, relative to its top level.
    pub path: PathBuf,
    /// Files whose contents determine the layer, relative to the top level.
    pub inputs: Vec<PathBuf>,
    /// Shell command that produces `path`, run in the graft's top level.
    pub build: String,
    /// Optional shell command whose output is part of the key, such as
    /// `node --version`.
    pub toolchain: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    layer: Vec<RawLayer>,
    sandbox: Option<RawSandbox>,
    shell: Option<RawShell>,
    radar: Option<RawRadar>,
    integrate: Option<RawIntegrate>,
    #[serde(default)]
    blueprint: std::collections::BTreeMap<String, Spanned<blueprint::RawBlueprint>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawShell {
    program: Option<Spanned<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSandbox {
    #[serde(default)]
    write: Vec<Spanned<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRadar {
    test: Option<Spanned<String>>,
    timeout_secs: Option<Spanned<u64>>,
    shell: Option<Spanned<String>>,
}

/// The `[radar]` table: the fast test command Radar's behaviour checks run
/// in speculative merges (ADR 0016).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadarSpec {
    /// Shell command, run in a merged checkout's top level; `None` turns
    /// behaviour checks off.
    pub test: Option<String>,
    /// How long one run may take, in seconds.
    pub timeout_secs: u64,
    /// The shell that runs the check: a program name or an absolute path.
    /// `None` uses `bash` when it is on `PATH`, else `sh` (ADR 0053).
    pub shell: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawIntegrate {
    test: Option<Spanned<String>>,
    resolver: Option<Spanned<String>>,
    timeout_secs: Option<Spanned<u64>>,
    shell: Option<Spanned<String>>,
    mode: Option<Spanned<String>>,
    branch: Option<Spanned<String>>,
    remote: Option<Spanned<String>>,
    pr: Option<bool>,
    sidecars: Option<Spanned<String>>,
}

/// How `graft integrate` lands a graft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrateMode {
    /// Commits on the target branch.
    Commit,
    /// A branch `graft/<name>` in Root; the target is left alone.
    Branch,
    /// As [`IntegrateMode::Branch`], then pushed to `remote` (and a pull
    /// request opened with `gh` if `pr`). The only mode that uses the
    /// network; choosing it in graft.toml is the operator's consent.
    Push,
}

/// What `graft integrate` and `graft rebase` do with the sidecar files a
/// deletion leaves behind: `game/foo.gd` deleted, `game/foo.gd.uid` still
/// there (ADR 0054).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidecarPolicy {
    /// Delete them with the file they belong to.
    #[default]
    Drop,
    /// Keep them and list them in the landing's output.
    Report,
}

/// The `[integrate]` table (ADR 0017).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntegrateSpec {
    /// The test gate: a shell command run in the merged checkout.
    pub test: Option<String>,
    /// A command run when files still conflict after the structural merge.
    pub resolver: Option<String>,
    /// How long the gate or resolver may take, in seconds.
    pub timeout_secs: u64,
    /// The shell that runs the gate and the resolver: a program name or
    /// an absolute path. `None` uses `bash` when it is on `PATH`, else
    /// `sh` (ADR 0053).
    pub shell: Option<String>,
    /// Commit or branch.
    pub mode: IntegrateMode,
    /// The target branch, if not Root's current one.
    pub branch: Option<String>,
    /// The remote `push` mode pushes to.
    pub remote: String,
    /// Whether `push` mode opens a pull request.
    pub pr: bool,
    /// What a deletion does with the sidecar files beside it.
    pub sidecars: SidecarPolicy,
}

/// The `shell` key of a table that runs repository commands: one program
/// name or absolute path, never a shell command line of its own (ADR
/// 0053). `setting` names it as the operator writes it, for messages.
fn shell_program(
    at: &Locator<'_>,
    setting: &str,
    raw: Option<Spanned<String>>,
) -> Result<Option<String>, BlueprintError> {
    let Some(sh) = raw else {
        return Ok(None);
    };
    let name = sh.get_ref().trim();
    if name.is_empty() {
        return Err(at.error(sh.span().start, format!("{setting} must not be empty")));
    }
    if name.starts_with('-') {
        return Err(at.error(
            sh.span().start,
            format!("{setting} is a program name, not a shell option"),
        ));
    }
    if name.contains(char::is_whitespace) {
        return Err(at.error(
            sh.span().start,
            format!("{setting} {name:?} must be one program name or path, with no arguments"),
        ));
    }
    Ok(Some(name.to_owned()))
}

/// The `[shell]` table: the shell every repository command in
/// `graft.toml` runs under — layer `build` and `toolchain` commands,
/// blueprint `setup` commands, the Integrate gate and resolver, and
/// Radar's behaviour check (ADR 0055). `None` means `bash` when it is on
/// `PATH`, else `sh`.
///
/// # Errors
///
/// A [`BlueprintError`] for invalid TOML, unknown keys, a `[shell]` table
/// with no `program`, or a program that is empty, an option or a command
/// line.
pub fn parse_shell(text: &str, file: &str) -> Result<Option<String>, BlueprintError> {
    let at = Locator { file, text };
    global_shell(&at)
}

fn global_shell(at: &Locator<'_>) -> Result<Option<String>, BlueprintError> {
    let Some(raw) = parse_file(at)?.shell else {
        return Ok(None);
    };
    let Some(program) = raw.program else {
        return Err(at.error(0, "[shell] needs a program key, such as \"bash\""));
    };
    shell_program(at, "[shell] program", Some(program))
}

/// Parses the `[integrate]` table of a `graft.toml`.
///
/// # Errors
///
/// A [`BlueprintError`] for invalid TOML, unknown keys, empty commands, a
/// zero timeout, an unknown mode, an empty branch name or a shell that is
/// not a single program name.
pub fn parse_integrate(text: &str, file: &str) -> Result<IntegrateSpec, BlueprintError> {
    let at = Locator { file, text };
    let mut spec = IntegrateSpec {
        test: None,
        resolver: None,
        timeout_secs: DEFAULT_RADAR_TIMEOUT_SECS,
        shell: None,
        mode: IntegrateMode::Commit,
        branch: None,
        remote: "origin".to_owned(),
        pr: false,
        sidecars: SidecarPolicy::Drop,
    };
    // `[shell] program` is the repository's shell; `[integrate] shell`
    // narrows it for the gate and the resolver (ADR 0055).
    let shared = global_shell(&at)?;
    let Some(raw) = parse_file(&at)?.integrate else {
        spec.shell = shared;
        return Ok(spec);
    };
    let command =
        |c: Option<Spanned<String>>, what: &str| -> Result<Option<String>, BlueprintError> {
            match c {
                None => Ok(None),
                Some(c) if c.get_ref().trim().is_empty() => Err(at.error(
                    c.span().start,
                    format!("integrate {what} command must not be empty"),
                )),
                Some(c) => Ok(Some(c.get_ref().trim().to_owned())),
            }
        };
    spec.test = command(raw.test, "test")?;
    spec.resolver = command(raw.resolver, "resolver")?;
    spec.shell = shell_program(&at, "integrate shell", raw.shell)?.or(shared);
    if let Some(t) = raw.timeout_secs {
        if *t.get_ref() == 0 {
            return Err(at.error(t.span().start, "integrate timeout_secs must be at least 1"));
        }
        spec.timeout_secs = *t.get_ref();
    }
    if let Some(m) = raw.mode {
        spec.mode = match m.get_ref().as_str() {
            "commit" => IntegrateMode::Commit,
            "branch" => IntegrateMode::Branch,
            "push" => IntegrateMode::Push,
            other => {
                return Err(at.error(
                    m.span().start,
                    format!("integrate mode {other:?} must be \"commit\", \"branch\" or \"push\""),
                ));
            }
        };
    }
    if let Some(b) = raw.branch {
        let name = b.get_ref().trim();
        if name.is_empty()
            || name.starts_with('-')
            || name.contains("..")
            || name.contains(char::is_whitespace)
        {
            return Err(at.error(
                b.span().start,
                "integrate branch must be a plain branch name",
            ));
        }
        spec.branch = Some(name.to_owned());
    }
    if let Some(remote) = raw.remote {
        let name = remote.get_ref().trim();
        if name.is_empty() || name.starts_with('-') || name.contains(char::is_whitespace) {
            return Err(at.error(
                remote.span().start,
                "integrate remote must be a remote name or URL",
            ));
        }
        name.clone_into(&mut spec.remote);
    }
    spec.pr = raw.pr.unwrap_or(false);
    if spec.pr && spec.mode != IntegrateMode::Push {
        return Err(at.error(0, "integrate pr = true needs mode = \"push\""));
    }
    if let Some(s) = raw.sidecars {
        spec.sidecars = match s.get_ref().as_str() {
            "drop" => SidecarPolicy::Drop,
            "report" => SidecarPolicy::Report,
            other => {
                return Err(at.error(
                    s.span().start,
                    format!("integrate sidecars {other:?} must be \"drop\" or \"report\""),
                ));
            }
        };
    }
    Ok(spec)
}

/// Default for [`RadarSpec::timeout_secs`].
pub const DEFAULT_RADAR_TIMEOUT_SECS: u64 = 300;

/// Parses the `[radar]` table of a `graft.toml` (no test if absent).
///
/// # Errors
///
/// A [`BlueprintError`] for invalid TOML, unknown keys, an empty command or
/// a zero timeout.
pub fn parse_radar(text: &str, file: &str) -> Result<RadarSpec, BlueprintError> {
    let at = Locator { file, text };
    let raw = parse_file(&at)?.radar;
    let mut spec = RadarSpec {
        test: None,
        timeout_secs: DEFAULT_RADAR_TIMEOUT_SECS,
        shell: None,
    };
    // `[shell] program` is the repository's shell; `[radar] shell`
    // narrows it for the behaviour check (ADR 0055).
    let shared = global_shell(&at)?;
    let Some(raw) = raw else {
        spec.shell = shared;
        return Ok(spec);
    };
    if let Some(t) = raw.test {
        let cmd = t.get_ref().trim();
        if cmd.is_empty() {
            return Err(at.error(t.span().start, "radar test command must not be empty"));
        }
        spec.test = Some(cmd.to_owned());
    }
    if let Some(t) = raw.timeout_secs {
        if *t.get_ref() == 0 {
            return Err(at.error(t.span().start, "radar timeout_secs must be at least 1"));
        }
        spec.timeout_secs = *t.get_ref();
    }
    spec.shell = shell_program(&at, "radar shell", raw.shell)?.or(shared);
    Ok(spec)
}

/// The `[sandbox]` table: what `graft run` lets a command write besides its
/// graft (ADR 0014).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxSpec {
    /// Extra writable paths, as written: absolute, or starting with `~/`
    /// for the user's home directory. Expand them with [`expand_home`].
    pub write: Vec<String>,
}

/// `path` with a leading `~/` replaced by `home`.
#[must_use]
pub fn expand_home(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix("~/") {
        Some(rest) => home.join(rest),
        None => PathBuf::from(path),
    }
}

/// Checks a `[sandbox] write` entry.
fn sandbox_path(raw: &str) -> Result<(), &'static str> {
    let rest = if let Some(rest) = raw.strip_prefix("~/") {
        rest
    } else if let Some(rest) = raw.strip_prefix('/') {
        rest
    } else {
        return Err("must be absolute or start with ~/");
    };
    let rest = rest.trim_end_matches('/');
    if rest.is_empty() {
        return Err("must not be / or the whole home directory");
    }
    for segment in rest.split('/') {
        match segment {
            "." | ".." => return Err("must not contain . or .. components"),
            "" => return Err("must not contain empty components"),
            _ => {}
        }
    }
    Ok(())
}

fn parse_file(at: &Locator<'_>) -> Result<RawFile, BlueprintError> {
    toml::from_str(at.text).map_err(|e| {
        let offset = e.span().map_or(0, |s| s.start);
        at.error(offset, e.message().trim().to_owned())
    })
}

/// Parses the `[sandbox]` table of a `graft.toml` (empty if absent).
///
/// # Errors
///
/// A [`BlueprintError`] for invalid TOML, unknown keys, or paths that are
/// relative, `/`, `~`, contain `.`/`..`, or repeat.
pub fn parse_sandbox(text: &str, file: &str) -> Result<SandboxSpec, BlueprintError> {
    let at = Locator { file, text };
    let Some(raw) = parse_file(&at)?.sandbox else {
        return Ok(SandboxSpec::default());
    };
    let mut write = Vec::new();
    for w in raw.write {
        let path = w.get_ref().clone();
        sandbox_path(&path)
            .map_err(|why| at.error(w.span().start, format!("sandbox write path {why}")))?;
        if write.contains(&path) {
            return Err(at.error(w.span().start, "duplicate sandbox write path"));
        }
        write.push(path);
    }
    Ok(SandboxSpec { write })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLayer {
    path: Spanned<String>,
    inputs: Spanned<Vec<Spanned<String>>>,
    build: Spanned<String>,
    toolchain: Option<Spanned<String>>,
}

struct Locator<'a> {
    file: &'a str,
    text: &'a str,
}

impl Locator<'_> {
    fn error(&self, offset: usize, message: impl Into<String>) -> BlueprintError {
        let before = &self.text[..offset.min(self.text.len())];
        let line = before.matches('\n').count() + 1;
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        let column = before[line_start..].chars().count() + 1;
        BlueprintError {
            file: self.file.to_owned(),
            line,
            column,
            message: message.into(),
        }
    }
}

/// A relative path made only of normal components, none of them `.git`,
/// as layer paths must be.
///
/// # Errors
///
/// Why `raw` is not one, e.g. `"must not contain . or .. components"`.
pub fn safe_relative(raw: &str) -> Result<PathBuf, &'static str> {
    if raw.is_empty() {
        return Err("must not be empty");
    }
    let path = Path::new(raw);
    if path.is_absolute() {
        return Err("must be relative to the repository's top level");
    }
    // `Path::components` silently drops inner `.` and empty segments, so
    // check the text itself first.
    for segment in raw.trim_end_matches('/').split('/') {
        match segment {
            "." | ".." => return Err("must not contain . or .. components"),
            "" => return Err("must not contain empty components"),
            _ => {}
        }
    }
    for component in path.components() {
        match component {
            Component::Normal(c) if c.eq_ignore_ascii_case(".git") => {
                return Err("must not be inside .git");
            }
            Component::Normal(_) => {}
            Component::CurDir | Component::ParentDir => {
                return Err("must not contain . or .. components");
            }
            Component::RootDir | Component::Prefix(_) => {
                return Err("must be relative to the repository's top level");
            }
        }
    }
    Ok(path.components().collect())
}

/// Parses the `[[layer]]` entries of a `graft.toml`.
///
/// `file` names the file in error messages.
///
/// # Errors
///
/// A [`BlueprintError`] for invalid TOML, unknown keys, unsafe paths, empty
/// commands, duplicate inputs, or layers that overlap.
pub fn parse_layers(text: &str, file: &str) -> Result<Vec<LayerSpec>, BlueprintError> {
    let at = Locator { file, text };
    let raw = parse_file(&at)?;

    let mut layers: Vec<(LayerSpec, usize)> = Vec::new();
    for layer in raw.layer {
        let path = safe_relative(layer.path.get_ref())
            .map_err(|why| at.error(layer.path.span().start, format!("layer path {why}")))?;

        if layer.inputs.get_ref().is_empty() {
            return Err(at.error(
                layer.inputs.span().start,
                "layer inputs must list at least one file",
            ));
        }
        let mut inputs: Vec<PathBuf> = Vec::new();
        for input in layer.inputs.get_ref() {
            let p = safe_relative(input.get_ref())
                .map_err(|why| at.error(input.span().start, format!("layer input {why}")))?;
            if p.starts_with(&path) {
                return Err(at.error(
                    input.span().start,
                    "a layer input must not be inside the layer it builds",
                ));
            }
            if inputs.contains(&p) {
                return Err(at.error(input.span().start, "duplicate layer input"));
            }
            inputs.push(p);
        }

        let command = |s: &Spanned<String>, what: &str| {
            let trimmed = s.get_ref().trim();
            if trimmed.is_empty() {
                Err(at.error(
                    s.span().start,
                    format!("layer {what} command must not be empty"),
                ))
            } else {
                Ok(trimmed.to_owned())
            }
        };
        let build = command(&layer.build, "build")?;
        let toolchain = layer
            .toolchain
            .as_ref()
            .map(|t| command(t, "toolchain"))
            .transpose()?;

        for (other, _) in &layers {
            if other.path.starts_with(&path) || path.starts_with(&other.path) {
                return Err(at.error(
                    layer.path.span().start,
                    format!(
                        "layer {} overlaps layer {}",
                        path.display(),
                        other.path.display()
                    ),
                ));
            }
        }
        layers.push((
            LayerSpec {
                path,
                inputs,
                build,
                toolchain,
            },
            layer.path.span().start,
        ));
    }
    Ok(layers.into_iter().map(|(l, _)| l).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn err(text: &str) -> BlueprintError {
        parse_layers(text, "graft.toml").unwrap_err()
    }

    #[test]
    fn parses_the_integrate_table() {
        let s = parse_integrate(
            "[integrate]\ntest = \"make test\"\nresolver = \"fix\"\ntimeout_secs = 9\nshell = \"bash\"\nmode = \"branch\"\nbranch = \"main\"\n",
            "graft.toml",
        )
        .unwrap();
        assert_eq!(s.test.as_deref(), Some("make test"));
        assert_eq!(s.resolver.as_deref(), Some("fix"));
        assert_eq!(s.shell.as_deref(), Some("bash"));
        assert_eq!(
            (s.timeout_secs, s.mode, s.branch.as_deref()),
            (9, IntegrateMode::Branch, Some("main"))
        );
        let p = parse_integrate(
            "[integrate]\nmode = \"push\"\nremote = \"upstream\"\npr = true\n",
            "graft.toml",
        )
        .unwrap();
        assert_eq!(
            (p.mode, p.remote.as_str(), p.pr),
            (IntegrateMode::Push, "upstream", true)
        );
        assert!(parse_integrate("[integrate]\npr = true\n", "graft.toml").is_err());
        let d = parse_integrate("", "graft.toml").unwrap();
        assert_eq!(
            (d.test, d.mode, d.branch, d.shell),
            (None, IntegrateMode::Commit, None, None)
        );
        assert_eq!(
            parse_integrate("[integrate]\nshell = \" /opt/bash \"\n", "graft.toml")
                .unwrap()
                .shell
                .as_deref(),
            Some("/opt/bash")
        );
        assert_eq!(d.sidecars, SidecarPolicy::Drop);
        assert_eq!(
            parse_integrate("[integrate]\nsidecars = \"report\"\n", "graft.toml")
                .unwrap()
                .sidecars,
            SidecarPolicy::Report
        );
        let e = parse_integrate("[integrate]\nsidecars = \"keep\"\n", "graft.toml").unwrap_err();
        assert!(e.message.contains("sidecars"), "{e}");
        for (bad, needle) in [
            ("mode = \"rebase\"", "mode"),
            ("test = \" \"", "test command"),
            ("branch = \"a..b\"", "branch"),
            ("timeout_secs = 0", "timeout"),
            ("shell = \"\"", "must not be empty"),
            ("shell = \"-x\"", "not a shell option"),
            ("shell = \"bash -x\"", "no arguments"),
            ("tset = \"x\"", "unknown field"),
        ] {
            let e = parse_integrate(&format!("[integrate]\n{bad}\n"), "graft.toml").unwrap_err();
            assert!(e.message.contains(needle), "{bad}: {e}");
            assert_eq!(e.line, 2, "{bad}");
        }
    }

    #[test]
    fn parses_the_radar_table() {
        let r = parse_radar(
            "[radar]\ntest = \" cargo test -q \"\ntimeout_secs = 60\n",
            "graft.toml",
        )
        .unwrap();
        assert_eq!(
            (r.test.as_deref(), r.timeout_secs),
            (Some("cargo test -q"), 60)
        );
        let r = parse_radar("", "graft.toml").unwrap();
        assert_eq!((r.test, r.timeout_secs), (None, DEFAULT_RADAR_TIMEOUT_SECS));
        let e = parse_radar("[radar]\ntest = \"\"\n", "graft.toml").unwrap_err();
        assert_eq!((e.line, e.column), (2, 8));
        assert!(parse_radar("[radar]\ntimeout_secs = 0\n", "graft.toml").is_err());
        assert!(parse_radar("[radar]\ntets = \"x\"\n", "graft.toml").is_err());
    }

    #[test]
    fn parses_the_shell_table() {
        assert_eq!(parse_shell("", "graft.toml").unwrap(), None);
        assert_eq!(
            parse_shell("[shell]\nprogram = \" bash \"\n", "graft.toml")
                .unwrap()
                .as_deref(),
            Some("bash")
        );
        // One shell for every repository command, narrowed per table.
        let text = "[shell]\nprogram = \"bash\"\n\n[radar]\ntest = \"t\"\nshell = \"zsh\"\n";
        assert_eq!(
            parse_shell(text, "graft.toml").unwrap().as_deref(),
            Some("bash")
        );
        assert_eq!(
            parse_radar(text, "graft.toml").unwrap().shell.as_deref(),
            Some("zsh")
        );
        assert_eq!(
            parse_integrate("[shell]\nprogram = \"bash\"\n", "graft.toml")
                .unwrap()
                .shell
                .as_deref(),
            Some("bash")
        );
        for (text, line, needle) in [
            ("[shell]\nprogram = \"\"\n", 2, "must not be empty"),
            ("[shell]\nprogram = \"-x\"\n", 2, "not a shell option"),
            ("[shell]\nprogram = \"bash -x\"\n", 2, "no arguments"),
            ("[shell]\n\nprogam = \"zsh\"\n", 3, "unknown field"),
            ("[shell]\n", 1, "needs a program key"),
        ] {
            let e = parse_shell(text, "graft.toml").unwrap_err();
            assert_eq!(e.line, line, "{text}: {e}");
            assert!(e.message.contains(needle), "{text}: {e}");
        }
    }

    #[test]
    fn parses_the_sandbox_table() {
        let text = "[[layer]]\npath = \"n\"\ninputs = [\"a\"]\nbuild = \"b\"\n\n[sandbox]\nwrite = [\"~/.cargo\", \"/opt/cache/\"]\n";
        assert_eq!(
            parse_sandbox(text, "graft.toml").unwrap().write,
            ["~/.cargo", "/opt/cache/"]
        );
        assert_eq!(parse_layers(text, "graft.toml").unwrap().len(), 1);
        assert_eq!(
            parse_sandbox("", "graft.toml").unwrap(),
            SandboxSpec::default()
        );
        for bad in ["rel", "/", "~", "~/", "/a/../b", "~/./x", "//x", "/a//b"] {
            let e = parse_sandbox(&format!("[sandbox]\nwrite = [\"{bad}\"]\n"), "graft.toml")
                .unwrap_err();
            assert_eq!((e.line, e.column), (2, 10), "{bad}: {e}");
            assert!(e.message.starts_with("sandbox write path"), "{bad}: {e}");
        }
        let e = parse_sandbox("[sandbox]\nwrite = [\"/a\", \"/a\"]\n", "graft.toml").unwrap_err();
        assert!(e.message.contains("duplicate"), "{e}");
        let e = parse_sandbox("[sandbox]\nwirte = []\n", "graft.toml").unwrap_err();
        assert!(e.message.contains("unknown field"), "{e}");
        assert_eq!(
            expand_home("~/.npm", Path::new("/home/u")),
            PathBuf::from("/home/u/.npm")
        );
        assert_eq!(
            expand_home("/opt", Path::new("/home/u")),
            PathBuf::from("/opt")
        );
    }

    #[test]
    fn parses_layers() {
        let layers = parse_layers(
            r#"
[[layer]]
path = "node_modules"
inputs = ["package.json", "package-lock.json"]
build = "npm ci"
toolchain = "node --version"

[[layer]]
path = "target"
inputs = ["Cargo.lock"]
build = "  cargo build  "
"#,
            "graft.toml",
        )
        .unwrap();
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].path, Path::new("node_modules"));
        assert_eq!(
            layers[0].inputs,
            [Path::new("package.json"), Path::new("package-lock.json")]
        );
        assert_eq!(layers[0].toolchain.as_deref(), Some("node --version"));
        assert_eq!(layers[1].build, "cargo build");
        assert_eq!(layers[1].toolchain, None);
    }

    #[test]
    fn an_empty_file_has_no_layers() {
        assert_eq!(parse_layers("", "graft.toml").unwrap(), Vec::new());
    }

    #[test]
    fn syntax_errors_have_file_line_and_column() {
        let e = err("[[layer]]\npath = \"x\"\ninputs = [\"a\"\n");
        assert_eq!((e.file.as_str(), e.line), ("graft.toml", 3), "{e}");
        assert!(e.to_string().starts_with("graft.toml:3:"), "{e}");
    }

    #[test]
    fn unknown_keys_are_rejected_where_they_are() {
        let e = err("[[layer]]\npath = \"x\"\ninputs = [\"a\"]\nbuild = \"b\"\nbiuld = \"c\"\n");
        assert_eq!(e.line, 5, "{e}");
        assert!(e.message.contains("biuld"), "{e}");
        let e = err("[blueprnt.web]\n");
        assert!(e.message.contains("blueprnt"), "{e}");
    }

    #[test]
    fn missing_fields_are_reported() {
        let e = err("[[layer]]\npath = \"x\"\nbuild = \"b\"\n");
        assert!(e.message.contains("inputs"), "{e}");
    }

    #[test]
    fn unsafe_paths_are_rejected_at_their_position() {
        for (bad, why) in [
            ("/abs", "relative"),
            ("../up", ". or .."),
            ("a/./b", ". or .."),
            ("a//b", "empty components"),
            (".git/x", ".git"),
            (".GIT", ".git"),
            ("", "empty"),
        ] {
            let e = err(&format!(
                "[[layer]]\npath = \"{bad}\"\ninputs = [\"a\"]\nbuild = \"b\"\n"
            ));
            assert_eq!((e.line, e.column), (2, 8), "{bad}: {e}");
            assert!(e.message.contains(why), "{bad}: {e}");
            let e = err(&format!(
                "[[layer]]\npath = \"x\"\ninputs = [\"ok\", \"{bad}\"]\nbuild = \"b\"\n"
            ));
            assert_eq!(e.line, 3, "{bad}: {e}");
            assert!(e.message.starts_with("layer input"), "{bad}: {e}");
        }
    }

    #[test]
    fn semantic_errors() {
        let base = |inputs: &str, build: &str| {
            format!("[[layer]]\npath = \"node_modules\"\ninputs = {inputs}\nbuild = \"{build}\"\n")
        };
        assert!(err(&base("[]", "b")).message.contains("at least one"));
        assert!(
            err(&base("[\"a\", \"a\"]", "b"))
                .message
                .contains("duplicate")
        );
        assert!(
            err(&base("[\"node_modules/x\"]", "b"))
                .message
                .contains("inside the layer")
        );
        let e = err(&base("[\"a\"]", "   "));
        assert_eq!(e.line, 4, "{e}");
        assert!(e.message.contains("build command must not be empty"), "{e}");
    }

    #[test]
    fn overlapping_layers_are_rejected() {
        let e = err(
            "[[layer]]\npath = \"a\"\ninputs = [\"x\"]\nbuild = \"b\"\n\n[[layer]]\npath = \"a/b\"\ninputs = [\"x\"]\nbuild = \"b\"\n",
        );
        assert_eq!(e.line, 7, "{e}");
        assert!(e.message.contains("overlaps"), "{e}");
    }
}
