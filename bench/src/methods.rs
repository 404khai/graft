//! The three ways to give N agents a workspace.

use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

/// A graft-only operation, timed against the equivalent git command in a
/// worktree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeOp {
    /// `graft status <name>`: what changed since the base.
    Status,
    /// `graft diff <name>`.
    Diff,
    /// `graft radar`: overlaps across live grafts.
    Radar,
    /// `graft ls --json`: every graft's state and disk use.
    Ls,
}

impl NativeOp {
    /// The name used in results.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Status => "graft-status",
            Self::Diff => "graft-diff",
            Self::Radar => "graft-radar",
            Self::Ls => "graft-ls",
        }
    }
}

/// A way of giving agents workspaces of one fixture.
pub trait Method {
    /// Creates workspace `i` and returns its path.
    ///
    /// # Errors
    ///
    /// If the underlying command fails.
    fn create(&mut self, i: usize) -> anyhow::Result<PathBuf>;

    /// Creates workspace `i` for the peak-RSS probe, returning its path and
    /// the peak RSS of the command that made it, where the platform and the
    /// method can report one.
    ///
    /// # Errors
    ///
    /// If the underlying command fails.
    fn create_peak(&mut self, i: usize) -> anyhow::Result<(PathBuf, Option<u64>)> {
        let path = self.create(i)?;
        Ok((path, None))
    }

    /// Removes the probe workspace `i`, returning the peak RSS of the
    /// removal.
    ///
    /// # Errors
    ///
    /// If the underlying command fails.
    fn prune_peak(&mut self, i: usize, path: &Path) -> anyhow::Result<Option<u64>> {
        self.prune(i, path)?;
        Ok(None)
    }

    /// Whether a workspace needs its own `npm ci` before tests can run.
    fn needs_install(&self) -> bool;

    /// Removes workspace `i`.
    ///
    /// # Errors
    ///
    /// If the underlying command fails.
    fn prune(&mut self, i: usize, path: &Path) -> anyhow::Result<()>;

    /// Returns to the state before the first `create`, between repetitions
    /// of a cell (for grafts: drop the now-unused layer, so the next first
    /// agent builds it cold again).
    ///
    /// # Errors
    ///
    /// If cleanup fails.
    fn reset(&mut self) -> anyhow::Result<()> {
        Ok(())
    }

