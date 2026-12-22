//! `graft land`: integrate, commit and push in one command (ADR 0058).
//!
//! Every crew ran `graft integrate <name>`, then `git commit -m "chore:
//! integrate <name>"` in Root, then `git push` by hand, and the steps failed
//! in ways that looked like success. `land` does the three of them, names
//! each one as it happens, and never makes a commit or a push the operator
//! did not ask for: the commit is path-limited to what the landing changed,
//! and the push goes only to the branch's configured upstream.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};
use graft_core::{CommitId, GraftName, GraftState};
use graft_store::{GraftRecord, Integration};

use crate::agent::Coded;
use crate::grafts::{Ctx, find, open, parse_name};
use crate::integrate::{self, CheckoutState, IntegrateArgs};
use crate::landing::Landing;
use crate::{Environment, Output};

/// Arguments for `graft land`.
#[derive(Debug, clap::Args)]
#[allow(clippy::struct_excessive_bools)] // independent command-line flags
pub(crate) struct LandArgs {
    /// The grafts to land, in order.
    #[arg(required = true)]
    names: Vec<String>,
    /// The branch to land on; it must be the branch Root has checked out.
    /// Defaults to `[integrate] branch` in graft.toml, else the branch Root
    /// has checked out. `graft land` always says which branch it chose and
    /// what chose it.
    #[arg(long, value_name = "BRANCH")]
    onto: Option<String>,
    /// The commit message, when the landing needs a commit in Root.
    /// Default: `chore: integrate graft <name>`.
    #[arg(long, short)]
    message: Option<String>,
    /// Squash each graft into one commit instead of keeping its history.
    #[arg(long)]
    squash: bool,
    /// Land without pushing.
    #[arg(long)]
    no_push: bool,
    /// Prune each graft once it has landed, instead of marking it
    /// integrated.
    #[arg(long)]
    prune: bool,
    /// Let Root keep other uncommitted work through the landing, as long as
    /// it is not a file being landed (`graft integrate --allow-dirty`).
    #[arg(long)]
    allow_dirty: bool,
    /// Do every step but the landing, the commit and the push.
    #[arg(long)]
    dry_run: bool,
    /// Print JSON: `{branch, target_source, upstream, code, commit,
    /// committed, landing, pushed, results, steps}`, where `target_source`
    /// is `onto`, `integrate_branch` or `root_head`, and `landing` is
    /// `{paths, added, modified, deleted, changes: [{path, status}]}`.
    #[arg(long)]
    json: bool,
}

impl LandArgs {
    pub(crate) fn message(&self) -> Option<String> {
        self.message.clone()
    }

    pub(crate) fn squash(&self) -> bool {
        self.squash
    }

    pub(crate) fn dry_run(&self) -> bool {
        self.dry_run
    }

    pub(crate) fn prune(&self) -> bool {
        self.prune
    }

    pub(crate) fn allow_dirty(&self) -> bool {
        self.allow_dirty
    }

    /// The `graft land` that `graft integrate --commit`/`--push` asks for.
    pub(crate) fn from_integrate(args: &IntegrateArgs) -> Self {
        Self {
            names: args.names().to_vec(),
            onto: args.onto().map(str::to_owned),
            message: args.message().map(str::to_owned),
            squash: args.squash(),
            no_push: !args.push(),
            prune: args.prune(),
            allow_dirty: args.allow_dirty(),
            dry_run: args.dry_run(),
            json: args.json(),
        }
    }
}

