//! A suggested `[radar] test` command, detected from the files that mark a
//! project type. Nothing here enables a command: callers show the
//! suggestion, and only an explicit request writes it to `graft.toml`,
//! which `graft trust` must still approve.

use serde::Deserialize;

/// npm's placeholder `test` script in a fresh `package.json`.
const NPM_PLACEHOLDER: &str = "no test specified";

/// A `[radar] test` command suggested for a detected project type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadarSuggestion {
    /// The project type, as users name it (`Cargo`, `Go`, `pytest`, ...).
    pub project: &'static str,
    /// The command to put under `[radar] test`.
    pub test: String,
}

impl RadarSuggestion {
    /// The TOML to add to `graft.toml`.
    #[must_use]
    pub fn snippet(&self) -> String {
        format!(
            "[radar]\ntest = {}\n",
            toml::Value::String(self.test.clone())
        )
    }
}

/// `graft.toml`'s text with a `[radar]` table holding `test` appended, or
/// `None` if the text already has a `[radar]` table (or is not TOML).
#[must_use]
pub fn append_radar_test(toml_text: &str, test: &str) -> Option<String> {
    let table: toml::Table = toml::from_str(toml_text).ok()?;
    if table.contains_key("radar") {
        return None;
    }
    let snippet = RadarSuggestion {
        project: "",
        test: test.to_owned(),
    }
    .snippet();
    let sep = match toml_text {
        "" => "",
        t if t.ends_with("\n\n") => "",
        t if t.ends_with('\n') => "\n",
        _ => "\n\n",
    };
    Some(format!("{toml_text}{sep}{snippet}"))
}

#[derive(Deserialize)]
struct PackageJson {
    #[serde(default)]
    scripts: std::collections::BTreeMap<String, String>,
}

