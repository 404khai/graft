//! Dependency trees a tree holds, and the package-manager store each names.
//!
//! `graft new --clone-ignored web/node_modules` copies a dependency tree
//! verbatim, markers included, which is what makes a package manager trust
//! it: pnpm reads `node_modules/.modules.yaml`, compares its `layoutVersion`,
//! `storeDir` and `virtualStoreDir` with the ones it would write itself, and
//! runs nothing when they agree (ADR 0084).
//!
//! The one part of that marker a copy cannot keep true by itself is
//! `storeDir`: an absolute path, chosen per machine *and* per filesystem,
//! since pnpm resolves its content-addressable store onto the project's own
//! volume whenever `$HOME`'s store cannot be hard-linked into the project.
//! A graft lives under `$GRAFT_HOME`, often a different volume from `$HOME`,
//! so pnpm resolves a store the marker does not name, decides the cloned
//! tree was installed against another store, purges it, and — with no
//! terminal to answer the prompt — aborts with
//! `ERR_PNPM_ABORTED_REMOVE_MODULES_DIR_NO_TTY`.
//!
//! Graft leaves the marker alone: it tells the truth about where the
//! packages came from, and the store it names is the one those files were
//! hard-linked from. What a run gets instead is that store, named in the
//! configuration pnpm reads from the environment, so the cloned tree stays
//! trusted. When the store the marker names is not on this machine at all,
//! a non-interactive run is allowed the purge pnpm wants instead of aborting
//! on a prompt nobody can answer.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// The directory a package manager keeps its installed packages in.
const NODE_MODULES: &str = "node_modules";

/// How deep below a run's root to look for a dependency tree. A workspace
/// keeps its members one or two levels down (`web/`, `packages/app/`).
const MAX_DEPTH: usize = 3;

/// A package manager that leaves a marker in `node_modules`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Manager {
    /// `node_modules/.modules.yaml`.
    Pnpm,
    /// `node_modules/.package-lock.json`.
    Npm,
    /// `node_modules/.yarn-integrity` (Yarn 1) or `.yarn-state.yml` (Yarn 4
    /// with the `node_modules` linker).
    Yarn,
}

impl Manager {
    /// The name a user knows it by.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Pnpm => "pnpm",
            Self::Npm => "npm",
            Self::Yarn => "yarn",
        }
    }
}

/// One dependency tree found under a run's root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Tree {
    /// The `node_modules` directory, relative to the root scanned.
    pub(crate) path: PathBuf,
    /// The manager whose marker it holds, if any.
    pub(crate) manager: Option<Manager>,
    /// The manager version the marker names, where it names one.
    pub(crate) version: Option<String>,
    /// The store the marker records, where the manager records one: pnpm's
    /// `storeDir`, absolute.
    pub(crate) store: Option<PathBuf>,
}

impl Tree {
    /// Whether the store the marker names is on this machine, which is what
    /// decides whether a run can keep the tree trusted.
    pub(crate) fn store_is_here(&self) -> bool {
        self.store.as_ref().is_some_and(|s| s.is_dir())
    }
}

/// Every dependency tree at or below `root`, at most [`MAX_DEPTH`] levels
/// down, in the order found.
///
/// Only directories are visited, and a `node_modules` is recorded rather
/// than searched, so the cost is one `stat` per directory near the top of
/// the tree, not one per installed file.
pub(crate) fn scan(root: &Path) -> Vec<Tree> {
    let mut found = Vec::new();
    let mut level = vec![root.to_path_buf()];
    for _ in 0..=MAX_DEPTH {
        let mut next = Vec::new();
        for dir in level {
            let modules = dir.join(NODE_MODULES);
            if modules.is_dir() {
                found.push(read(&modules, root));
            }
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                if entry.file_name() == NODE_MODULES || entry.file_name() == ".git" {
                    continue;
                }
                if entry.file_type().is_ok_and(|t| t.is_dir()) {
                    next.push(entry.path());
                }
            }
        }
        level = next;
    }
    found
}