/// `graft land`.
#[allow(clippy::too_many_lines)] // the three steps and their reporting, in order
pub(crate) fn land(
    args: &LandArgs,
    env: &Environment,
) -> anyhow::Result<(Output, std::process::ExitCode)> {
    let ctx = open(env)?;
    let root = ctx.located.record.path.clone();
    let integrate::Target {
        branch,
        source: target_source,
    } = integrate::target(&ctx, args.onto.as_deref())?;
    checked_out(&ctx, &branch)?;
    let upstream = if args.no_push {
        None
    } else {
        Some(upstream_of(&root, &branch)?)
    };
    let (live, done) = classify(&ctx, &args.names)?;
    let before = integrate::branch_head(&ctx, &branch)?;
    let integrated = integrate_step(&ctx, env, &live, &done, &branch, args)?;
    let mut out = Output {
        warnings: integrated.warnings,
        notes: integrated.notes,
        ..Output::default()
    };
    let mut steps = integrated.steps;
    let mut code = integrated.code;
    let mut stop = integrated.failed.is_some();
    let after = if args.dry_run {
        before.clone()
    } else {
        integrate::branch_head(&ctx, &branch)?
    };
    // What the landing wrote on the branch: the same set `graft integrate`
    // reports per graft, measured across the whole landing (ADR 0080).
    let landing = if args.dry_run {
        Landing::default()
    } else {
        Landing::between(&root, before.as_str(), after.as_str())?
    };
    let mut committed: Option<String> = None;
    let mut pushed = false;
    if !stop && !args.dry_run {
        match commit_step(&root, &branch, &before, &after, args, &live)? {
            Step::Done(report, made) => {
                committed = made;
                steps.push(report);
            }
            Step::Warned(report, go_on) => {
                steps.push(report);
                stop = !go_on;
            }
        }
    }
    if !stop && let Some(upstream) = &upstream {
        let end = push_step(&root, &branch, upstream, &after, args)?;
        steps.push(end.line);
        pushed = end.reached;
        if let Some(warning) = end.warning {
            out.warnings.push(warning);
        }
        if let Some(failed) = end.failed {
            code = failed;
            stop = true;
        }
    }
    if let Some(reason) = &integrated.failed {
        steps.push(format!("stopped: {reason}"));
    }
    if !landing.is_empty() {
        steps.push(format!("landing: {}", landing.summary()));
    }
    let summary = summary(args, &branch, upstream.as_ref(), &after, stop);
    if args.json {
        out.json = Some(serde_json::json!({
            "branch": branch,
            "target_source": target_source.as_str(),
            "upstream": upstream.as_ref().map(Upstream::full),
            "code": code,
            "commit": if stop { serde_json::Value::Null } else { after.as_str().into() },
            "committed": committed,
            "landing": landing.json(),
            "pushed": pushed,
            "results": integrated.results,
            "steps": steps,
        }));
    } else {
        // Which branch, and what chose it: a default that picks `dev` is
        // otherwise invisible, and the operator cannot tell a wrong pick
        // from a right one (ADR 0088).
        let mut text = format!(
            "land {} → {branch} (target from {})\n",
            args.names.join(" "),
            target_source.describe()
        );
        for (n, step) in steps.iter().enumerate() {
            let _ = writeln!(text, "  {}. {step}", n + 1);
        }
        text.push_str(&summary);
        out.stdout = text;
    }
    if stop {
        crate::agent::report_failure(code, &summary, None);
        return Ok((out, std::process::ExitCode::FAILURE));
    }
    Ok((out, std::process::ExitCode::SUCCESS))
}

/// The closing line: what happened to the branch and the remote.
fn summary(
    args: &LandArgs,
    branch: &str,
    upstream: Option<&Upstream>,
    after: &CommitId,
    stop: bool,
) -> String {
    let short = &after.as_str()[..12];
    if args.dry_run {
        return format!("would land on {branch}; nothing was committed or pushed (dry run)\n");
    }
    if stop {
        let target = upstream.map_or_else(|| branch.to_owned(), Upstream::full);
        return format!("landing stopped; {branch} is at {short} and {target} was not updated\n");
    }
    let target = upstream.map_or_else(String::new, |u| format!("; pushed to {}", u.full()));
    format!(
        "landed {} on {branch}{target} ({short})\n",
        args.names.join(" ")
    )
}

/// What the integrate step did, for the steps `land` reports.
struct Integrated {
    steps: Vec<String>,
    results: Vec<serde_json::Value>,
    warnings: Vec<String>,
    notes: Vec<String>,
    code: &'static str,
    /// Why it stopped, if it did.
    failed: Option<String>,
}

/// Step 1: integrate the live grafts onto `branch`, and report the ones
/// that had already landed.
fn integrate_step(
    ctx: &Ctx,
    env: &Environment,
    live: &[GraftRecord],
    done: &[(GraftName, Integration)],
    branch: &str,
    args: &LandArgs,
) -> anyhow::Result<Integrated> {
    let mut step = Integrated {
        steps: Vec::new(),
        results: Vec::new(),
        warnings: Vec::new(),
        notes: Vec::new(),
        code: if live.is_empty() {
            "already_landed"
        } else {
            "landed"
        },
        failed: None,
    };
    for (name, i) in done {
        already_landed(ctx, branch, name, i, &mut step)?;
    }
    if live.is_empty() {
        return Ok(step);
    }
    let names: Vec<String> = live.iter().map(|r| r.name.to_string()).collect();
    let call = IntegrateArgs::landing(names, branch, args);
    let (mut run, _) = integrate::integrate(&call, env)?;
    step.warnings.append(&mut run.warnings);
    step.notes.append(&mut run.notes);
    let json: serde_json::Value = match run.json.take() {
        Some(v) => v,
        None => {
            serde_json::from_str(run.stdout.trim()).context("reading graft integrate's results")?
        }
    };
    let empty = Vec::new();
    for entry in json["results"].as_array().unwrap_or(&empty) {
        report_entry(entry, branch, args, &mut step);
    }
    Ok(step)
}

