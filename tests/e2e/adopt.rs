//! `graft adopt`: registering a directory that already exists (ADR 0051),
//! and what prune does with it.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::{git, git_repo, graft};

/// A Root with one commit and a `land` branch, registered, plus a scratch
/// directory for adopted workspaces.
struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
    scratch: tempfile::TempDir,
}

impl Fixture {
    fn new(files: &[(&str, &str)]) -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        let scratch = tempfile::tempdir().unwrap();
        git(repo.path(), &["config", "user.name", "Graft Test"]);
        git(repo.path(), &["config", "user.email", "test@graft.invalid"]);
        for (path, contents) in files {
            let path = repo.path().join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-qm", "fixture"]);
        git(repo.path(), &["branch", "land"]);
        let f = Self {
            home,
            repo,
            scratch,
        };
        f.ok(&["init"]);
        f
    }

    fn cmd(&self) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        c.current_dir(self.repo.path())
            .env_remove("GRAFT_FS")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        c
    }

    fn ok(&self, args: &[&str]) -> String {
        let o = self.cmd().args(args).output().unwrap();
        assert!(
            o.status.success(),
            "graft {args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        String::from_utf8(o.stdout).unwrap()
    }

    fn fails(&self, args: &[&str]) -> String {
        let o = self.cmd().args(args).output().unwrap();
        assert!(
            !o.status.success(),
            "graft {args:?} succeeded: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        String::from_utf8(o.stderr).unwrap()
    }

    fn rev(&self, reference: &str) -> String {
        out(self.repo.path(), &["rev-parse", reference])
            .trim()
            .to_owned()
    }

    /// A checkout of `land` made with git, outside Root.
    fn worktree(&self, name: &str) -> PathBuf {
        let path = self.scratch.path().join(name);
        out(
            self.repo.path(),
            &[
                "worktree",
                "add",
                "-q",
                "--detach",
                path.to_str().unwrap(),
                "land",
            ],
        );
        path
    }

    /// A plain copy of Root's files, with no repository of its own.
    fn copy(&self, name: &str) -> PathBuf {
        let path = self.scratch.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        copy_dir(self.repo.path(), &path);
        std::fs::remove_dir_all(path.join(".git")).unwrap();
        path
    }
}

/// Copies `from` into `to`, skipping nothing.
fn copy_dir(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            std::fs::create_dir_all(&target).unwrap();
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), &target).unwrap();
        }
    }
}

fn out(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&o.stderr)
    );
    String::from_utf8(o.stdout).unwrap()
}

#[test]
fn adopt_a_worktree_and_land_its_changes() {
    let f = Fixture::new(&[("src/a.txt", "a\n"), ("src/b.txt", "b\n")]);
    let wt = f.worktree("api");
    std::fs::write(wt.join("src/a.txt"), "a\nfrom the worktree\n").unwrap();

    let report = f.ok(&["adopt", wt.to_str().unwrap()]);
    assert!(report.contains("1 file differs from the base"), "{report}");
    assert!(
        report.contains("src/a.txt"),
        "the report names the change: {report}"
    );
    let status = f.ok(&["status", "api"]);
    assert!(status.contains("M src/a.txt"), "{status}");
    assert!(status.contains(wt.to_str().unwrap()), "{status}");

    f.ok(&["integrate", "api", "--onto", "land"]);
    assert_eq!(
        out(f.repo.path(), &["show", "land:src/a.txt"]),
        "a\nfrom the worktree\n"
    );
    assert_eq!(
        std::fs::read_to_string(wt.join("src/a.txt")).unwrap(),
        "a\nfrom the worktree\n",
        "adopt rewrote the adopted file"
    );
}