/// Detects the project type from the repository's top-level files and
/// suggests a test command for it. `read` returns a top-level file's text,
/// or `None` if it does not exist. The first match wins, in this order:
/// Cargo, Go, a `package.json` with a real `test` script (run with the
/// package manager its lockfile names), then pytest.
pub fn suggest_radar_test(read: impl Fn(&str) -> Option<String>) -> Option<RadarSuggestion> {
    let exists = |f: &str| read(f).is_some();
    let found = |project, test: &str| {
        Some(RadarSuggestion {
            project,
            test: test.to_owned(),
        })
    };
    if exists("Cargo.toml") {
        return found("Cargo", "cargo test -q");
    }
    if exists("go.mod") {
        return found("Go", "go test ./...");
    }
    if let Some(text) = read("package.json") {
        let has_test = serde_json::from_str::<PackageJson>(&text)
            .ok()
            .and_then(|p| p.scripts.get("test").cloned())
            .is_some_and(|t| !t.trim().is_empty() && !t.contains(NPM_PLACEHOLDER));
        if has_test {
            let runner = if exists("pnpm-lock.yaml") {
                "pnpm test"
            } else if exists("yarn.lock") {
                "yarn test"
            } else if exists("bun.lock") || exists("bun.lockb") {
                "bun run test"
            } else {
                "npm test"
            };
            return found("package.json", runner);
        }
    }
    let pytest = exists("pytest.ini")
        || exists("conftest.py")
        || read("pyproject.toml").is_some_and(|t| t.contains("pytest"))
        || read("setup.cfg").is_some_and(|t| t.contains("[tool:pytest]"))
        || read("tox.ini").is_some_and(|t| t.contains("[pytest]"));
    if pytest {
        return found("pytest", "python3 -m pytest -q");
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn suggest(files: &[(&str, &str)]) -> Option<(&'static str, String)> {
        suggest_radar_test(|f| {
            files
                .iter()
                .find(|(n, _)| *n == f)
                .map(|(_, t)| (*t).to_owned())
        })
        .map(|s| (s.project, s.test))
    }

    #[test]
    fn detects_each_project_type() {
        assert_eq!(
            suggest(&[("Cargo.toml", "[package]\n")]),
            Some(("Cargo", "cargo test -q".into()))
        );
        assert_eq!(
            suggest(&[("go.mod", "module x\n")]),
            Some(("Go", "go test ./...".into()))
        );
        let pkg = r#"{"scripts": {"test": "vitest run"}}"#;
        assert_eq!(
            suggest(&[("package.json", pkg)]),
            Some(("package.json", "npm test".into()))
        );
        assert_eq!(
            suggest(&[("package.json", pkg), ("pnpm-lock.yaml", "")]),
            Some(("package.json", "pnpm test".into()))
        );
        assert_eq!(
            suggest(&[("package.json", pkg), ("yarn.lock", "")]),
            Some(("package.json", "yarn test".into()))
        );
        assert_eq!(
            suggest(&[("package.json", pkg), ("bun.lock", "")]),
            Some(("package.json", "bun run test".into()))
        );
        assert_eq!(
            suggest(&[("pyproject.toml", "[tool.pytest.ini_options]\n")]),
            Some(("pytest", "python3 -m pytest -q".into()))
        );
        assert_eq!(
            suggest(&[("conftest.py", "")]),
            Some(("pytest", "python3 -m pytest -q".into()))
        );
        assert_eq!(
            suggest(&[("setup.cfg", "[tool:pytest]\n")]),
            Some(("pytest", "python3 -m pytest -q".into()))
        );
    }

    #[test]
    fn suggests_nothing_without_a_real_test_command() {
        assert_eq!(suggest(&[]), None);
        assert_eq!(suggest(&[("README.md", "hi\n")]), None);
        let placeholder = r#"{"scripts": {"test": "echo \"Error: no test specified\" && exit 1"}}"#;
        assert_eq!(suggest(&[("package.json", placeholder)]), None);
        assert_eq!(suggest(&[("package.json", "{}")]), None);
        assert_eq!(suggest(&[("package.json", "not json")]), None);
        assert_eq!(
            suggest(&[("pyproject.toml", "[project]\nname = \"x\"\n")]),
            None
        );
    }

    #[test]
    fn cargo_wins_over_package_json() {
        let pkg = r#"{"scripts": {"test": "jest"}}"#;
        assert_eq!(
            suggest(&[("package.json", pkg), ("Cargo.toml", "")]).map(|s| s.0),
            Some("Cargo")
        );
    }

    #[test]
    fn appends_a_radar_table_only_when_there_is_none() {
        assert_eq!(
            append_radar_test("", "make test").as_deref(),
            Some("[radar]\ntest = \"make test\"\n")
        );
        let layer =
            "[[layer]]\npath = \"target\"\ninputs = [\"Cargo.lock\"]\nbuild = \"cargo build\"";
        let out = append_radar_test(layer, "cargo test -q").unwrap();
        assert_eq!(
            out,
            format!("{layer}\n\n[radar]\ntest = \"cargo test -q\"\n")
        );
        assert_eq!(
            crate::parse_radar(&out, "graft.toml")
                .unwrap()
                .test
                .as_deref(),
            Some("cargo test -q")
        );
        assert_eq!(append_radar_test("[radar]\ntimeout_secs = 5\n", "x"), None);
        assert_eq!(append_radar_test("not = [toml", "x"), None);
    }

    #[test]
    fn snippet_is_valid_radar_toml() {
        let s = RadarSuggestion {
            project: "x",
            test: r#"sh -c "echo \"hi\"""#.into(),
        };
        let spec = crate::parse_radar(&s.snippet(), "graft.toml").unwrap();
        assert_eq!(spec.test.as_deref(), Some(s.test.as_str()));
        assert_eq!(
            RadarSuggestion {
                project: "Cargo",
                test: "cargo test -q".into()
            }
            .snippet(),
            "[radar]\ntest = \"cargo test -q\"\n"
        );
    }
}
