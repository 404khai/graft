//! The shell that runs a repository command from `graft.toml` (ADR 0053).
//!
//! Integrate's test gate and resolver, Radar's behaviour checks, blueprint
//! setup commands, and layer `build` and `toolchain` commands are shell
//! commands belonging to the repository. They run under the shell the
//! repository names in `[shell] program` (ADR 0055), narrowed per table by
//! `[integrate] shell` and `[radar] shell`, and by default under `bash`
//! when it is on `PATH` and `sh` otherwise: on Debian and Ubuntu `sh` is
//! `dash`, which rejects arrays, `[[ ... ]]`, `function` and `local`,
//! which most suites and build scripts use.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::{Context, bail};
use graft_blueprint::{BLUEPRINT_FILE, parse_shell};
use graft_core::CommitId;
use graft_root::Repo;

/// A resolved shell, and the setting that named it.
#[derive(Debug)]
pub(crate) struct Shell {
    /// The path that runs, absolute so messages can name it and a run is
    /// not at the mercy of a later `PATH` change.
    program: PathBuf,
    /// The setting's value as written, if one was given. This (never the
    /// resolved path) is what goes into an approval hash, because the
    /// resolved path differs between machines (ADR 0053).
    configured: Option<String>,
}

impl Shell {
    /// The program to start for a command.
    pub(crate) fn program(&self) -> &Path {
        &self.program
    }

    /// The shell as the repository named it, for an approval hash.
    pub(crate) fn configured(&self) -> Option<&str> {
        self.configured.as_deref()
    }

    /// ` (shell bash)` for an approval list, or nothing when the
    /// repository names no shell and the default runs.
    pub(crate) fn note(&self) -> String {
        self.configured
            .as_deref()
            .map(|s| format!(" (shell {s})"))
            .unwrap_or_default()
    }
}

/// The shell used when `graft.toml` names none: `bash` if it is on
/// `PATH`, else `sh`.
#[must_use]
pub(crate) fn default_program() -> OsString {
    if find("bash").is_some() {
        OsString::from("bash")
    } else {
        OsString::from("sh")
    }
}

/// The shell to run repository commands under: `configured` when given,
/// else [`default_program`]. `setting` names where it came from, for
/// messages (`integrate shell`, `[shell] program`).
///
/// # Errors
///
/// When `configured` does not name an executable: a shell named in
/// `graft.toml` must exist on the machine that runs the command.
pub(crate) fn resolve(setting: &str, configured: Option<&str>) -> anyhow::Result<Shell> {
    let program = match configured {
        None => {
            let program = default_program();
            find(&program.to_string_lossy()).unwrap_or_else(|| PathBuf::from(program))
        }
        Some(name) => {
            if !name.contains('/') {
                if let Some(found) = find(name) {
                    return Ok(Shell {
                        program: found,
                        configured: Some(name.to_owned()),
                    });
                }
                bail!(
                    "{setting} `{name}` is not an executable on PATH; \
                     set {setting} to a program that exists on this machine"
                );
            }
            let path = PathBuf::from(name);
            if !is_executable(&path) {
                bail!(
                    "{setting} `{name}` is not an executable file; \
                     set {setting} to a program that exists on this machine"
                );
            }
            path
        }
    };
    Ok(Shell {
        program,
        configured: configured.map(str::to_owned),
    })
}

/// The repository's shell at `base`: `[shell] program`, else the default.
/// Layer builds and blueprint setup run under it (ADR 0055).
pub(crate) fn for_graft(repo: &Repo, base: &CommitId) -> anyhow::Result<Shell> {
    let Some(text) = repo.read_file_at(base, Path::new(BLUEPRINT_FILE))? else {
        return resolve("[shell] program", None);
    };
    let text = String::from_utf8(text).context("graft.toml is not valid UTF-8")?;
    resolve(
        "[shell] program",
        parse_shell(&text, BLUEPRINT_FILE)?.as_deref(),
    )
}

/// Whether `program` is a bash build, named `bash` or `bash5` or
/// `bash3.2` (as Homebrew and older macOS call it) rather than `sh`,
/// `dash`, `zsh` or `fish`, which reject different syntax.
#[must_use]
pub(crate) fn is_bash(program: &Path) -> bool {
    program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.starts_with("bash") && !n.contains("shc"))
}

