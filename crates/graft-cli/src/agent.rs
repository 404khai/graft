//! Output for agents driving `graft` through `graft mcp` (ADR 0025).
//!
//! The MCP server runs this binary with `GRAFT_MCP=1`. Then hints name the
//! MCP tools instead of CLI commands, and a failure ends with one JSON line
//! on stderr, `{"error":{"code":…,"message":…,"hint":…}}`, so an agent can
//! tell why a call failed without matching on its wording.

use std::fmt;
use std::io::Write as _;

use graft_core::InvalidGraftName;

/// Set by `graft mcp` for the commands it runs.
pub(crate) const ENV: &str = "GRAFT_MCP";

/// Whether this process runs on behalf of `graft mcp`.
pub(crate) fn is_mcp() -> bool {
    std::env::var_os(ENV).is_some_and(|v| v == "1")
}

/// The way to suggest doing something: the MCP tool under `graft mcp`,
/// else the CLI command. Callers that build the wording from a graft name
/// pass `&String`; literals keep working.
pub(crate) fn suggest<'a>(cli: &'a str, tool: &'a str) -> &'a str {
    if is_mcp() { tool } else { cli }
}

/// A failure with a stable code for agents, and an optional next step.
#[derive(Debug)]
pub(crate) struct Coded {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
}