/// Reads the marker of the `node_modules` at `modules`, under `root`.
fn read(modules: &Path, root: &Path) -> Tree {
    let path = modules.strip_prefix(root).unwrap_or(modules).to_owned();
    if modules.join(".modules.yaml").is_file() {
        let marker = std::fs::read_to_string(modules.join(".modules.yaml")).unwrap_or_default();
        let (store, version) = pnpm_marker(&marker);
        return Tree {
            path,
            manager: Some(Manager::Pnpm),
            version,
            store,
        };
    }
    let yarn =
        modules.join(".yarn-integrity").is_file() || modules.join(".yarn-state.yml").is_file();
    let manager = if yarn {
        Some(Manager::Yarn)
    } else if modules.join(".package-lock.json").is_file() {
        Some(Manager::Npm)
    } else {
        None
    };
    Tree {
        path,
        manager,
        version: None,
        store: None,
    }
}

/// pnpm's `storeDir` and `packageManager` out of `.modules.yaml`.
///
/// The file is YAML in pnpm 9 and 10 and JSON in later versions; both are
/// read one `key: value` line at a time, which needs no YAML parser for two
/// flat keys.
fn pnpm_marker(text: &str) -> (Option<PathBuf>, Option<String>) {
    let mut store = None;
    let mut version = None;
    for line in text.lines() {
        let Some((key, value)) = pair(line) else {
            continue;
        };
        match key {
            "storeDir" => store = Some(PathBuf::from(value)),
            "packageManager" => version = Some(value.to_owned()),
            _ => {}
        }
    }
    (store, version)
}

/// The `key`, `value` of a flat `key: value` line, quotes and a trailing
/// comma removed.
fn pair(line: &str) -> Option<(&str, &str)> {
    let line = line.trim().trim_start_matches("- ");
    let (key, value) = line.split_once(':')?;
    let key = key.trim().trim_matches('"');
    let value = value.trim().trim_end_matches(',').trim_matches('"');
    if key.is_empty() || value.is_empty() || key.starts_with(['{', '[', '#']) {
        return None;
    }
    Some((key, value))
}

/// What a run needs in its environment to work with the trees under a
/// graft's root.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct RunEnv {
    /// Variables to add, after the operator's own environment and before a
    /// blueprint's, which has the last word.
    pub(crate) vars: Vec<(OsString, OsString)>,
    /// Something the run should tell the user, when a tree cannot be kept
    /// trusted and the run lets the manager rebuild it instead.
    pub(crate) note: Option<String>,
}

/// The environment a run in `root` needs for the dependency trees it holds.
///
/// `interactive` is whether a manager may prompt: a terminal is there to
/// answer. It decides only the fallback, where pnpm would purge a cloned
/// tree and needs someone to confirm.
pub(crate) fn run_env(root: &Path, interactive: bool) -> RunEnv {
    env_for(
        &scan(root),
        interactive,
        std::env::var_os("CI").is_some(),
        ["npm_config_store_dir", "pnpm_config_store_dir"]
            .iter()
            .any(|key| std::env::var_os(key).is_some()),
    )
}

/// [`run_env`] on trees already read, with what the operator's own
/// environment already says.
fn env_for(trees: &[Tree], interactive: bool, ci_set: bool, store_set: bool) -> RunEnv {
    let pnpm: Vec<&Tree> = trees
        .iter()
        .filter(|t| t.manager == Some(Manager::Pnpm))
        .collect();
    if pnpm.is_empty() {
        return RunEnv::default();
    }
    if let Some(store) = shared_store(&pnpm) {
        if store_set {
            // The operator chose a store on purpose: theirs wins.
            return RunEnv::default();
        }
        // pnpm reads configuration from `npm_config_*` and `pnpm_config_*`
        // alike; both are set so neither spelling loses.
        let mut env = RunEnv::default();
        for key in ["npm_config_store_dir", "pnpm_config_store_dir"] {
            env.vars
                .push((OsString::from(key), store.clone().into_os_string()));
        }
        return env;
    }
    if interactive || ci_set {
        // Nothing to say: pnpm can ask, or the operator already said yes.
        return RunEnv::default();
    }
    // The store the marker names is gone (or two markers disagree), so pnpm
    // will want to purge the cloned tree before running anything. `CI` is
    // the only switch it reads for that prompt, and without it the run
    // aborts on a question no one can answer. The tree pnpm rebuilds is the
    // graft's copy: the same packages come back from the store or the
    // registry, and Root's own tree is untouched.
    RunEnv {
        vars: vec![("CI".into(), "1".into())],
        note: Some(format!(
            "{}: the pnpm store this tree was installed from is not on this machine, so pnpm re-installs it in this graft instead of asking (CI=1); Root's copy is untouched",
            shown(&pnpm)
        )),
    }
}