/// One graft `integrate` reported: its step line, its code, its record.
fn report_entry(entry: &serde_json::Value, branch: &str, args: &LandArgs, step: &mut Integrated) {
    let verb = if args.dry_run {
        "would land"
    } else {
        "integrate"
    };
    let graft = entry["graft"].as_str().unwrap_or("a graft");
    let what = entry["code"].as_str().unwrap_or("failed");
    let commit = entry["commit"].as_str().unwrap_or("");
    let short = &commit[..12.min(commit.len())];
    let ok = matches!(entry["state"].as_str(), Some("landed" | "checked"));
    if ok {
        let count = entry["commit_count"].as_u64().unwrap_or(0);
        let at = if short.is_empty() {
            String::new()
        } else {
            format!(" {short}")
        };
        step.steps.push(format!(
            "{verb}: {graft} → {branch}{at} ({count} commit{})",
            if count == 1 { "" } else { "s" }
        ));
    } else if what == "nothing_to_integrate" {
        // Nothing to land is not a failure of the landing, but the operator
        // asked for one, so it stops here (ADR 0058).
        step.code = "nothing_to_land";
        step.steps.push(format!(
            "{verb}: graft {graft} has nothing to land (no changes since its base)"
        ));
        step.failed = Some(format!(
            "graft {graft} has nothing to land: no changes since its base"
        ));
    } else {
        step.code = "landing_failed";
        step.steps
            .push(format!("{verb}: {graft} → {branch} stopped ({what})"));
        step.failed = Some(entry["output"].as_str().unwrap_or("").trim().to_owned());
    }
    step.results.push(serde_json::json!({
        "graft": entry["graft"],
        "state": entry["state"],
        "code": what,
        "commit": entry["commit"],
        "commits": entry["commits"],
        "landing": entry["landing"],
    }));
}

/// A graft that already landed: it needs no integration, and `land` still
/// pushes, so re-running it after a rejected push is the fix.
fn already_landed(
    ctx: &Ctx,
    branch: &str,
    name: &GraftName,
    i: &Integration,
    step: &mut Integrated,
) -> anyhow::Result<()> {
    let root = &ctx.located.record.path;
    let commit = i.commit.clone().unwrap_or_default();
    let short = &commit[..12.min(commit.len())];
    if !in_history(root, branch, &commit)? {
        // A rebase or amend since it landed rewrote the commit; land cannot
        // call it landed, so it says so and pushes anyway.
        let note = format!(
            "graft {name} landed {short} on {}, which is no longer in {branch}'s history (a \
             rebase or amend since then). If its changes are missing, bring it back with \
             `graft reopen {name}` and land it again.",
            i.target
        );
        step.warnings.push(note.clone());
        step.steps.push(format!("integrate: {note}"));
        step.code = "landed_rewritten";
        step.results.push(serde_json::json!({
            "graft": name.as_str(),
            "state": "landed",
            "code": "landed_rewritten",
            "commit": commit,
        }));
        return Ok(());
    }
    step.steps.push(format!(
        "integrate: graft {name} already landed {short} on {}",
        i.target
    ));
    step.results.push(serde_json::json!({
        "graft": name.as_str(),
        "state": "landed",
        "code": "already_landed",
        "commit": commit,
    }));
    Ok(())
}

/// How one step of the landing went.
enum Step {
    /// It happened, or had nothing to do: the line to show and the commit
    /// made, if any.
    Done(String, Option<String>),
    /// It could not be done: the line, and whether landing still goes on.
    Warned(String, bool),
}

