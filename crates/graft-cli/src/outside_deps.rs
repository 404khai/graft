//! Path dependencies that point outside a Root.
//!
//! A graft lives under `$GRAFT_HOME/roots/<id>/mounts/<name>`, not beside
//! the repository, so a relative dependency such as
//! `path = "../secant"` resolves to a directory that does not exist inside
//! it. `graft init` and `graft doctor` report such a dependency once, and
//! name the two ways out: a git or registry dependency, or building in Root.

use std::path::{Component, Path, PathBuf};

/// How deep below a Root to look for manifests, matching the dependency
/// scan: a Cargo workspace keeps its members one or two levels down.
const MAX_DEPTH: usize = 3;

/// One dependency whose declared path resolves outside the Root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OutsideDep {
    /// The dependency's name (or the path when the manifest has no name).
    pub(crate) name: String,
    /// The declared path, as written.
    pub(crate) path: String,
    /// The manifest, relative to the Root.
    pub(crate) manifest: PathBuf,
}

/// The one line `graft init` and `graft doctor` print, or `None` when no
/// dependency points outside the Root.
pub(crate) fn describe(root: &Path) -> Option<String> {
    let found = scan(root);
    let first = found.first()?;
    let more = if found.len() > 1 {
        format!(" (and {} more)", found.len() - 1)
    } else {
        String::new()
    };
    Some(format!(
        "path dependency {} in {} points outside this Root and will not resolve inside a graft{more}; use a git or registry dependency, or build in Root",
        first.path,
        first.manifest.display()
    ))
}

/// Every path dependency under `root` whose target lies outside it.
pub(crate) fn scan(root: &Path) -> Vec<OutsideDep> {
    let canonical = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let mut found = Vec::new();
    let mut level = vec![canonical.clone()];
    for _ in 0..=MAX_DEPTH {
        let mut next = Vec::new();
        for dir in level {
            for name in ["Cargo.toml", "package.json", "go.mod"] {
                let manifest = dir.join(name);
                if !manifest.is_file() {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&manifest) else {
                    continue;
                };
                let rel = manifest
                    .strip_prefix(&canonical)
                    .unwrap_or(&manifest)
                    .to_owned();
                let deps = match name {
                    "Cargo.toml" => cargo_paths(&text),
                    "package.json" => npm_paths(&text),
                    _ => go_paths(&text),
                };
                for (dep, path) in deps {
                    if is_outside(&canonical, &dir, &path) {
                        found.push(OutsideDep {
                            name: dep,
                            path,
                            manifest: rel.clone(),
                        });
                    }
                }
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let file_name = entry.file_name();
                if file_name == ".git"
                    || file_name == "node_modules"
                    || file_name == "target"
                    || file_name == "vendor"
                {
                    continue;
                }
                let is_dir = entry.file_type().is_ok_and(|t| t.is_dir());
                if is_dir {
                    next.push(entry.path());
                }
            }
        }
        level = next;
    }
    found
}

/// Whether `raw`, declared in the manifest directory `dir`, resolves outside
/// `root` (both absolute).
fn is_outside(root: &Path, dir: &Path, raw: &str) -> bool {
    let trimmed = raw.strip_prefix("file:").unwrap_or(raw);
    let joined = dir.join(trimmed);
    let resolved = joined.canonicalize().unwrap_or_else(|_| normalize(&joined));
    !resolved.starts_with(root)
}

/// Lexically resolves `.` and `..` without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Path dependencies declared in a Cargo.toml: `(name, path)`.
fn cargo_paths(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    // The dependency the current `[dependencies.foo]` table is for.
    let mut table_dep: Option<String> = None;
    let mut in_deps = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            let header = line.trim_matches(|c| c == '[' || c == ']').trim();
            let parts: Vec<&str> = header.split('.').map(str::trim).collect();
            let dep_index = parts.iter().position(|p| {
                matches!(
                    *p,
                    "dependencies" | "dev-dependencies" | "build-dependencies"
                )
            });
            in_deps = dep_index.is_some();
            table_dep = dep_index
                .and_then(|i| parts.get(i + 1))
                .map(|dep| dep.trim_matches(|c| c == '\'' || c == '"').to_owned());
            continue;
        }
        if !in_deps || line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key
            .trim()
            .trim_matches(|c| c == '\'' || c == '"')
            .to_owned();
        let value = value.trim();
        let path = if table_dep.is_some() {
            if key != "path" {
                continue;
            }
            value.trim_matches(|c| c == '\'' || c == '"').to_owned()
        } else {
            let Some(path) = quoted_path(value) else {
                continue;
            };
            path
        };
        let name = table_dep.clone().unwrap_or(key);
        found.push((name, path));
    }
    found
}