/// The store every marker names, when they agree and it is on this machine.
fn shared_store(trees: &[&Tree]) -> Option<PathBuf> {
    let mut stores = trees.iter().filter_map(|t| t.store.clone());
    let first = stores.next()?;
    if stores.any(|s| s != first) || !first.is_dir() {
        return None;
    }
    Some(first)
}

/// The paths of `trees`, for a message.
fn shown(trees: &[&Tree]) -> String {
    trees
        .iter()
        .map(|t| t.path.display().to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

/// One line naming every dependency tree, its manager and its store, for
/// `graft doctor`. `top` is the tree the store paths are checked against: a
/// store inside it is one a graft would recreate as an untracked file.
pub(crate) fn describe(trees: &[Tree], top: &Path) -> String {
    if trees.is_empty() {
        return "none (no node_modules with a package-manager marker within 3 levels)".to_owned();
    }
    trees
        .iter()
        .map(|t| {
            let mut s = t.path.display().to_string();
            s.push_str(": ");
            match (t.manager, &t.version) {
                (Some(m), Some(v)) => {
                    let _ = write!(s, "{} ({v})", m.name());
                }
                (Some(m), None) => s.push_str(m.name()),
                (None, _) => s.push_str("node_modules with no marker"),
            }
            match &t.store {
                Some(store) => {
                    let state = if t.store_is_here() {
                        "trusted"
                    } else {
                        "store not here: pnpm would reinstall"
                    };
                    let _ = write!(s, ", store {} ({state})", store.display());
                    if store.starts_with(top) {
                        s.push_str(", inside the tree: add it to .gitignore");
                    }
                }
                None if t.manager == Some(Manager::Pnpm) => {
                    s.push_str(", store not recorded: pnpm would reinstall");
                }
                None => {}
            }
            s
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// `describe`'s trees as doctor's JSON, one object each.
pub(crate) fn json(trees: &[Tree]) -> serde_json::Value {
    trees
        .iter()
        .map(|t| {
            serde_json::json!({
                "path": t.path,
                "manager": t.manager.map(Manager::name),
                "version": t.version,
                "store": t.store,
                "trusted": t.store_is_here(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(dir: &Path, rel: &str, text: &str) {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    #[test]
    fn reads_pnpm_marker_written_by_yaml_and_json_versions() {
        let yaml = "layoutVersion: 5\npackageManager: pnpm@10.18.3\nstoreDir: /home/u/.local/share/pnpm/store/v10\nvirtualStoreDir: .pnpm\n";
        assert_eq!(
            pnpm_marker(yaml),
            (
                Some(PathBuf::from("/home/u/.local/share/pnpm/store/v10")),
                Some("pnpm@10.18.3".to_owned())
            )
        );
        let json = "{\n  \"layoutVersion\": 5,\n  \"packageManager\": \"pnpm@12.11.2\",\n  \"storeDir\": \"/Users/u/Library/pnpm/store/v11\",\n  \"virtualStoreDir\": \".pnpm\"\n}";
        assert_eq!(
            pnpm_marker(json),
            (
                Some(PathBuf::from("/Users/u/Library/pnpm/store/v11")),
                Some("pnpm@12.11.2".to_owned())
            )
        );
    }

    #[test]
    fn a_marker_without_a_store_names_no_store() {
        let text = "layoutVersion: 5\nnodeLinker: hoisted\n";
        assert_eq!(pnpm_marker(text), (None, None));
    }

    #[test]
    fn finds_trees_below_the_root_and_records_their_manager() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "web/node_modules/.modules.yaml",
            "storeDir: /s\n",
        );
        write(dir.path(), "api/node_modules/.package-lock.json", "{}");
        write(dir.path(), "docs/node_modules/.yarn-integrity", "{}");
        let mut found = scan(dir.path());
        found.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            found,
            vec![
                Tree {
                    path: PathBuf::from("api/node_modules"),
                    manager: Some(Manager::Npm),
                    version: None,
                    store: None
                },
                Tree {
                    path: PathBuf::from("docs/node_modules"),
                    manager: Some(Manager::Yarn),
                    version: None,
                    store: None
                },
                Tree {
                    path: PathBuf::from("web/node_modules"),
                    manager: Some(Manager::Pnpm),
                    version: None,
                    store: Some(PathBuf::from("/s"))
                },
            ]
        );
    }

    #[test]
    fn a_tree_deeper_than_the_bound_is_not_found() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "a/b/c/d/node_modules/.modules.yaml",
            "storeDir: /s\n",
        );
        assert_eq!(scan(dir.path()), Vec::new());
    }

    #[test]
    fn a_run_pins_the_store_every_marker_names() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("store");
        std::fs::create_dir(&store).unwrap();
        write(
            dir.path(),
            "web/node_modules/.modules.yaml",
            &format!("storeDir: {}\n", store.display()),
        );
        let env = env_for(&scan(dir.path()), false, false, false);
        assert_eq!(
            env.vars,
            vec![
                ("npm_config_store_dir".into(), OsString::from(&store)),
                ("pnpm_config_store_dir".into(), OsString::from(&store)),
            ]
        );
        assert!(env.note.is_none());
        // A store the operator named wins over the marker's.
        assert_eq!(
            env_for(&scan(dir.path()), false, false, true),
            RunEnv::default()
        );
    }

    #[test]
    fn a_run_whose_store_is_missing_lets_pnpm_reinstall_when_no_one_can_ask() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "web/node_modules/.modules.yaml",
            "storeDir: /gone\n",
        );
        let env = env_for(&scan(dir.path()), false, false, false);
        assert_eq!(env.vars, vec![("CI".into(), OsString::from("1"))]);
        assert!(env.note.unwrap().contains("web/node_modules"));

        // With a terminal, pnpm's own prompt is the better answer, and an
        // operator who already set `CI` does not get a second one.
        assert_eq!(
            env_for(&scan(dir.path()), true, false, false).vars,
            Vec::new()
        );
        assert_eq!(
            env_for(&scan(dir.path()), false, true, false).vars,
            Vec::new()
        );
    }

    #[test]
    fn markers_that_disagree_pin_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a-store");
        let b = dir.path().join("b-store");
        std::fs::create_dir(&a).unwrap();
        std::fs::create_dir(&b).unwrap();
        write(
            dir.path(),
            "web/node_modules/.modules.yaml",
            &format!("storeDir: {}\n", a.display()),
        );
        write(
            dir.path(),
            "api/node_modules/.modules.yaml",
            &format!("storeDir: {}\n", b.display()),
        );
        assert!(shared_store(&scan(dir.path()).iter().collect::<Vec<_>>()).is_none());
    }

    #[test]
    fn npm_and_yarn_trees_need_nothing_in_the_environment() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "web/node_modules/.package-lock.json", "{}");
        assert_eq!(
            env_for(&scan(dir.path()), false, false, false).vars,
            Vec::new()
        );
    }

    #[test]
    fn doctor_names_the_manager_the_version_and_the_store() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join("store");
        std::fs::create_dir(&store).unwrap();
        write(
            dir.path(),
            "web/node_modules/.modules.yaml",
            &format!(
                "packageManager: pnpm@10.18.3\nstoreDir: {}\n",
                store.display()
            ),
        );
        let text = describe(&scan(dir.path()), dir.path());
        assert!(
            text.starts_with("web/node_modules: pnpm (pnpm@10.18.3)"),
            "{text}"
        );
        assert!(text.contains("(trusted)"), "{text}");

        write(
            dir.path(),
            "web/node_modules/.modules.yaml",
            "storeDir: /gone\n",
        );
        let text = describe(&scan(dir.path()), dir.path());
        assert!(text.contains("store not here"), "{text}");
    }
}
