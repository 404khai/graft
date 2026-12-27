//! `graft init` and `graft root`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context;
use graft_blueprint::{
    BLUEPRINT_FILE, RadarHint, RadarSuggestion, append_radar_test, init_template, parse_radar,
    suggest_radar_test,
};
use graft_core::GraftState;
use graft_root::Repo;
use graft_store::{Registration, RootRecord, Store, registry};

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
    /// Do not write the commented graft.toml template. Init writes it by
    /// default so the tables Graft reads are in front of you, with what
    /// each one does, instead of in a refusal no file backs; it is inert
    /// until a line is uncommented, and an existing graft.toml is never
    /// touched.
    #[arg(long)]
    no_template: bool,
    /// Print JSON: `{root, path, registered, filesystem, blueprint, radar}`
    /// (`registered` is false when the repository already was a Root;
    /// `filesystem` says what a graft will cost on disk; `blueprint` is
    /// `{path, written, reason}`; `radar` is the `[radar] test` found,
    /// suggested or written).
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft root`.
#[derive(Debug, clap::Args)]
pub(crate) struct RootArgs {
    /// A path inside the repository. Defaults to the current directory.
    path: Option<PathBuf>,
    /// Print JSON: `{root, path, repository, first_commit, head: {commit,
    /// branch}, registered, grafts, schema, database, second_roots:
    /// [{root, path, path_state, why}]}`. Two Roots for one repository have
    /// the same `repository` (git's common directory); `second_roots` names
    /// the others.
    #[arg(long)]
    json: bool,
}

/// Arguments for `graft forget`.
#[derive(Debug, clap::Args)]
pub(crate) struct ForgetArgs {
    /// The Root to unregister: its id, the first few characters of it, or a
    /// path inside its repository. Defaults to the Root of the current
    /// directory.
    target: Option<String>,
    /// Forget the Root whose repository holds this path.
    #[arg(long, value_name = "PATH", conflicts_with = "target")]
    path: Option<PathBuf>,
    /// Print JSON: `{root, path, path_state, forgotten, freed_bytes, left}`.
    #[arg(long)]
    json: bool,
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
    let detected = detect_radar(repo.workdir());
    let template = blueprint_setup(
        repo.workdir(),
        args.no_template,
        args.radar.is_some(),
        detected.as_ref(),
    )?;
    graft_root::graft::exclude_root_file(&repo, Path::new(BLUEPRINT_FILE))
        .context("excluding graft.toml from git")?;
    let radar = radar_setup(
        repo.workdir(),
        args.radar.as_deref(),
        detected.as_ref(),
        template.written(),
    )?;
    let filesystem = crate::capability::of(env, &repo, home, &record.id);
    let outside = crate::outside_deps::describe(repo.workdir())
        .map(|line| format!("{line}\n"))
        .unwrap_or_default();
    let text = text + &filesystem.line() + "\n" + &outside + &template.text + &radar.text;
    let mut out = Output::stdout(text);
    // A Root registered from a checkout that has since gone is left behind
    // by the registration that just happened, and nothing integrates across
    // two Roots (ADR 0074).
    if created
        && let Ok(second) = registry::second_roots(home, &repo, record.id)
        && let Some(warning) = second_roots_warning(&record, &second)
    {
        out.warnings.push(warning);
    }
    Ok(out.json_if(args.json, || {
        serde_json::json!({
            "root": record.id.to_string(),
            "path": record.path,
            "registered": created,
            "filesystem": filesystem.json(),
            "blueprint": template.json,
            "radar": radar.json,
        })
    }))
}

/// What `graft init` says and did about the `graft.toml` template.
struct BlueprintSetup {
    text: String,
    json: serde_json::Value,
}

impl BlueprintSetup {
    fn written(&self) -> bool {
        self.json["written"] == serde_json::Value::Bool(true)
    }
}

/// Writes the commented `graft.toml` template unless the repository has one
/// already, `--no-template` asks not to, or a live `[radar] test` is about to
/// be appended (`--radar`), which takes the place of the commented table.
fn blueprint_setup(
    top: &Path,
    no_template: bool,
    radar_written: bool,
    detected: Option<&RadarSuggestion>,
) -> anyhow::Result<BlueprintSetup> {
    let file = top.join(BLUEPRINT_FILE);
    let exists = |text: String| BlueprintSetup {
        text,
        json: serde_json::json!({"path": file, "written": false, "reason": "exists"}),
    };
    if file.exists() {
        return Ok(exists(String::new()));
    }
    if no_template {
        return Ok(BlueprintSetup {
            text: String::new(),
            json: serde_json::json!({"path": file, "written": false, "reason": "not requested"}),
        });
    }
    let hint = match (radar_written, detected) {
        (true, _) => RadarHint::Omitted,
        (false, Some(s)) => RadarHint::Suggested(&s.test),
        (false, None) => RadarHint::Placeholder,
    };
    let text = init_template(hint);
    // The template must parse with every table commented out, or it would
    // change what Radar, Integrate and layers do just by existing.
    parse_radar(&text, BLUEPRINT_FILE)?;
    std::fs::write(&file, &text).with_context(|| format!("writing {}", file.display()))?;
    Ok(BlueprintSetup {
        text: format!(
            "Wrote {}: every table Graft reads, commented out, with what each one does; uncomment what this repository needs.\n",
            file.display()
        ),
        json: serde_json::json!({"path": file, "written": true, "reason": "written"}),
    })
}

/// The `[radar] test` suggestion for the project type at `top`.
fn detect_radar(top: &Path) -> Option<RadarSuggestion> {
    let read = |f: &str| std::fs::read_to_string(top.join(f)).ok();
    suggest_radar_test(read)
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
/// `template_written` means the commented template was just written, so the
/// suggestion points at the `[radar]` table already in the file.
fn radar_setup(
    top: &Path,
    write: Option<&str>,
    detected: Option<&RadarSuggestion>,
    template_written: bool,
) -> anyhow::Result<RadarSetup> {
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
    let project = detected.map(|s| s.project);
    let Some(cmd) = write else {
        let text = match detected {
            Some(s) if template_written => format!(
                "Radar behaviour checks are off: graft.toml has the [radar] table commented out, with `test = \"{}\"` detected for this {} project; uncomment it, commit, then run `graft trust`.\n",
                s.test, s.project
            ),
            Some(s) => format!(
                "Radar behaviour checks are off. For this {} project, `graft init --radar` adds to graft.toml:\n{}",
                s.project,
                indented(&s.snippet())
            ),
            None if template_written => "Radar behaviour checks are off: uncomment the [radar] table in graft.toml with a fast test command, commit, then run `graft trust`.\n".to_owned(),
            None => "Radar behaviour checks are off; `graft init --radar=\"<fast test command>\"` adds a [radar] test to graft.toml\n".to_owned(),
        };
        return Ok(RadarSetup {
            text,
            json: serde_json::json!({
                "test": null,
                "suggested": detected.map(|s| &s.test),
                "project": project,
                "written": false,
            }),
        });
    };
    let test = if cmd.trim().is_empty() {
        let Some(s) = detected else {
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
pub(crate) fn show(args: &RootArgs, env: &Environment) -> anyhow::Result<Output> {
    let home = env.require_home()?;
    let start = args.path.as_deref().unwrap_or_else(|| env.start());
    let registry::Located {
        record,
        store,
        repo,
        ..
    } = registry::locate(home, start)?;
    crate::schema_note::migrated(&store);

    let (head, branch, head_text) = match (repo.head_commit(), repo.head_ref()) {
        (Ok(commit), Ok(Some(name))) => {
            let branch = name.strip_prefix("refs/heads/").unwrap_or(&name).to_owned();
            let text = format!("{commit} ({branch})");
            (Some(commit), Some(branch), text)
        }
        (Ok(commit), Ok(None)) => (Some(commit.clone()), None, format!("{commit} (detached)")),
        (Err(e), _) | (_, Err(e)) => (None, None, format!("unknown ({e})")),
    };
    let grafts = store
        .grafts()?
        .into_iter()
        .filter(|g| g.state != GraftState::Pruned)
        .count();
    // Git's common directory is the repository: a worktree of this repository,
    // or a checkout graft can never integrate with, shares it (ADR 0074).
    let repository = repo.common_dir().canonicalize().ok();
    let second = registry::second_roots(home, &repo, record.id)?;

    let mut out = Output::default();
    row(&mut out.stdout, "root", record.id);
    row(&mut out.stdout, "path", record.path.display());
    row(
        &mut out.stdout,
        "repository",
        repository
            .as_deref()
            .map_or_else(|| "unknown".to_owned(), |p| p.display().to_string()),
    );
    row(&mut out.stdout, "first commit", &record.first_commit);
    row(&mut out.stdout, "head", head_text);
    row(&mut out.stdout, "registered", record.registered_at);
    row(&mut out.stdout, "grafts", grafts);
    row(
        &mut out.stdout,
        "schema",
        format_args!("v{}", store.schema_version()?),
    );
    row(&mut out.stdout, "database", store.path().display());
    if let Some(warning) = second_roots_warning(&record, &second) {
        out.warnings.push(warning);
    }
    Ok(out.json_if(args.json, || {
        serde_json::json!({
            "root": record.id.to_string(),
            "path": record.path,
            "repository": repository,
            "first_commit": record.first_commit,
            "head": {"commit": head, "branch": branch},
            "registered": record.registered_at.to_string(),
            "grafts": grafts,
            "schema": store.schema_version().ok(),
            "database": store.path(),
            "second_roots": second_roots_json(&second),
        })
    }))
}

/// The JSON of the Roots other than this one that are the same repository.
pub(crate) fn second_roots_json(second: &[registry::SecondRoot]) -> serde_json::Value {
    serde_json::Value::Array(
        second
            .iter()
            .map(|s| {
                serde_json::json!({
                    "root": s.record.id.to_string(),
                    "path": s.record.path,
                    "path_state": s.path.as_str(),
                    "why": s.why.as_str(),
                })
            })
            .collect(),
    )
}

/// What a command says when another Root is registered for this repository:
/// which Roots there are, and the one command that removes a record without
/// touching a file.
pub(crate) fn second_roots_warning(
    this: &RootRecord,
    second: &[registry::SecondRoot],
) -> Option<String> {
    if second.is_empty() {
        return None;
    }
    let ids: Vec<String> = second.iter().map(|s| s.record.id.to_string()).collect();
    let mut warning = format!(
        "{} for this repository, and graft integrates within one Root: {} ({}, this one)",
        crate::grafts::plural(
            second.len() + 1,
            "Root is registered",
            "Roots are registered"
        ),
        this.id,
        this.path.display()
    );
    for s in second {
        let _ = write!(
            warning,
            "; {} ({}, {})",
            s.record.id,
            s.record.path.display(),
            s.why.as_str()
        );
    }
    let _ = write!(
        warning,
        ". Remove another one's records with `graft forget {}`, which touches no files",
        ids[0]
    );
    Some(warning)
}

/// `graft forget`: removes a Root's records under `$GRAFT_HOME` and leaves
/// every file where it is.
///
/// Refuses while the Root holds a graft that is not pruned: proving a graft's
/// work is landed or empty is `graft prune`'s job (ADR 0060), and forget does
/// not repeat it (ADR 0074).
pub(crate) fn forget(args: &ForgetArgs, env: &Environment) -> anyhow::Result<Output> {
    let home = env.require_home()?;
    let (record, store) = match (&args.target, &args.path) {
        (Some(given), _) => find_root(home, given)?,
        (None, Some(path)) => {
            let located = registry::locate(home, path)
                .with_context(|| format!("finding the Root that holds {}", path.display()))?;
            (located.record, located.store)
        }
        (None, None) => {
            let located = registry::locate(home, env.start())?;
            (located.record, located.store)
        }
    };
    let held: Vec<_> = store
        .grafts()?
        .into_iter()
        .filter(|g| g.state != GraftState::Pruned)
        .collect();
    if !held.is_empty() {
        let mut listed = String::new();
        for g in &held {
            let _ = writeln!(listed, "  graft {} ({})", g.name, g.state.as_str());
        }
        return Err(crate::agent::coded(
            "root_holds_grafts",
            format!(
                "Root {} ({}) holds grafts, and forgetting it would forget their work too:
{listed}",
                record.id,
                record.path.display()
            ),
            Some(format!(
                "prune them first, each of which refuses when work would be lost and `--discard` throws it away: {}; then `graft forget {}`",
                held.iter()
                    .map(|g| format!("`graft prune {}`", g.name))
                    .collect::<Vec<_>>()
                    .join(", "),
                record.id
            )),
        ));
    }
    let state = registry::path_state(&record);
    let dir = home.root_dir(&record.id);
    let freed = graft_fs::unshared_bytes(&dir).ok();
    drop(store);
    std::fs::remove_dir_all(&dir).with_context(|| format!("removing {}", dir.display()))?;

    let mut out = Output::default();
    let freed_text = freed.map_or_else(String::new, |bytes| {
        format!("; {} freed", graft_fs::human_bytes(bytes))
    });
    let _ = writeln!(
        out.stdout,
        "Forgot Root {} ({}){freed_text}",
        record.id,
        record.path.display()
    );
    let left = match state {
        registry::PathState::Present => {
            let _ = writeln!(
                out.stdout,
                "  left {} and every file in it untouched; `graft init` there registers it again",
                record.path.display()
            );
            vec![record.path.clone()]
        }
        registry::PathState::Replaced | registry::PathState::Missing => {
            let _ = writeln!(
                out.stdout,
                "  left {} untouched: it no longer holds that repository",
                record.path.display()
            );
            vec![record.path.clone()]
        }
    };
    Ok(out.json_if(args.json, || {
        serde_json::json!({
            "root": record.id.to_string(),
            "path": record.path,
            "path_state": state.as_str(),
            "forgotten": true,
            "freed_bytes": freed,
            "left": left,
        })
    }))
}

/// The Root `given` names: its id or the first characters of it, else a path
/// inside its repository.
fn find_root(home: &graft_core::GraftHome, given: &str) -> anyhow::Result<(RootRecord, Store)> {
    let roots = registry::list_roots(home)?;
    let by_id: Vec<_> = roots
        .iter()
        .filter(|(record, _)| record.id.to_string().starts_with(given))
        .collect();
    match by_id.as_slice() {
        [(record, _)] => return Ok(((*record).clone(), Store::open(&home.root_dir(&record.id))?)),
        [] => {}
        _ => {
            let listed = by_id
                .iter()
                .map(|(record, _)| format!("  {}  {}", record.id, record.path.display()))
                .collect::<Vec<_>>()
                .join("\n");
            anyhow::bail!("{given} is the start of more than one Root:\n{listed}");
        }
    }
    if Path::new(given).exists() {
        let located = registry::locate(home, Path::new(given))?;
        return Ok((located.record, located.store));
    }
    let listed = roots
        .iter()
        .map(|(record, _)| format!("  {}  {}", record.id, record.path.display()))
        .collect::<Vec<_>>()
        .join("\n");
    if roots.is_empty() {
        anyhow::bail!("no Roots are registered in {}", home.roots_dir().display());
    }
    anyhow::bail!("no Root starts with {given}; registered Roots are:\n{listed}");
}