impl fmt::Display for Coded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)?;
        if let Some(h) = &self.hint {
            write!(f, "; {h}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Coded {}

/// An error with `code`, `message` and an optional `hint`.
pub(crate) fn coded(
    code: &'static str,
    message: impl Into<String>,
    hint: Option<String>,
) -> anyhow::Error {
    anyhow::Error::new(Coded {
        code,
        message: message.into(),
        hint,
    })
}

/// The code of `e`: the first [`Coded`] in its chain, `invalid_name` for
/// a bad graft name, else the code its store refusal carries, else `failed`.
pub(crate) fn code_of(e: &anyhow::Error) -> &'static str {
    for cause in e.chain() {
        if let Some(c) = cause.downcast_ref::<Coded>() {
            return c.code;
        }
        if cause.downcast_ref::<InvalidGraftName>().is_some() {
            return "invalid_name";
        }
        if let Some(store) = cause.downcast_ref::<graft_store::StoreError>() {
            match store {
                graft_store::StoreError::NotRegistered { .. } => return "not_registered",
                graft_store::StoreError::NoRepositoryHere { .. } => return "not_a_repository",
                _ => {}
            }
        }
    }
    "failed"
}

/// The one next step a store refusal implies, worded for the surface this
/// process serves. The refusal itself states the facts; which command or
/// tool turns them into a Root, an adopted directory or a created graft is
/// this layer's to say, because only it knows whether it is `graft` or
/// `graft mcp` that will be read.
fn store_hint(store: &graft_store::StoreError) -> Option<String> {
    match store {
        graft_store::StoreError::NotRegistered {
            path,
            adoptable,
            shares_history_with,
        } => Some(not_registered_hint(
            path,
            adoptable.as_deref(),
            shares_history_with.as_deref(),
        )),
        graft_store::StoreError::NoRepositoryHere { roots, .. } => Some(no_repository_hint(roots)),
        _ => None,
    }
}

/// The step for a repository that is not a Root yet: adopt it where it is
/// when it reads a Root's objects, else make it a Root of its own, saying
/// when that Root is a second one for the same project.
fn not_registered_hint(
    path: &std::path::Path,
    adoptable: Option<&std::path::Path>,
    shares_history_with: Option<&std::path::Path>,
) -> String {
    let dir = path.display();
    if let Some(root) = adoptable {
        return if is_mcp() {
            format!(
                "this checkout reads the Root at {}, so graft_adopt with path: \"{dir}\" registers it there where it is; graft_init would make it a Root of its own instead",
                root.display()
            )
        } else {
            format!(
                "this checkout reads the Root at {}, so `graft adopt {dir}` in that Root registers it there where it is; `graft init` here would make it a Root of its own instead",
                root.display()
            )
        };
    }
    if let Some(root) = shares_history_with {
        // `graft init` gives this checkout a Root of its own, and so grafts
        // of its own: work done in them lands here and never in the Root
        // this one shares history with. A checkout that reads that Root's
        // objects is the one case where the work *can* land there, through
        // `graft adopt` (which refuses a clone with its own object store,
        // saying why).
        return if is_mcp() {
            format!(
                "call graft_init to register it as its own Root, with its own grafts: it shares history with the Root at {}, and a graft of either Root can never land in the other; a checkout that reads that Root's object store (a worktree of it, or a clone whose objects/info/alternates lists it) is registered where it is by graft_adopt with path: \"{dir}\"",
                root.display()
            )
        } else {
            format!(
                "run `graft init` to register it as its own Root, with its own grafts: it shares history with the Root at {}, and a graft of either Root can never land in the other; a checkout that reads that Root's object store (a worktree of it, or a clone whose objects/info/alternates lists it) is registered where it is by `graft adopt {dir}` in that Root",
                root.display()
            )
        };
    }
    suggest(
        "run `graft init` to register it as a Root; its files stay where they are",
        "call graft_init to register it as a Root; its files stay where they are",
    )
    .to_owned()
}

/// The step for a directory in no repository: start from the directory, not
/// from a Root, unless one is registered elsewhere and can be named.
fn no_repository_hint(roots: &[std::path::PathBuf]) -> String {
    if let Some(first) = roots.first() {
        let first = first.display();
        return if is_mcp() {
            format!(
                "this server runs in a directory that is not a git repository; start graft mcp in {first} instead, or `git init` here and then graft_init"
            )
        } else {
            format!(
                "graft runs inside a git repository: `cd` into {first} (or pass `--root {first}`), or `git init` here and then `graft init`"
            )
        };
    }
    suggest(
        "graft runs inside a git repository: `cd` into your project, or `git init` here and then `graft init`",
        "graft runs inside a git repository: start graft mcp in the repository, or `git init` here and then call graft_init",
    )
    .to_owned()
}

/// The hint of `e`: a store refusal's next step, else the first [`Coded`]'s.
pub(crate) fn hint_of(e: &anyhow::Error) -> Option<String> {
    for cause in e.chain() {
        if let Some(store) = cause.downcast_ref::<graft_store::StoreError>()
            && let Some(hint) = store_hint(store)
        {
            return Some(hint);
        }
    }
    e.chain()
        .find_map(|c| c.downcast_ref::<Coded>())
        .and_then(|c| c.hint.clone())
}

/// `e`'s message chain without the hint, which is reported on its own.
fn message_of(e: &anyhow::Error) -> String {
    e.chain()
        .map(|c| match c.downcast_ref::<Coded>() {
            Some(coded) => coded.message.clone(),
            None => c.to_string(),
        })
        .collect::<Vec<_>>()
        .join(": ")
}

/// `e` as the CLI prints it: what is wrong, then the one next step.
pub(crate) fn text(e: &anyhow::Error) -> String {
    match hint_of(e) {
        Some(hint) => format!("{}; {hint}", message_of(e)),
        None => message_of(e),
    }
}

/// The JSON line that reports `e` to `graft mcp`.
pub(crate) fn error_json(e: &anyhow::Error) -> String {
    line(code_of(e), &message_of(e), hint_of(e).as_deref())
}

fn line(code: &str, message: &str, hint: Option<&str>) -> String {
    serde_json::json!({
        "error": {"code": code, "message": message, "hint": hint}
    })
    .to_string()
}

/// For a command that fails without returning an error (it still prints
/// its result): under `graft mcp`, writes the JSON error line to stderr.
pub(crate) fn report_failure(code: &str, message: &str, hint: Option<&str>) {
    if is_mcp() {
        let _ = writeln!(std::io::stderr(), "{}", line(code, message, hint));
    }
}

/// Under `graft mcp`, writes how a `graft run` command ended to stderr as
/// `{"run":{"exit_code","signal","duration_ms","sandbox"}}`, for `graft_run`.
pub(crate) fn report_run(
    status: std::process::ExitStatus,
    took: std::time::Duration,
    sandbox: &crate::run::SandboxReport,
) {
    if !is_mcp() {
        return;
    }
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal: Option<i32> = None;
    let v = serde_json::json!({
        "run": {
            "exit_code": status.code(),
            "signal": signal,
            "duration_ms": u64::try_from(took.as_millis()).unwrap_or(u64::MAX),
            "sandbox": {"confined": true, "denied": sandbox.denied, "hint": sandbox.hint},
        }
    });
    let _ = writeln!(std::io::stderr(), "{v}");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_come_from_the_chain() {
        let e = coded(
            "not_found",
            "no graft named a",
            Some("see graft_list".into()),
        )
        .context("integrating a");
        assert_eq!(code_of(&e), "not_found");
        let v: serde_json::Value = serde_json::from_str(&error_json(&e)).unwrap();
        assert_eq!(v["error"]["code"], "not_found");
        assert_eq!(v["error"]["hint"], "see graft_list");
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .ends_with("no graft named a")
        );
        assert!(
            v["error"]["message"]
                .as_str()
                .unwrap()
                .starts_with("integrating a: no graft named a")
        );
        let bad = "Bad_Name".parse::<graft_core::GraftName>().unwrap_err();
        assert_eq!(code_of(&anyhow::Error::new(bad)), "invalid_name");
        assert_eq!(code_of(&anyhow::anyhow!("boom")), "failed");
    }
}
