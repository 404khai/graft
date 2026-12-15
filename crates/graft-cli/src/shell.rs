//! The shell that runs a repository command from `graft.toml` (ADR 0048).
//!
//! Integrate's test gate and resolver, and Radar's behaviour checks, are
//! shell commands belonging to the repository. They run under `bash` when
//! it is on `PATH` and `sh` otherwise: on Debian and Ubuntu `sh` is
//! `dash`, which rejects arrays, `[[ ... ]]`, `function` and `local`,
//! which most test suites use. `[integrate] shell` pins another shell.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use anyhow::bail;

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
/// else [`default_program`]. The returned path is absolute, so messages
/// can name it and a run is not at the mercy of a later `PATH` change.
///
/// # Errors
///
/// When `configured` does not name an executable: a shell named in
/// `graft.toml` must exist on the machine that lands the graft.
pub(crate) fn resolve(configured: Option<&str>) -> anyhow::Result<PathBuf> {
    match configured {
        None => {
            let program = default_program();
            Ok(find(&program.to_string_lossy()).unwrap_or_else(|| PathBuf::from(program)))
        }
        Some(name) => {
            if !name.contains('/') {
                if let Some(found) = find(name) {
                    return Ok(found);
                }
                bail!(
                    "integrate shell `{name}` is not an executable on PATH; \
                     set [integrate] shell to a program that exists on this machine"
                );
            }
            let path = PathBuf::from(name);
            if is_executable(&path) {
                Ok(path)
            } else {
                bail!(
                    "integrate shell `{name}` is not an executable file; \
                     set [integrate] shell to a program that exists on this machine"
                )
            }
        }
    }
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
        let bash = resolve(None).unwrap();
        assert!(bash.is_absolute(), "{}", bash.display());
        assert!(is_executable(&bash));
        assert!(resolve(Some("/bin/sh")).unwrap().is_absolute());
        let missing = resolve(Some("graft-no-such-shell"));
        assert!(missing.is_err());
        assert!(
            missing
                .unwrap_err()
                .to_string()
                .contains("not an executable"),
            "the error names the problem"
        );
        assert!(resolve(Some("/nonexistent/sh")).is_err());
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
        let resolved = resolve(None).unwrap();
        assert_eq!(
            resolved.file_name().unwrap().to_string_lossy(),
            expected,
            "{}",
            resolved.display()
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
}