/// Step 2: Root's checkout must hold the landing as a commit. When the
/// landing's paths sit there staged or modified instead, commit exactly
/// them, so another thread's staged work stays out of it.
fn commit_step(
    root: &Path,
    branch: &str,
    before: &CommitId,
    after: &CommitId,
    args: &LandArgs,
    live: &[GraftRecord],
) -> anyhow::Result<Step> {
    let paths: Vec<PathBuf> = Landing::between(root, before.as_str(), after.as_str())?
        .changes()
        .iter()
        .map(|c| c.path.clone())
        .collect();
    if paths.is_empty() {
        return Ok(Step::Done(
            "commit: nothing new on the branch to commit".to_owned(),
            None,
        ));
    }
    let short = &after.as_str()[..12];
    match integrate::checkout_state(root, after.as_str(), &paths)? {
        CheckoutState::Current => Ok(Step::Done(
            format!("commit: Root's {branch} is at {short}, nothing uncommitted"),
            None,
        )),
        CheckoutState::NotUpdated => Ok(Step::Warned(
            format!(
                "commit: Root's checkout did not follow {branch} to {short}; catch it up with \
                 `git -C {} merge --ff-only {short}`",
                root.display()
            ),
            true,
        )),
        CheckoutState::Uncommitted(_) => {
            let message = commit_message(args.message.as_deref(), live, &paths);
            let sha = commit_paths(root, &paths, &message)?;
            let subject = message.lines().next().unwrap_or("").to_owned();
            Ok(Step::Done(
                format!("commit: committed {} on {branch} ({subject})", &sha[..12]),
                Some(sha),
            ))
        }
    }
}

/// The message for the commit step: the operator's, else one naming the
/// grafts, shaped like the one `graft integrate` writes.
fn commit_message(given: Option<&str>, live: &[GraftRecord], paths: &[PathBuf]) -> String {
    if let Some(given) = given {
        return given.to_owned();
    }
    let named: Vec<(&str, String)> = live
        .iter()
        .map(|r| (r.name.as_str(), format!("Graft: {} {}", r.name, r.id)))
        .collect();
    let subject = match named.as_slice() {
        [] => format!(
            "chore: integrate {} changed file{}",
            paths.len(),
            if paths.len() == 1 { "" } else { "s" }
        ),
        [(one, _)] => format!("chore: integrate graft {one}"),
        many => format!(
            "chore: integrate grafts {}",
            many.iter().map(|(n, _)| *n).collect::<Vec<_>>().join(", ")
        ),
    };
    let body = named.iter().fold(String::new(), |mut s, (_, line)| {
        let _ = writeln!(s, "{line}");
        s
    });
    format!("{subject}\n\n{body}")
}

/// Stages `paths` and commits only them, so nothing else Root holds goes
/// in.
fn commit_paths(root: &Path, paths: &[PathBuf], message: &str) -> anyhow::Result<String> {
    let staged = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["add", "-A", "--"])
        .args(paths)
        .output()
        .context("running git add")?;
    if !staged.status.success() {
        bail!(
            "staging the landed files failed: {}",
            String::from_utf8_lossy(&staged.stderr).trim()
        );
    }
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["commit", "-q", "-m", message, "--"])
        .args(paths)
        .output()
        .context("running git commit")?;
    if !out.status.success() {
        bail!(
            "committing the landed files failed: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    integrate::git(root, &["rev-parse", "HEAD"])
}

/// The branch a push goes to: the one `branch` is configured to follow.
#[derive(Debug, Clone)]
struct Upstream {
    remote: String,
    branch: String,
}

impl Upstream {
    fn full(&self) -> String {
        format!("{}/{}", self.remote, self.branch)
    }
}

/// How the push step went.
struct PushEnd {
    line: String,
    reached: bool,
    /// A code, when it failed.
    failed: Option<&'static str>,
    /// What to tell the operator about a failure.
    warning: Option<String>,
}

/// Step 3: push `branch` to its upstream, never with force and never to
/// another remote.
fn push_step(
    root: &Path,
    branch: &str,
    upstream: &Upstream,
    after: &CommitId,
    args: &LandArgs,
) -> anyhow::Result<PushEnd> {
    let short = &after.as_str()[..12];
    if args.dry_run {
        return Ok(PushEnd {
            line: format!("push: would push {branch} to {}", upstream.full()),
            reached: false,
            failed: None,
            warning: None,
        });
    }
    let refspec = format!("refs/heads/{branch}:refs/heads/{}", upstream.branch);
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["push", &upstream.remote, &refspec])
        .output()
        .context("running git push")?;
    let stderr = String::from_utf8_lossy(&out.stderr);
    if out.status.success() {
        let at = integrate::git(
            root,
            &["rev-parse", &format!("refs/remotes/{}", upstream.full())],
        )?;
        let line = if stderr.contains("Everything up-to-date") {
            format!("push: {} already at {}", upstream.full(), &at[..12])
        } else {
            format!("push: {} now at {}", upstream.full(), &at[..12])
        };
        return Ok(PushEnd {
            line,
            reached: true,
            failed: None,
            warning: None,
        });
    }
    // The informative line: git's `! [rejected] ... (fetch first)`, or the
    // fatal one, not the help pointer a rejection ends with.
    let why = stderr
        .lines()
        .find(|l| {
            let l = l.trim();
            l.contains("rejected")
                || l.contains("non-fast-forward")
                || l.contains("fetch first")
                || l.contains("stale info")
                || l.starts_with("fatal:")
                || l.starts_with("error:")
        })
        .or_else(|| stderr.lines().last())
        .unwrap_or("")
        .trim()
        .to_owned();
    if stderr.contains("rejected")
        || stderr.contains("non-fast-forward")
        || stderr.contains("fetch first")
        || stderr.contains("stale info")
    {
        return Ok(PushEnd {
            line: format!("push: rejected by {}", upstream.full()),
            reached: false,
            failed: Some("push_rejected"),
            warning: Some(format!(
                "{} has commits this branch does not ({why}). The landing is committed locally at \
                 {short} and is safe; reconcile, then land again:\n  git -C {} pull --rebase\n  \
                 graft land {}",
                upstream.full(),
                root.display(),
                args.names.join(" ")
            )),
        });
    }
    Ok(PushEnd {
        line: format!("push: failed ({why})"),
        reached: false,
        failed: Some("push_failed"),
        warning: Some(format!(
            "the landing is committed locally at {short} but did not reach {}: {why}",
            upstream.full()
        )),
    })
}

