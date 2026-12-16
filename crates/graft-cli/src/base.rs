//! Where a new graft's base comes from, and how it stands against the
//! repository's default branch (ADR 0073).
//!
//! `graft new` bases a graft on Root's HEAD unless told otherwise, and the
//! branch Root is checked out on is often not the one pull requests target.
//! A graft cut from a stale feature branch then lands a pull request that
//! misses everything main has gained. So a graft records the ref it was
//! based on, and a base that came from Root's HEAD says when it is not the
//! default branch.

use anyhow::Context as _;
use graft_core::{CommitId, GraftName};
use graft_root::Repo;

/// The repository's default branch, read once per command.
pub(crate) struct Default {
    branch: Option<graft_root::DefaultBranch>,
}

/// How a graft's base stands against the default branch.
pub(crate) struct Against {
    /// The default branch as git prints it: `origin/main`, or `main`.
    pub name: String,
    /// Commits the default branch has that the base does not.
    pub behind: usize,
    /// Commits the base has that the default branch does not.
    pub ahead: usize,
}

impl Default {
    /// Reads the default branch, or none when nothing says which it is.
    pub(crate) fn load(repo: &Repo) -> Self {
        Self {
            branch: repo.default_branch().ok().flatten(),
        }
    }

    /// How `base` stands against the default branch; `None` when there is
    /// no default branch, or its history cannot be compared with `base`.
    pub(crate) fn against(&self, repo: &Repo, base: &CommitId) -> Option<Against> {
        let branch = self.branch.as_ref()?;
        let divergence = repo.divergence(base, &branch.commit).ok()?;
        Some(Against {
            name: branch.name.clone(),
            behind: divergence.behind,
            ahead: divergence.ahead,
        })
    }
}

impl Against {
    /// Whether the base is the default branch's tip.
    pub(crate) fn same(&self) -> bool {
        self.ahead == 0 && self.behind == 0
    }

    /// `3 commits behind origin/main`.
    fn phrase(&self) -> String {
        let commits = |n: usize| format!("{n} commit{}", if n == 1 { "" } else { "s" });
        match (self.ahead, self.behind) {
            (0, behind) => format!("{} behind {}", commits(behind), self.name),
            (ahead, 0) => format!("{} ahead of {}", commits(ahead), self.name),
            (ahead, behind) => format!(
                "{} ahead of and {} behind {}",
                commits(ahead),
                commits(behind),
                self.name
            ),
        }
    }

    /// What a change based here would get wrong.
    fn consequence(&self) -> String {
        match (self.ahead, self.behind) {
            (0, _) => format!(
                "so anything merged into {} since is missing from its changes",
                self.name
            ),
            (_, 0) => format!(
                "so its pull request would carry commits {} does not have",
                self.name
            ),
            (ahead, behind) => format!(
                "so its pull request would carry {ahead} commit{} {} does not have and miss {} it has",
                if ahead == 1 { "" } else { "s" },
                self.name,
                behind
            ),
        }
    }

    /// The object `graft new --json` and `graft ls --json` report:
    /// `{name, behind, ahead}`.
    pub(crate) fn json(&self) -> serde_json::Value {
        serde_json::json!({"name": self.name, "behind": self.behind, "ahead": self.ahead})
    }
}

/// The ref a new graft is based on.
pub(crate) struct Base {
    /// The ref as written: `--from`'s value, `[new] from`, or `HEAD`.
    pub spec: String,
    /// The branch Root's HEAD is on, when the base is Root's HEAD and it is
    /// on one; `None` when the base was asked for, or HEAD is detached.
    head: Option<String>,
    /// The commit the base resolved to.
    pub commit: CommitId,
    /// How the base stands against the default branch, when that is known.
    pub against: Option<Against>,
}

impl Base {
    /// Resolves the base of a new graft: `--from`, then `[new] from`, then
    /// Root's HEAD.
    ///
    /// # Errors
    ///
    /// [`graft_root::RootError::BadRevision`] if the ref names no commit.
    pub(crate) fn resolve(
        repo: &Repo,
        from: Option<&str>,
        config: Option<&str>,
    ) -> anyhow::Result<Self> {
        let (spec, asked) = match (from, config) {
            (Some(from), _) => (from, true),
            (None, Some(config)) => (config, true),
            (None, None) => ("HEAD", false),
        };
        let commit = repo
            .resolve_commit(spec)
            .with_context(|| format!("resolving the base {spec}"))?;
        let head = if asked { None } else { head_branch(repo) };
        let against = Default::load(repo).against(repo, &commit);
        Ok(Self {
            spec: spec.to_owned(),
            head,
            commit,
            against,
        })
    }

    /// What to record and show as where the base came from: the branch
    /// Root's HEAD is on, or the ref as written.
    pub(crate) fn label(&self) -> &str {
        self.head.as_deref().unwrap_or(&self.spec)
    }

    /// The warning for a graft cut from Root's HEAD that is not the default
    /// branch, or `None` when the base was asked for or already matches it.
    pub(crate) fn warning(&self, name: &GraftName) -> Option<String> {
        let against = self.against.as_ref().filter(|a| !a.same())?;
        let origin = match &self.head {
            Some(branch) => format!("Root's HEAD on {branch}"),
            None => "Root's HEAD (detached)".to_owned(),
        };
        let cli = format!("`graft new <name> --from {}`", against.name);
        let tool = format!("graft_new with from: \"{}\"", against.name);
        let next = crate::agent::suggest(&cli, &tool);
        Some(format!(
            "graft {name} was cut from {origin} at {short}, {phrase}; {consequence}; create the next one with {next}, or set `[new] from = \"{default}\"` in config.toml",
            short = self.commit.short(7),
            phrase = against.phrase(),
            consequence = against.consequence(),
            default = against.name,
        ))
    }
}

/// The branch Root is checked out on, if it is on one.
fn head_branch(repo: &Repo) -> Option<String> {
    let full = repo.head_ref().ok().flatten()?;
    Some(full.strip_prefix("refs/heads/").unwrap_or(&full).to_owned())
}