/// Whether a failed command's output is a shell syntax error rather than
/// a failing test. Bash and dash word it differently; both name the token
/// they could not parse.
#[must_use]
pub(crate) fn is_syntax_error(output: &str) -> bool {
    [
        "Syntax error",
        "syntax error near unexpected token",
        "syntax error:",
        // A bash-only builtin that dash does not have reports itself this
        // way; a missing external command says `npm: not found` instead,
        // which is a real failure and keeps its own message.
        "[[: not found",
        "[[ : not found",
    ]
    .iter()
    .any(|needle| output.contains(needle))
}

/// A line explaining a failure whose output is a shell syntax error
/// rather than a failing command: which shell ran it and, when that is
/// not bash, the setting that changes it. `failing` names what failed
/// ("test", "build"), `setting` how to spell the fix.
#[must_use]
pub(crate) fn syntax_hint(shell: &Shell, failing: &str, setting: &str, output: &str) -> String {
    if !is_syntax_error(output) {
        return String::new();
    }
    let ran = format!("the command ran under `{}`", shell.program().display());
    let fix = if is_bash(shell.program()) {
        String::new()
    } else {
        format!("; if the command uses bash syntax, set `{setting} = \"bash\"`")
    };
    format!("\nhint: that is a shell syntax error, not a failing {failing}: {ran}{fix}\n")
}

/// `name` from `$PATH`, if it is an executable file.
fn find(name: &str) -> Option<PathBuf> {
    if name.contains('/') {
        let path = PathBuf::from(name);
        return is_executable(&path).then_some(path);
    }
    let dirs = std::env::var_os("PATH")?;
    std::env::split_paths(&dirs)
        .map(|dir| dir.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_configured_shell_must_exist() {
        let bash = resolve("[shell] program", None).unwrap();
        assert!(bash.program().is_absolute(), "{}", bash.program().display());
        assert!(is_executable(bash.program()));
        assert!(
            resolve("integrate shell", Some("/bin/sh"))
                .unwrap()
                .program()
                .is_absolute()
        );
        let missing = resolve("[shell] program", Some("graft-no-such-shell"));
        assert!(missing.is_err());
        let message = missing.unwrap_err().to_string();
        assert!(message.contains("not an executable"), "{message}");
        assert!(message.contains("[shell] program"), "{message}");
        assert!(resolve("radar shell", Some("/nonexistent/sh")).is_err());
    }

    #[test]
    fn a_named_shell_is_what_an_approval_covers() {
        let named = resolve("[shell] program", Some("sh")).unwrap();
        assert_eq!(named.configured(), Some("sh"));
        assert_eq!(named.note(), " (shell sh)");
        let default = resolve("[shell] program", None).unwrap();
        assert_eq!(default.configured(), None);
        assert_eq!(default.note(), "");
    }

    #[test]
    fn bash_builds_are_recognised() {
        assert!(is_bash(Path::new("/usr/bin/bash")));
        assert!(is_bash(Path::new("/opt/homebrew/bin/bash5")));
        assert!(is_bash(Path::new("/usr/local/bin/bash3.2")));
        for other in ["/bin/sh", "/bin/dash", "/bin/zsh", "/usr/bin/fish"] {
            assert!(!is_bash(Path::new(other)), "{other}");
        }
    }

    #[test]
    fn bash_is_preferred_when_present() {
        let expected = if find("bash").is_some() { "bash" } else { "sh" };
        assert_eq!(default_program(), expected);
        let resolved = resolve("[shell] program", None).unwrap();
        assert_eq!(
            resolved.program().file_name().unwrap().to_string_lossy(),
            expected,
            "{}",
            resolved.program().display()
        );
    }

    #[test]
    fn shell_syntax_errors_are_told_from_test_failures() {
        assert!(is_syntax_error("sh: 1: Syntax error: \"(\" unexpected"));
        assert!(is_syntax_error(
            "/usr/bin/bash: -c: line 1: syntax error near unexpected token `;;'"
        ));
        assert!(is_syntax_error(
            "bash: -c: line 2: syntax error: unexpected end of file"
        ));
        assert!(is_syntax_error("/usr/bin/sh: 1: [[: not found"));
        assert!(!is_syntax_error("test_math ... FAILED"));
        assert!(!is_syntax_error("sh: 1: npm: not found"));
    }

    #[test]
    fn a_syntax_hint_names_the_setting() {
        let sh = resolve("[shell] program", Some("sh")).unwrap();
        let hint = syntax_hint(
            &sh,
            "build",
            "[shell] program",
            "/bin/sh: 1: Syntax error: \"(\" unexpected",
        );
        assert!(hint.contains("not a failing build"), "{hint}");
        assert!(hint.contains("set `[shell] program = \"bash\"`"), "{hint}");
        assert_eq!(syntax_hint(&sh, "test", "[shell] program", "x FAILED"), "");
    }
}
