//! `graft init` and `graft root`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context;
use graft_blueprint::{BLUEPRINT_FILE, append_radar_test, parse_radar, suggest_radar_test};
use graft_core::GraftState;
use graft_root::Repo;
use graft_store::{Registration, registry};

use crate::{Environment, Output};

/// Arguments for `graft init`.
#[derive(Debug, clap::Args)]
pub(crate) struct InitArgs {
    /// A path inside the repository to register. Defaults to the current
    /// directory.
    path: Option<PathBuf>,
    /// Add a `[radar] test` to graft.toml so `graft radar --check` runs
    /// behaviour checks: `--radar` uses the command detected from the
    /// project type (Cargo, Go, package.json, pytest), `--radar=CMD` uses
    /// CMD. Without it, init only prints the suggestion. Approve the
    /// command with `graft trust` before it runs.
    #[arg(long, value_name = "CMD", num_args = 0..=1, require_equals = true, default_missing_value = "")]
    radar: Option<String>,
    /// Print JSON: `{root, path, registered, radar}` (`registered` is false
    /// when the repository already was a Root; `radar` is the `[radar]
    /// test` found, suggested or written).
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft root`.
#[derive(Debug, clap::Args)]
pub(crate) struct RootArgs {
    /// A path inside the repository. Defaults to the current directory.
    path: Option<PathBuf>,
}

fn discover(path: Option<&PathBuf>, env: &Environment) -> anyhow::Result<Repo> {
    let start = path.map_or_else(|| env.start(), PathBuf::as_path);
    Ok(Repo::discover(start)?)
}

fn row(out: &mut String, label: &str, value: impl std::fmt::Display) {
    let _ = writeln!(out, "{label:<14}{value}");
}

/// Registers the repository as a Root. Running it again is a no-op.
pub(crate) fn init(args: &InitArgs, env: &Environment) -> anyhow::Result<Output> {
    let home = env.require_home()?;
    let repo = discover(args.path.as_ref(), env)?;
    let (record, _store, registration) =
        registry::register(home, &repo).context("registering the Root")?;
    let created = matches!(registration, Registration::Created);
    let text = match registration {
        Registration::Created => format!(
            "Registered Root {} for {}\n",
            record.id,
            record.path.display()
        ),
        Registration::Existing if record.path != *repo.workdir().to_owned().as_path() => format!(
            "{} is part of Root {} ({}), as a worktree or an adopted graft\n",
            repo.workdir().display(),
            record.id,
            record.path.display()
        ),
        Registration::Existing => format!(
            "{} is already registered as Root {}\n",
            record.path.display(),
            record.id
        ),
    };
    let radar = radar_setup(repo.workdir(), args.radar.as_deref())?;
    let text = text + &radar.text;
    Ok(Output::stdout(text).json_if(args.json, || {
        serde_json::json!({
            "root": record.id.to_string(),
            "path": record.path,
            "registered": created,
            "radar": radar.json,
        })
    }))
}

/// What `graft init` says and did about `[radar] test`.
struct RadarSetup {
    text: String,
    json: serde_json::Value,
}

fn indented(snippet: &str) -> String {
    snippet.lines().fold(String::new(), |mut out, l| {
        let _ = writeln!(out, "    {l}");
        out
    })
}

/// Reports the `[radar] test` in graft.toml at `top`, suggests one for the
/// detected project type, and writes it only when `--radar` asks to.
fn radar_setup(top: &Path, write: Option<&str>) -> anyhow::Result<RadarSetup> {
    let file = top.join(BLUEPRINT_FILE);
    let existing = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", file.display())),
    };
    let spec = match parse_radar(&existing, BLUEPRINT_FILE) {
        Ok(spec) => spec,
        Err(e) if write.is_some() => return Err(e.into()),
        Err(_) => {
            return Ok(RadarSetup {
                text: String::new(),
                json: serde_json::Value::Null,
            });
        }
    };
    if let Some(test) = spec.test {
        let text = if write.is_some() {
            format!("graft.toml already has a [radar] test (`{test}`); left unchanged\n")
        } else {
            String::new()
        };
        return Ok(RadarSetup {
            text,
            json: serde_json::json!({"test": test, "written": false}),
        });
    }
    let read = |f: &str| std::fs::read_to_string(top.join(f)).ok();
    let detected = suggest_radar_test(read);
    let project = detected.as_ref().map(|s| s.project);
    let Some(cmd) = write else {
        let text = match &detected {
            Some(s) => format!(
                "Radar behaviour checks are off. For this {} project, `graft init --radar` adds to graft.toml:\n{}",
                s.project,
                indented(&s.snippet())
            ),
            None => "Radar behaviour checks are off; `graft init --radar=\"<fast test command>\"` adds a [radar] test to graft.toml\n".to_owned(),
        };
        return Ok(RadarSetup {
            text,
            json: serde_json::json!({
                "test": null,
                "suggested": detected.as_ref().map(|s| &s.test),
                "project": project,
                "written": false,
            }),
        });
    };
    let test = if cmd.trim().is_empty() {
        let Some(s) = &detected else {
            anyhow::bail!(
                "no project type detected (Cargo, Go, package.json test script, pytest); pass the command: graft init --radar=\"<fast test command>\""
            );
        };
        s.test.clone()
    } else {
        cmd.trim().to_owned()
    };
    let Some(updated) = append_radar_test(&existing, &test) else {
        anyhow::bail!(
            "graft.toml already has a [radar] table; add `test = {}` to it",
            serde_json::Value::String(test)
        );
    };
    parse_radar(&updated, BLUEPRINT_FILE)?;
    std::fs::write(&file, &updated).with_context(|| format!("writing {}", file.display()))?;
    let snippet = append_radar_test("", &test).unwrap_or_default();
    Ok(RadarSetup {
        text: format!(
            "Added to graft.toml:\n{}Commit graft.toml, then run `graft trust` to approve the command; `graft radar --check` runs it for grafts based on that commit.\n",
            indented(&snippet)
        ),
        json: serde_json::json!({
            "test": test,
            "project": if cmd.trim().is_empty() { project } else { None },
            "written": true,
        }),
    })
}

/// Prints the Root for the repository.
pub(crate) fn show(args: &RootArgs, env: &Environment) -> anyhow::Result<String> {
    let home = env.require_home()?;
    let start = args.path.as_deref().unwrap_or_else(|| env.start());
    let registry::Located {
        record,
        store,
        repo,
        ..
    } = registry::locate(home, start)?;

    let head = match (repo.head_commit(), repo.head_ref()) {
        (Ok(commit), Ok(Some(name))) => {
            let branch = name.strip_prefix("refs/heads/").unwrap_or(&name);
            format!("{commit} ({branch})")
        }
        (Ok(commit), Ok(None)) => format!("{commit} (detached)"),
        (Err(e), _) | (_, Err(e)) => format!("unknown ({e})"),
    };
    let grafts = store
        .grafts()?
        .into_iter()
        .filter(|g| g.state != GraftState::Pruned)
        .count();

    let mut out = String::new();
    row(&mut out, "root", record.id);
    row(&mut out, "path", record.path.display());
    row(&mut out, "first commit", &record.first_commit);
    row(&mut out, "head", head);
    row(&mut out, "registered", record.registered_at);
    row(&mut out, "grafts", grafts);
    row(
        &mut out,
        "schema",
        format_args!("v{}", store.schema_version()?),
    );
    row(&mut out, "database", store.path().display());
    Ok(out)
}
