//! Refusals name what is actually wrong (GRAF-54).
//!
//! Five directory states used to share one sentence — "run `graft init`
//! first" — that was wrong for four of them: outside a repository, the
//! answer is about the directory; inside a Root, an unknown name is about
//! the name; and a checkout that reads a Root's objects is adopted where it
//! is rather than made a Root of its own.

use std::path::Path;

use predicates::prelude::*;

use crate::{git, git_repo, graft};

// A registered Root, and the home that records it.
fn registered() -> (tempfile::TempDir, tempfile::TempDir) {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    (home, repo)
}

// `graft new` from `dir`, which is what a first command usually is.
fn new_from(home: &Path, dir: &Path) -> assert_cmd::assert::Assert {
    graft(home).args(["new", "w"]).current_dir(dir).assert()
}

// 1. No repository and no Root: the answer is the directory, and `init`
// is only the step after `git init`.
#[test]
fn a_directory_in_no_repository_names_the_directory() {
    let home = tempfile::tempdir().unwrap();
    let stray = tempfile::tempdir().unwrap();
    new_from(home.path(), stray.path())
        .failure()
        .stderr(predicate::str::contains(format!(
            "not a git repository: {}",
            stray.path().canonicalize().unwrap().display()
        )))
        .stderr(predicate::str::contains("`cd` into your project"))
        .stderr(predicate::str::contains(
            "`git init` here and then `graft init`",
        ))
        .stderr(predicate::str::contains("not a Root").not());
}

// 4b. No repository, but Roots are registered elsewhere: name them, so the
// next step is a directory a reader already has.
#[test]
fn a_directory_in_no_repository_names_the_registered_roots() {
    let (home, repo) = registered();
    let stray = tempfile::tempdir().unwrap();
    new_from(home.path(), stray.path())
        .failure()
        .stderr(predicate::str::contains("not a git repository"))
        .stderr(predicate::str::contains(format!(
            "registered Roots are elsewhere: {}",
            repo.path().canonicalize().unwrap().display()
        )))
        .stderr(predicate::str::contains("`cd` into"))
        .stderr(predicate::str::contains("`--root"));
}

// 2. A repository that is not a Root yet: `graft init` is the fix.
#[test]
fn a_repository_that_is_not_a_root_names_init() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    new_from(home.path(), repo.path())
        .failure()
        .stderr(predicate::str::contains(format!(
            "{} is a git repository but not a Root",
            repo.path().canonicalize().unwrap().display()
        )))
        .stderr(predicate::str::contains(
            "run `graft init` to register it as a Root; its files stay where they are",
        ));
    // The step it names is the one that works.
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    new_from(home.path(), repo.path()).success();
}

// 5a. An independent copy of a project that is already a Root: `graft
// init` works, and the refusal says what that means for landing work.
#[test]
fn a_copy_of_a_root_is_named_as_a_second_root() {
    let (home, repo) = registered();
    let elsewhere = tempfile::tempdir().unwrap();
    let copy = elsewhere.path().join("copy");
    git(
        elsewhere.path(),
        &["clone", "-q", repo.path().to_str().unwrap(), "copy"],
    );
    new_from(home.path(), &copy)
        .failure()
        .stderr(predicate::str::contains("but not a Root"))
        .stderr(predicate::str::contains(
            "run `graft init` to register it as its own Root",
        ))
        .stderr(predicate::str::contains(format!(
            "shares history with the Root at {}",
            repo.path().canonicalize().unwrap().display()
        )));
}

// 5b. A checkout that reads a Root's object store is adoptable where it
// is, so the refusal names `graft adopt` with the directory, and adopting
// it then succeeds.
#[test]
fn a_checkout_reading_a_roots_objects_is_offered_adopt() {
    let (home, repo) = registered();
    let elsewhere = tempfile::tempdir().unwrap();
    let checkout = elsewhere.path().join("checkout");
    git(
        elsewhere.path(),
        &[
            "clone",
            "-q",
            "--no-hardlinks",
            repo.path().to_str().unwrap(),
            "checkout",
        ],
    );
    let alternates = checkout.join(".git/objects/info/alternates");
    std::fs::write(
        &alternates,
        format!(
            "{}\n",
            repo.path()
                .canonicalize()
                .unwrap()
                .join(".git/objects")
                .display()
        ),
    )
    .unwrap();
    new_from(home.path(), &checkout)
        .failure()
        .stderr(predicate::str::contains(format!(
            "this checkout reads the Root at {}",
            repo.path().canonicalize().unwrap().display()
        )))
        .stderr(predicate::str::contains("`graft adopt "))
        .stderr(predicate::str::contains(
            checkout.canonicalize().unwrap().display().to_string(),
        ));
    graft(home.path())
        .args(["adopt", checkout.to_str().unwrap(), "--dry-run"])
        .current_dir(repo.path())
        .assert()
        .success();
}

// 3. Inside a Root that holds no grafts, an unknown name is a workspace
// that was never created: name creation, not `init` and not the list.
#[test]
fn an_unknown_name_in_an_empty_root_names_graft_new() {
    let (home, repo) = registered();
    graft(home.path())
        .args(["path", "auth"])
        .current_dir(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("no graft named auth"))
        .stderr(predicate::str::contains("`graft new auth` creates one"))
        .stderr(predicate::str::contains("graft init").not());
}

// 3b. Beside other grafts, an unknown name is a name problem: the list is
// where the right one shows.
#[test]
fn an_unknown_name_beside_other_grafts_points_at_the_list() {
    let (home, repo) = registered();
    graft(home.path())
        .args(["new", "real"])
        .current_dir(repo.path())
        .assert()
        .success();
    graft(home.path())
        .args(["status", "nope"])
        .current_dir(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("no graft named nope"))
        .stderr(predicate::str::contains("`graft ls`"))
        .stderr(predicate::str::contains("graft init").not());
}