#[test]
fn adopt_measures_from_the_ref_the_worktree_forked_from() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    // Land something first, so Root's HEAD is not the fork point.
    let first = f.worktree("first");
    std::fs::write(first.join("src/a.txt"), "a\nlanded\n").unwrap();
    f.ok(&["adopt", first.to_str().unwrap(), "--name", "first"]);
    f.ok(&["integrate", "first", "--onto", "land"]);
    let landed = f.rev("land");

    let second = f.worktree("second");
    std::fs::write(second.join("src/b.txt"), "new\n").unwrap();
    f.ok(&["adopt", second.to_str().unwrap(), "--name", "second"]);
    let listed = f.ok(&["ls", "--json", "--no-disk"]);
    let json: serde_json::Value = serde_json::from_str(&listed).unwrap();
    let second_row = json["grafts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["name"] == "second")
        .unwrap();
    assert_eq!(
        second_row["recorded_base"].as_str().unwrap(),
        landed,
        "base is the commit the worktree forked from, not Root's HEAD"
    );
    let diff = f.ok(&["diff", "second", "--stat"]);
    assert!(diff.contains("src/b.txt"), "{diff}");
    assert!(
        !diff.contains("src/a.txt"),
        "the fork point's own changes are not its delta: {diff}"
    );
}

#[test]
fn adopt_a_copy_writes_a_repository_and_keeps_its_files() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let copy = f.copy("scratch");
    std::fs::write(copy.join("src/a.txt"), "a\ncopy change\n").unwrap();
    assert!(!copy.join(".git").exists());

    let report = f.ok(&["adopt", copy.to_str().unwrap(), "--from", "land"]);
    assert!(report.contains("wrote"), "{report}");
    assert!(copy.join(".git").is_dir(), "adopt wrote a repository");
    assert_eq!(
        std::fs::read_to_string(copy.join("src/a.txt")).unwrap(),
        "a\ncopy change\n"
    );

    // Running graft inside the adopted directory acts on its graft.
    let mut inside = graft(f.home.path());
    let inside = inside
        .current_dir(&copy)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["status"])
        .output()
        .unwrap();
    assert!(
        inside.status.success(),
        "{}",
        String::from_utf8_lossy(&inside.stderr)
    );
    let status = String::from_utf8(inside.stdout).unwrap();
    assert!(status.contains("graft scratch (live)"), "{status}");
    assert!(status.contains("M src/a.txt"), "{status}");

    f.ok(&["integrate", "scratch", "--onto", "land"]);
    assert_eq!(
        out(f.repo.path(), &["show", "land:src/a.txt"]),
        "a\ncopy change\n"
    );
}

#[test]
fn adopt_refuses_what_it_cannot_register() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let root = f.repo.path().to_str().unwrap().to_owned();
    let err = f.fails(&["adopt", &root]);
    assert!(err.contains("is Root itself"), "{err}");

    let inside = f.repo.path().join("src");
    let err = f.fails(&["adopt", inside.to_str().unwrap()]);
    assert!(err.contains("inside Root's working tree"), "{err}");

    // A repository that has nothing to do with Root.
    let other = tempfile::tempdir().unwrap();
    git(other.path(), &["init", "-q", "-b", "main"]);
    git(other.path(), &["config", "user.name", "T"]);
    git(other.path(), &["config", "user.email", "t@t.invalid"]);
    std::fs::write(other.path().join("x"), "x\n").unwrap();
    git(other.path(), &["add", "-A"]);
    git(other.path(), &["commit", "-qm", "x"]);
    let err = f.fails(&["adopt", other.path().to_str().unwrap(), "--name", "other"]);
    assert!(err.contains("different repository"), "{err}");

    // A directory nested in a graft that is already adopted.
    let wt = f.worktree("api");
    f.ok(&["adopt", wt.to_str().unwrap()]);
    std::fs::create_dir_all(wt.join("nested")).unwrap();
    let err = f.fails(&["adopt", wt.join("nested").to_str().unwrap()]);
    assert!(err.contains("overlaps graft api"), "{err}");

    // A name that another graft has.
    let second = f.worktree("second");
    let err = f.fails(&["adopt", second.to_str().unwrap(), "--name", "api"]);
    assert!(
        err.contains("api") && err.to_lowercase().contains("name"),
        "{err}"
    );
}

#[test]
fn prune_leaves_an_adopted_directory_alone() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let wt = f.worktree("api");
    std::fs::write(wt.join("src/a.txt"), "a\nwork\n").unwrap();
    f.ok(&["adopt", wt.to_str().unwrap()]);
    let report = f.ok(&["prune", "api", "--force"]);
    assert!(report.contains("left"), "{report}");
    assert!(report.contains(wt.to_str().unwrap()), "{report}");
    assert_eq!(
        std::fs::read_to_string(wt.join("src/a.txt")).unwrap(),
        "a\nwork\n"
    );
    assert!(wt.join(".git").exists(), "its git checkout was removed");
    assert!(f.ok(&["ls"]).contains("No grafts"), "the record stayed");
}