    /// State the method keeps outside the workspace itself (a layer cache,
    /// an index), so its inodes are counted with the workspace's.
    fn state_paths(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// A command running `op` for the workspace at `path`, for methods that
    /// have one of their own (graft); `None` for a plain worktree or clone.
    fn native(&self, _op: NativeOp, _path: &Path) -> Option<Command> {
        None
    }

    /// Undoes any setup, leaving the fixture as it was.
    ///
    /// # Errors
    ///
    /// If cleanup fails.
    fn finish(&mut self) -> anyhow::Result<()>;
}

fn run(cmd: &mut std::process::Command, what: &str) -> anyhow::Result<String> {
    let out = cmd.output().with_context(|| format!("running {what}"))?;
    if !out.status.success() {
        bail!(
            "{what} failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim_end().to_owned())
}

/// `graft new`, with a `$GRAFT_HOME` private to the cell so the layer cache
/// starts cold: the first agent pays for the install, the rest reuse it.
pub struct GraftMethod {
    graft: PathBuf,
    fixture: PathBuf,
    home: PathBuf,
    backend: &'static str,
}

impl GraftMethod {
    /// Registers `fixture` with a fresh `$GRAFT_HOME` under `cell` and
    /// approves its layer build.
    ///
    /// # Errors
    ///
    /// If `graft init` or `graft trust` fails.
    pub fn new(
        graft: &Path,
        fixture: &Path,
        cell: &Path,
        backend: &'static str,
    ) -> anyhow::Result<Self> {
        let m = Self {
            graft: graft.to_owned(),
            fixture: fixture.to_owned(),
            home: cell.join("graft-home"),
            backend,
        };
        run(&mut m.cmd(&["init"]), "graft init")?;
        run(&mut m.cmd(&["trust"]), "graft trust")?;
        Ok(m)
    }

    fn cmd(&self, args: &[&str]) -> std::process::Command {
        let mut c = crate::command(&self.graft, &self.fixture);
        c.args(args)
            .env("GRAFT_HOME", &self.home)
            .env_remove("GRAFT_LOG");
        c
    }
}

impl Method for GraftMethod {
    fn create(&mut self, i: usize) -> anyhow::Result<PathBuf> {
        let name = format!("agent{i}");
        run(
            &mut self.cmd(&["new", &name, "--backend", self.backend]),
            "graft new",
        )?;
        Ok(PathBuf::from(run(
            &mut self.cmd(&["path", &name]),
            "graft path",
        )?))
    }

    fn create_peak(&mut self, i: usize) -> anyhow::Result<(PathBuf, Option<u64>)> {
        let name = format!("agent{i}");
        let peak = crate::metrics::peak(&mut self.cmd(&["new", &name, "--backend", self.backend]))?;
        let path = PathBuf::from(run(&mut self.cmd(&["path", &name]), "graft path")?);
        Ok((path, peak.rss_bytes))
    }

    fn prune_peak(&mut self, i: usize, _path: &Path) -> anyhow::Result<Option<u64>> {
        let peak = crate::metrics::peak(&mut self.cmd(&[
            "prune",
            &format!("agent{i}"),
            "--force",
            "--wait",
        ]))?;
        Ok(peak.rss_bytes)
    }

    fn needs_install(&self) -> bool {
        false
    }

    fn prune(&mut self, i: usize, _path: &Path) -> anyhow::Result<()> {
        // --wait: time the whole delete, as `git worktree remove` does,
        // not just the rename a background prune returns after.
        run(
            &mut self.cmd(&["prune", &format!("agent{i}"), "--force", "--wait"]),
            "graft prune",
        )?;
        Ok(())
    }

    fn state_paths(&self) -> Vec<PathBuf> {
        vec![self.home.clone()]
    }

    fn native(&self, op: NativeOp, path: &Path) -> Option<Command> {
        let name = path.file_name()?.to_string_lossy().into_owned();
        let args: Vec<&str> = match op {
            NativeOp::Status => vec!["status", &name],
            NativeOp::Diff => vec!["diff", &name],
            NativeOp::Radar => vec!["radar"],
            NativeOp::Ls => vec!["ls", "--json"],
        };
        Some(self.cmd(&args))
    }

    fn reset(&mut self) -> anyhow::Result<()> {
        run(&mut self.cmd(&["gc"]), "graft gc")?;
        Ok(())
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        run(&mut self.cmd(&["gc"]), "graft gc")?;
        // Stop the cell's graftd (a no-op for reflink grafts).
        run(&mut self.cmd(&["daemon", "stop"]), "graft daemon stop")?;
        std::fs::remove_dir_all(&self.home).context("removing the cell's GRAFT_HOME")
    }
}

/// `git worktree add --detach`, then `npm ci` in each worktree.
pub struct WorktreeMethod {
    fixture: PathBuf,
    cell: PathBuf,
}

impl WorktreeMethod {
    /// Worktrees of `fixture` under `cell`.
    ///
    /// # Errors
    ///
    /// If `git worktree prune` fails.
    pub fn new(fixture: &Path, cell: &Path) -> anyhow::Result<Self> {
        // A previous run killed mid-cell leaves registrations whose
        // directories are gone; without this, `worktree add` refuses.
        run(
            crate::command("git", fixture).args(["worktree", "prune"]),
            "git worktree prune",
        )?;
        Ok(Self {
            fixture: fixture.to_owned(),
            cell: cell.to_owned(),
        })
    }
}

impl Method for WorktreeMethod {
    fn create(&mut self, i: usize) -> anyhow::Result<PathBuf> {
        let path = self.cell.join(format!("agent{i}"));
        run(
            crate::command("git", &self.fixture)
                .args(["worktree", "add", "--quiet", "--detach"])
                .arg(&path)
                .arg("HEAD"),
            "git worktree add",
        )?;
        Ok(path)
    }

    fn needs_install(&self) -> bool {
        true
    }

    fn create_peak(&mut self, i: usize) -> anyhow::Result<(PathBuf, Option<u64>)> {
        let path = self.cell.join(format!("agent{i}"));
        let peak = crate::metrics::peak(
            crate::command("git", &self.fixture)
                .args(["worktree", "add", "--quiet", "--detach"])
                .arg(&path)
                .arg("HEAD"),
        )?;
        Ok((path, peak.rss_bytes))
    }

    fn prune_peak(&mut self, _i: usize, path: &Path) -> anyhow::Result<Option<u64>> {
        let peak = crate::metrics::peak(
            crate::command("git", &self.fixture)
                .args(["worktree", "remove", "--force"])
                .arg(path),
        )?;
        Ok(peak.rss_bytes)
    }

    fn prune(&mut self, _i: usize, path: &Path) -> anyhow::Result<()> {
        run(
            crate::command("git", &self.fixture)
                .args(["worktree", "remove", "--force"])
                .arg(path),
            "git worktree remove",
        )?;
        Ok(())
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        run(
            crate::command("git", &self.fixture).args(["worktree", "prune"]),
            "git worktree prune",
        )?;
        Ok(())
    }
}

/// `git clone --shared`: the third reference point. The clone shares Root's
/// object store through `objects/info/alternates` and copies no objects at
/// all, so like a graft it pays for the working tree only.
pub struct SharedCloneMethod {
    fixture: PathBuf,
    cell: PathBuf,
}

impl SharedCloneMethod {
    /// Shared clones of `fixture` under `cell`.
    #[must_use]
    pub fn new(fixture: &Path, cell: &Path) -> Self {
        Self {
            fixture: fixture.to_owned(),
            cell: cell.to_owned(),
        }
    }
}

impl Method for SharedCloneMethod {
    fn create(&mut self, i: usize) -> anyhow::Result<PathBuf> {
        let path = self.cell.join(format!("agent{i}"));
        run(
            crate::command("git", &self.cell)
                .args(["clone", "--quiet", "--shared"])
                .arg(&self.fixture)
                .arg(&path),
            "git clone --shared",
        )?;
        Ok(path)
    }

    fn create_peak(&mut self, i: usize) -> anyhow::Result<(PathBuf, Option<u64>)> {
        let path = self.cell.join(format!("agent{i}"));
        let peak = crate::metrics::peak(
            crate::command("git", &self.cell)
                .args(["clone", "--quiet", "--shared"])
                .arg(&self.fixture)
                .arg(&path),
        )?;
        Ok((path, peak.rss_bytes))
    }

    fn prune_peak(&mut self, i: usize, path: &Path) -> anyhow::Result<Option<u64>> {
        // Removing a clone is `rm -rf`, whose RSS is not the method's; no
        // measurement to report.
        self.prune(i, path)?;
        Ok(None)
    }

    fn needs_install(&self) -> bool {
        true
    }

    fn prune(&mut self, _i: usize, path: &Path) -> anyhow::Result<()> {
        std::fs::remove_dir_all(path).with_context(|| format!("removing {}", path.display()))
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}

/// `git clone` (a local clone: objects are hardlinked, as git does by
/// default), then `npm ci` in each clone.
pub struct CloneMethod {
    fixture: PathBuf,
    cell: PathBuf,
}

impl CloneMethod {
    /// Clones of `fixture` under `cell`.
    #[must_use]
    pub fn new(fixture: &Path, cell: &Path) -> Self {
        Self {
            fixture: fixture.to_owned(),
            cell: cell.to_owned(),
        }
    }
}

impl Method for CloneMethod {
    fn create(&mut self, i: usize) -> anyhow::Result<PathBuf> {
        let path = self.cell.join(format!("agent{i}"));
        run(
            crate::command("git", &self.cell)
                .args(["clone", "--quiet"])
                .arg(&self.fixture)
                .arg(&path),
            "git clone",
        )?;
        Ok(path)
    }

    fn needs_install(&self) -> bool {
        true
    }

    fn prune(&mut self, _i: usize, path: &Path) -> anyhow::Result<()> {
        std::fs::remove_dir_all(path).with_context(|| format!("removing {}", path.display()))
    }

    fn finish(&mut self) -> anyhow::Result<()> {
        Ok(())
    }
}