/// The upstream `branch` is configured to follow; it must exist, name the
/// same branch, and be a configured remote.
fn upstream_of(root: &Path, branch: &str) -> anyhow::Result<Upstream> {
    let full =
        integrate::git(
            root,
            &[
                "rev-parse",
                "--abbrev-ref",
                "--symbolic-full-name",
                "@{upstream}",
            ],
        )
        .map_err(|_| {
            anyhow::Error::new(Coded {
            code: "no_upstream",
            message: format!(
                "{branch} has no upstream branch, and graft land only pushes to the upstream a \
                 branch is configured for"
            ),
            hint: Some(crate::agent::suggest(
                "set one with `git push -u <remote> <branch>`, or land without pushing with \
                 `graft land --no-push`",
                "set one with `git push -u <remote> <branch>`, or land without pushing with \
                 no_push: true",
            )
            .to_owned()),
        })
        })?;
    let (remote, remote_branch) = full
        .split_once('/')
        .with_context(|| format!("{branch}'s upstream is {full}, which names no remote branch"))?;
    if remote_branch != branch {
        bail!(
            "{branch}'s upstream is {full}, so pushing would update {remote_branch}; graft land \
             pushes only the branch it lands on. Set {branch}'s own upstream, or land without \
             pushing with --no-push"
        );
    }
    let remotes = integrate::git(root, &["remote"])?;
    if !remotes.lines().any(|r| r == remote) {
        bail!("{full} names {remote}, which is not a remote of this repository");
    }
    Ok(Upstream {
        remote: remote.to_owned(),
        branch: remote_branch.to_owned(),
    })
}

/// `branch` is the one Root has checked out: land updates a working tree,
/// so it lands where the operator is.
fn checked_out(ctx: &Ctx, branch: &str) -> anyhow::Result<()> {
    match ctx.located.repo.head_ref()?.as_deref() {
        Some(r) if r == format!("refs/heads/{branch}") => Ok(()),
        Some(r) => Err(anyhow::Error::new(Coded {
            code: "not_checked_out",
            message: format!(
                "Root has {} checked out, not {branch}; graft land lands into the branch Root has \
                 checked out",
                r.trim_start_matches("refs/heads/")
            ),
            hint: Some(crate::agent::suggest(
                "check it out, or use `graft integrate --onto <branch>` to land on a branch Root \
                 does not hold",
                "check it out, or use `graft integrate` with onto to land on a branch Root does \
                 not hold",
            )
            .to_owned()),
        })),
        None => bail!(
            "Root's HEAD is detached, so there is no branch to land on; check one out, or use \
             `graft integrate --onto <branch>`"
        ),
    }
}

/// Whether `commit` is in `branch`'s history.
fn in_history(root: &Path, branch: &str, commit: &str) -> anyhow::Result<bool> {
    if commit.is_empty() {
        return Ok(false);
    }
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["merge-base", "--is-ancestor", commit, branch])
        .status()
        .context("running git merge-base")?;
    Ok(status.success())
}