/// The quoted value of a `path =` key in `text`, if one is present.
fn quoted_path(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut i = 0;
    while i + 4 <= bytes.len() {
        if &bytes[i..i + 4] == b"path"
            && (i == 0 || is_delim(bytes[i - 1]))
            && bytes
                .get(i + 4)
                .is_some_and(|b| b.is_ascii_whitespace() || *b == b'=')
        {
            let mut j = i + 4;
            while j < bytes.len() && (bytes[j].is_ascii_whitespace() || bytes[j] == b'=') {
                j += 1;
            }
            if let Some(&quote) = bytes.get(j)
                && (quote == b'"' || quote == b'\'')
            {
                let start = j + 1;
                if let Some(end) = bytes[start..].iter().position(|&b| b == quote) {
                    return Some(text[start..start + end].to_owned());
                }
                return None;
            }
        }
        i += 1;
    }
    None
}

fn is_delim(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'{' | b',' | b'.' | b'[')
}

/// `file:` dependencies declared in a package.json: `(name, path)`.
fn npm_paths(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(at) = rest.find("file:") {
        let after = &rest[at + "file:".len()..];
        let path: String = after.chars().take_while(|c| *c != '"').collect();
        let before = rest[..at].trim_end();
        let key_part = before.strip_suffix('"').unwrap_or(before).trim_end();
        let key_part = key_part.strip_suffix(':').unwrap_or(key_part).trim_end();
        let name = key_part
            .strip_suffix('"')
            .and_then(|s| s.rfind('"').map(|i| s[i + 1..].to_owned()))
            .unwrap_or_else(|| path.clone());
        found.push((name, path));
        rest = &after[after.find('"').unwrap_or(after.len())..];
    }
    found
}

/// Local `replace` directives in a go.mod: `(module, path)`.
fn go_paths(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with("replace ") {
            continue;
        }
        if let Some((left, right)) = line.split_once("=>") {
            let left = left.trim_start_matches("replace ").trim();
            let name = left.split_whitespace().next().unwrap_or(left).to_owned();
            let path = right.split_whitespace().next().unwrap_or("").to_owned();
            if path.starts_with('.') {
                found.push((name, path));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cargo_inline_and_table_paths() {
        let text = "[package]\nname = \"app\"\n\n[dependencies]\nsecant = { path = \"../secant\" }\nserde = \"1\"\n\n[dependencies.other]\npath = '../other'\n\n[lib]\npath = \"src/lib.rs\"\n";
        assert_eq!(
            cargo_paths(text),
            vec![
                ("secant".to_owned(), "../secant".to_owned()),
                ("other".to_owned(), "../other".to_owned())
            ]
        );
    }

    #[test]
    fn npm_and_go_paths() {
        assert_eq!(
            npm_paths("{\"dependencies\": {\"secant\": \"file:../secant\"}}\n"),
            vec![("secant".to_owned(), "../secant".to_owned())]
        );
        assert_eq!(
            go_paths("replace secant => ../secant\n"),
            vec![("secant".to_owned(), "../secant".to_owned())]
        );
        assert_eq!(
            go_paths("replace secant => example.com/secant v1.0.0\n"),
            Vec::<(String, String)>::new()
        );
    }

    #[test]
    fn a_path_inside_the_root_is_not_outside() {
        let root = std::env::temp_dir().join("graft-outside-deps-test-root");
        let inside = root.join("crates/app");
        assert!(!is_outside(&root, &inside, "../../other"));
        assert!(is_outside(&root, &inside, "../../../secant"));
    }
}