/// A dry run of an adopted graft says its files stay where the agent put
/// them, and forgets nothing.
#[test]
fn prune_dry_run_of_an_adopted_graft_says_its_files_stay() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let wt = f.worktree("api");
    f.ok(&["adopt", wt.to_str().unwrap()]);

    let report = f.ok(&["prune", "api", "--dry-run"]);
    assert!(report.contains("would prune"), "{report}");
    assert!(
        report.contains("it would be forgotten, not deleted"),
        "{report}"
    );
    assert!(report.contains(wt.to_str().unwrap()), "{report}");
    assert!(
        f.ok(&["ls"]).contains("api"),
        "a dry run dropped the record"
    );

    let json: serde_json::Value =
        serde_json::from_str(&f.ok(&["prune", "api", "--dry-run", "--json"])).unwrap();
    assert_eq!(json["grafts"][0]["decision"], "prune");
    assert_eq!(
        json["grafts"][0]["left_in_place"].as_str().unwrap(),
        wt.canonicalize().unwrap().to_str().unwrap()
    );
}

#[test]
fn adopt_dry_run_writes_nothing() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let copy = f.copy("scratch");
    let report = f.ok(&["adopt", copy.to_str().unwrap(), "--dry-run"]);
    assert!(report.starts_with("Would adopt"), "{report}");
    assert!(!copy.join(".git").exists(), "a dry run wrote a repository");
    assert!(
        f.ok(&["ls"]).contains("No grafts"),
        "a dry run recorded one"
    );
}

/// Prune forgets an adopted graft but never removes its directory, so its
/// unlanded work stays; the record is what would go, and that is named
/// before it happens (GRAF-29, ADR 0060).
#[test]
fn prune_refuses_to_forget_an_adopted_tree_with_unlanded_work() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let wt = f.worktree("api");
    std::fs::write(wt.join("src/a.txt"), "a\nwork\n").unwrap();
    f.ok(&["adopt", wt.to_str().unwrap()]);

    // The message names the directory as graft canonicalised it (macOS
    // temp dirs live under /private).
    let shown = wt.canonicalize().unwrap();
    let err = f.fails(&["prune", "api"]);
    assert!(
        err.contains(&format!("was adopted at {}", shown.display())),
        "{err}"
    );
    assert!(err.contains("src/a.txt"), "{err}");
    assert!(err.contains("--discard"), "{err}");
    assert!(f.ok(&["ls"]).contains("api"), "the record was dropped");

    // --discard forgets the graft and leaves every file alone.
    let report = f.ok(&["prune", "api", "--discard"]);
    assert!(report.contains("left"), "{report}");
    assert_eq!(
        std::fs::read_to_string(wt.join("src/a.txt")).unwrap(),
        "a\nwork\n"
    );
    assert!(f.ok(&["ls"]).contains("No grafts"));
}

/// The same rule for an adopted graft that has landed: what it holds beyond
/// the landed commit is not lost from disk, but pruning drops it from the
/// graft, so it is named first.
#[test]
fn prune_refuses_to_forget_a_landed_adopted_tree_with_later_work() {
    let f = Fixture::new(&[("src/a.txt", "a\n")]);
    let wt = f.worktree("api");
    std::fs::write(wt.join("src/a.txt"), "a\nwork\n").unwrap();
    git(&wt, &["commit", "-qam", "work"]);
    f.ok(&["adopt", wt.to_str().unwrap()]);
    f.ok(&["integrate", "api", "--onto", "land"]);

    std::fs::write(wt.join("src/a.txt"), "a\nwork\nreview\n").unwrap();
    let shown = wt.canonicalize().unwrap();
    let err = f.fails(&["prune", "api"]);
    assert!(err.contains("has landed"), "{err}");
    assert!(err.contains(&shown.display().to_string()), "{err}");
    assert!(err.contains("--discard"), "{err}");

    let report = f.ok(&["prune", "api", "--discard"]);
    assert!(report.contains("left"), "{report}");
    assert_eq!(
        std::fs::read_to_string(wt.join("src/a.txt")).unwrap(),
        "a\nwork\nreview\n"
    );
}