/// The named grafts, split into the live ones `integrate` lands and the
/// ones that already landed (which only need the push).
#[allow(clippy::type_complexity)] // two small lists, each element named
fn classify(
    ctx: &Ctx,
    names: &[String],
) -> anyhow::Result<(Vec<GraftRecord>, Vec<(GraftName, Integration)>)> {
    let mut live = Vec::new();
    let mut landed = Vec::new();
    for n in names {
        let name = parse_name(n)?;
        let record = find(&ctx.located.store, &name)?;
        if record.state == GraftState::Live {
            live.push(record);
        } else if let Some(i) = ctx.located.store.last_landed(record.id)? {
            landed.push((name, i));
        } else {
            bail!(
                "graft {name} is {} and has not landed; graft land lands live grafts",
                record.state
            );
        }
    }
    Ok((live, landed))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository with a commit.
    fn repo() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .args(args)
                .current_dir(dir.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_AUTHOR_NAME", "Graft Test")
                .env("GIT_AUTHOR_EMAIL", "test@graft.invalid")
                .env("GIT_COMMITTER_NAME", "Graft Test")
                .env("GIT_COMMITTER_EMAIL", "test@graft.invalid")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        git(&["init", "-q", "-b", "main"]);
        // Into the repository's config too: `commit_paths` runs its own git.
        git(&["config", "user.name", "Graft Test"]);
        git(&["config", "user.email", "test@graft.invalid"]);
        std::fs::write(dir.path().join("a.txt"), "one\n").unwrap();
        git(&["add", "-A"]);
        git(&["commit", "-qm", "first"]);
        dir
    }

    #[test]
    fn a_landed_commit_in_the_checkout_is_current() {
        let repo = repo();
        let head = integrate::git(repo.path(), &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(
            integrate::checkout_state(repo.path(), &head, &[PathBuf::from("a.txt")]).unwrap(),
            CheckoutState::Current
        );
    }

    #[test]
    fn landed_files_staged_but_uncommitted_are_named() {
        let repo = repo();
        let head = integrate::git(repo.path(), &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(repo.path().join("a.txt"), "two\n").unwrap();
        integrate::git(repo.path(), &["add", "a.txt"]).unwrap();
        let paths = vec![PathBuf::from("a.txt")];
        assert_eq!(
            integrate::checkout_state(repo.path(), &head, &paths).unwrap(),
            CheckoutState::Uncommitted(paths.clone())
        );
        let warning = CheckoutState::Uncommitted(paths)
            .warning(repo.path(), "main", Some(&head))
            .unwrap();
        assert!(warning.contains("staged but uncommitted"), "{warning}");
        assert!(warning.contains("graft land"), "{warning}");
    }

    #[test]
    fn a_checkout_on_another_commit_did_not_follow_the_landing() {
        let repo = repo();
        let state = integrate::checkout_state(repo.path(), &"0".repeat(40), &[]).unwrap();
        assert_eq!(state, CheckoutState::NotUpdated);
        assert_eq!(state.as_str(), "not_updated");
    }

    #[test]
    fn an_unrelated_file_does_not_count_as_landed() {
        let repo = repo();
        let head = integrate::git(repo.path(), &["rev-parse", "HEAD"]).unwrap();
        std::fs::write(repo.path().join("a.txt"), "two\n").unwrap();
        integrate::git(repo.path(), &["add", "a.txt"]).unwrap();
        // The landing changed another path, so a.txt is somebody else's work.
        assert_eq!(
            integrate::checkout_state(repo.path(), &head, &[PathBuf::from("other")]).unwrap(),
            CheckoutState::Current
        );
    }

    #[test]
    fn a_path_limited_commit_leaves_other_staged_work_alone() {
        let repo = repo();
        std::fs::write(repo.path().join("a.txt"), "two\n").unwrap();
        std::fs::write(repo.path().join("theirs.txt"), "theirs\n").unwrap();
        integrate::git(repo.path(), &["add", "theirs.txt"]).unwrap();
        let sha = commit_paths(repo.path(), &[PathBuf::from("a.txt")], "chore: land").unwrap();
        let committed =
            integrate::git(repo.path(), &["show", "--name-only", "--format=", &sha]).unwrap();
        assert_eq!(committed.trim(), "a.txt");
        let status = integrate::git(repo.path(), &["status", "--porcelain"]).unwrap();
        assert!(status.contains("A  theirs.txt"), "{status}");
    }
}
