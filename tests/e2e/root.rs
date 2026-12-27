//! `graft init` and `graft root`.

use std::path::Path;
use std::process::{Command, Stdio};

use graft_core::GraftHome;
use predicates::prelude::*;

use crate::{git, git_repo, graft};

fn stdout_of(cmd: &mut assert_cmd::Command) -> String {
    String::from_utf8(cmd.assert().success().get_output().stdout.clone()).unwrap()
}

fn root_id(stdout: &str) -> String {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix("root"))
        .map_or_else(
            || panic!("no root line in:\n{stdout}"),
            |v| v.trim().to_owned(),
        )
}

#[test]
fn init_registers_then_is_idempotent() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let top = repo.path().canonicalize().unwrap();

    let first = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(first.starts_with("Registered Root "), "{first}");
    assert!(first.contains(&top.display().to_string()), "{first}");

    let second = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(second.contains("is already registered as Root"), "{second}");

    let roots: Vec<_> = std::fs::read_dir(home.path().join("roots"))
        .unwrap()
        .collect();
    assert_eq!(roots.len(), 1, "init twice must leave one Root");
}

#[test]
fn init_refuses_a_directory_that_is_not_a_repository() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    graft(home.path())
        .arg("init")
        .current_dir(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::starts_with("graft: not a git repository: "));
    assert!(
        !home.path().join("roots").exists(),
        "nothing written on refusal"
    );
}

#[test]
fn init_refuses_an_empty_repository() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    git(dir.path(), &["init", "-q"]);
    graft(home.path())
        .arg("init")
        .arg(dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("has no commits yet"));
}

#[test]
fn init_refuses_an_invalid_config() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "bogus = 1\n").unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("init")
        .arg(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid config file"));
}

#[test]
fn root_shows_the_registered_root_from_anywhere_in_the_repo() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let sub = repo.path().join("deep/dir");
    std::fs::create_dir_all(&sub).unwrap();
    graft(home.path())
        .arg("init")
        .arg(repo.path())
        .assert()
        .success();

    let out = stdout_of(graft(home.path()).arg("root").current_dir(&sub));
    for label in [
        "root",
        "path",
        "first commit",
        "head",
        "registered",
        "grafts",
        "schema",
        "database",
    ] {
        assert!(
            out.lines().any(|l| l.starts_with(label)),
            "no {label} in:\n{out}"
        );
    }
    assert!(out.contains("(main)"), "{out}");
    let schema = format!("schema        v{}", graft_store::SCHEMA_VERSION);
    assert!(out.contains(&schema), "{out}");
    assert!(out.contains("grafts        0"), "{out}");
    let id = root_id(&out);
    assert!(
        home.path()
            .join("roots")
            .join(&id)
            .join("graft.db")
            .is_file()
    );
}

#[test]
fn root_reports_an_unregistered_repository() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("root")
        .arg(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "is a git repository but not a Root; run `graft init` to register it as a Root",
        ));
}

fn spawn(home: &Path, args: &[&str], dir: &Path) -> std::process::Child {
    Command::new(env!("CARGO_BIN_EXE_graft"))
        .args(args)
        .current_dir(dir)
        .env("GRAFT_HOME", home)
        .env_remove("GRAFT_LOG")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

/// AGENTS.md Phase 1: concurrent CLI invocations do not corrupt the DB.
#[test]
fn parallel_inits_register_each_root_once_without_corruption() {
    const PER_REPO: usize = 12;
    let home = tempfile::tempdir().unwrap();
    let repos = [git_repo(), git_repo()];

    let children: Vec<_> = (0..PER_REPO)
        .flat_map(|_| {
            repos
                .iter()
                .map(|r| spawn(home.path(), &["init"], r.path()))
        })
        .collect();
    let outputs: Vec<String> = children
        .into_iter()
        .map(|c| {
            let out = c.wait_with_output().unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8(out.stdout).unwrap()
        })
        .collect();
    let created = outputs
        .iter()
        .filter(|o| o.starts_with("Registered Root"))
        .count();
    assert_eq!(
        created,
        repos.len(),
        "each Root registered exactly once:\n{outputs:#?}"
    );

    let home = GraftHome::from_path(home.path()).unwrap();
    let roots = graft_store::registry::list_roots(&home).unwrap();
    assert_eq!(roots.len(), repos.len());
    for (record, store) in &roots {
        assert_eq!(
            store.integrity_check().unwrap(),
            Vec::<String>::new(),
            "{}",
            record.id
        );
        assert_eq!(store.schema_version().unwrap(), graft_store::SCHEMA_VERSION);
    }

    // Readers and writers together, after registration.
    let mixed: Vec<_> = (0..PER_REPO)
        .flat_map(|i| {
            let args: &[&str] = if i % 2 == 0 { &["root"] } else { &["init"] };
            repos.iter().map(move |r| (args, r))
        })
        .map(|(args, r)| spawn(home.path(), args, r.path()))
        .collect();
    for c in mixed {
        let out = c.wait_with_output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn init_excludes_its_graft_toml_from_git_status() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(repo.path().join("graft.toml").is_file());
    let status = std::process::Command::new("git")
        .args(["status", "--porcelain"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(status.status.success());
    assert_eq!(String::from_utf8_lossy(&status.stdout), "");
    // A second init does not add the line again.
    stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    let exclude =
        std::fs::read_to_string(repo.path().join(".git/info/exclude")).unwrap_or_default();
    assert_eq!(exclude.matches("/graft.toml\n").count(), 1, "{exclude}");
}

#[test]
fn init_suggests_a_radar_test_and_writes_it_only_with_radar() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    std::fs::write(repo.path().join("go.mod"), "module example.com/x\n").unwrap();
    let toml = repo.path().join("graft.toml");

    let out = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(
        out.contains(
            "uncomment the [radar] table in graft.toml, with `test = \"go test ./...\"` detected for this Go project"
        ) || out.contains(
            "graft.toml has the [radar] table commented out, with `test = \"go test ./...\"` detected for this Go project"
        ),
        "{out}"
    );
    let template = std::fs::read_to_string(&toml).unwrap();
    assert!(
        template.contains("# test = \"go test ./...\""),
        "the detected command is in the template, commented: {template}"
    );
    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["init", "--json"])
            .current_dir(repo.path()),
    ))
    .unwrap();
    assert_eq!(
        json["radar"],
        serde_json::json!({"test": null, "suggested": "go test ./...", "project": "Go", "written": false})
    );

    let out = stdout_of(
        graft(home.path())
            .args(["init", "--radar"])
            .current_dir(repo.path()),
    );
    assert!(out.contains("Added to graft.toml:"), "{out}");
    assert!(out.contains("`graft trust`"), "{out}");
    let with_radar = std::fs::read_to_string(&toml).unwrap();
    assert!(
        with_radar.contains("\n[radar]\ntest = \"go test ./...\"\n"),
        "the live table is appended: {with_radar}"
    );
    assert!(
        with_radar.starts_with("# graft.toml"),
        "the template stays: {with_radar}"
    );

    let out = stdout_of(
        graft(home.path())
            .args(["init", "--radar=make test"])
            .current_dir(repo.path()),
    );
    assert!(
        out.contains("already has a [radar] test (`go test ./...`); left unchanged"),
        "{out}"
    );
    assert_eq!(std::fs::read_to_string(&toml).unwrap(), with_radar);
    let out = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(!out.contains("Radar"), "{out}");
}

#[test]
fn init_radar_appends_to_graft_toml_and_needs_a_command_when_nothing_is_detected() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let toml = repo.path().join("graft.toml");

    let out = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(
        out.contains("uncomment the [radar] table in graft.toml with a fast test command"),
        "{out}"
    );
    graft(home.path())
        .args(["init", "--radar"])
        .current_dir(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("no project type detected"));
    let template = std::fs::read_to_string(&toml).unwrap();
    assert!(
        !template.lines().any(|l| l.trim() == "[radar]"),
        "--radar with no command left no live table: {template}"
    );

    std::fs::write(&toml, "[sandbox]\nwrite = [\"~/.cache\"]\n").unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["init", "--json", "--radar=make test"])
            .current_dir(repo.path()),
    ))
    .unwrap();
    assert_eq!(
        json["radar"],
        serde_json::json!({"test": "make test", "project": null, "written": true})
    );
    assert_eq!(
        std::fs::read_to_string(&toml).unwrap(),
        "[sandbox]\nwrite = [\"~/.cache\"]\n\n[radar]\ntest = \"make test\"\n"
    );

    std::fs::write(&toml, "[radar]\ntimeout_secs = 30\n").unwrap();
    graft(home.path())
        .args(["init", "--radar=make test"])
        .current_dir(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "graft.toml already has a [radar] table; add `test = \"make test\"` to it",
        ));
}

fn registered_repo(home: &Path, dir: &Path) {
    std::fs::create_dir(dir).unwrap();
    git(dir, &["init", "-q", "-b", "main"]);
    std::fs::write(dir.join("README.md"), "hello\n").unwrap();
    git(dir, &["add", "README.md"]);
    git(dir, &["commit", "-q", "-m", "first"]);
    graft(home).arg("init").current_dir(dir).assert().success();
}

#[test]
fn a_parent_directory_finds_the_one_root_below_it() {
    let home = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let repo = workspace.path().join("repo");
    registered_repo(home.path(), &repo);
    graft(home.path())
        .args(["new", "a"])
        .current_dir(&repo)
        .assert()
        .success();

    let shown = stdout_of(graft(home.path()).arg("root").current_dir(workspace.path()));
    assert!(
        shown.contains(&repo.canonicalize().unwrap().display().to_string()),
        "{shown}"
    );
    let ls = stdout_of(graft(home.path()).arg("ls").current_dir(workspace.path()));
    assert!(ls.lines().nth(1).unwrap().starts_with("a "), "{ls}");
    graft(home.path())
        .args(["diff", "a", "--stat"])
        .current_dir(workspace.path())
        .assert()
        .success();
}

#[test]
fn a_parent_directory_with_several_roots_lists_them() {
    let home = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let (one, two) = (workspace.path().join("one"), workspace.path().join("two"));
    registered_repo(home.path(), &one);
    registered_repo(home.path(), &two);

    // Outside every Root `graft ls` answers with the Roots it can see, and
    // succeeds: a script asking what is here is not met with a failure.
    let listed = graft(home.path())
        .arg("ls")
        .current_dir(workspace.path())
        .assert()
        .success()
        .stderr(predicate::str::contains(
            "not inside a Root; listing the 2 Roots registered on this machine",
        ))
        .stderr(predicate::str::contains("graft ls --root <path>"))
        .get_output()
        .stdout
        .clone();
    let listed = String::from_utf8(listed).unwrap();
    assert!(listed.starts_with("ROOT "), "{listed}");
    for root in [&one, &two] {
        assert!(
            listed.contains(&root.canonicalize().unwrap().display().to_string()),
            "{listed}"
        );
    }

    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["ls", "--json"])
            .current_dir(workspace.path()),
    ))
    .unwrap();
    assert!(json.get("grafts").is_none(), "{json}");
    let paths: Vec<&str> = json["roots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|root| root["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            one.canonicalize().unwrap().display().to_string(),
            two.canonicalize().unwrap().display().to_string()
        ]
    );
    assert_eq!(json["roots"][0]["standing"], "current", "{json}");

    // --root picks one, before or after the subcommand.
    for args in [&["--root", "two", "root"][..], &["root", "--root", "two"]] {
        let shown = stdout_of(graft(home.path()).args(args).current_dir(workspace.path()));
        assert!(
            shown.contains(&two.canonicalize().unwrap().display().to_string()),
            "{shown}"
        );
    }
}

#[test]
fn a_directory_with_no_root_below_it_lists_the_roots_elsewhere() {
    let home = tempfile::tempdir().unwrap();
    let workspace = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let repo = elsewhere.path().join("repo");
    registered_repo(home.path(), &repo);

    // The answer is the Root that exists, on stdout, and the exit code says
    // the question was answered. Where the command ran, and what would make
    // it a Root, goes to stderr.
    let repo = repo.canonicalize().unwrap().display().to_string();
    let text = stdout_of(graft(home.path()).arg("ls").current_dir(workspace.path()));
    assert!(text.contains(&repo), "{text}");
    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["ls", "--json"])
            .current_dir(workspace.path()),
    ))
    .unwrap();
    assert_eq!(json["roots"][0]["path"], repo.as_str(), "{json}");
    assert_eq!(json["version"], env!("CARGO_PKG_VERSION"), "{json}");

    // Several other commands still refuse here: only the listing changed.
    graft(home.path())
        .args(["new", "w"])
        .current_dir(workspace.path())
        .assert()
        .failure()
        .stderr(predicate::str::starts_with("graft: not a git repository: "));
}

#[test]
fn ls_with_no_roots_registered_succeeds_and_lists_none() {
    let home = tempfile::tempdir().unwrap();
    let stray = tempfile::tempdir().unwrap();
    graft(home.path())
        .arg("ls")
        .current_dir(stray.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("No Roots"))
        .stderr(predicate::str::contains(
            "not inside a Root; no Root is registered on this machine yet",
        ));
    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["ls", "--json"])
            .current_dir(stray.path()),
    ))
    .unwrap();
    assert_eq!(json["roots"], serde_json::json!([]), "{json}");
}

#[test]
fn ls_in_a_clone_of_a_root_lists_the_roots_it_came_from() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let top = repo.path().canonicalize().unwrap();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let elsewhere = tempfile::tempdir().unwrap();
    let clone = elsewhere.path().join("clone");
    git(
        elsewhere.path(),
        &["clone", "-q", repo.path().to_str().unwrap(), "clone"],
    );

    // No Root here, so the listing is the Roots; stderr says which step
    // makes this checkout one, and what its grafts could then land in.
    graft(home.path())
        .arg("ls")
        .current_dir(&clone)
        .assert()
        .success()
        .stdout(predicate::str::contains(top.display().to_string()))
        .stderr(predicate::str::contains(
            "not inside a Root; listing the 1 Root",
        ))
        .stderr(predicate::str::contains(
            "run `graft init` to register it as its own Root, with its own grafts",
        ))
        .stderr(predicate::str::contains(format!(
            "shares history with the Root at {}",
            top.display()
        )))
        .stderr(predicate::str::contains("`graft adopt"));
}

/// The id `graft root --json` reports for `dir`.
fn root_of(home: &Path, dir: &Path) -> String {
    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home).args(["root", "--json"]).current_dir(dir),
    ))
    .unwrap();
    json["root"].as_str().unwrap().to_owned()
}

/// A Root registered from inside one of its own worktrees, whose checkout is
/// then removed: the second Root the next registration leaves behind
/// (ADR 0074). Returns the stale Root's id and the live one's.
fn root_left_behind(home: &Path, repo: &Path, worktree: &Path) -> (String, String) {
    git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            worktree.to_str().unwrap(),
            "-b",
            "feat",
        ],
    );
    graft(home)
        .arg("init")
        .current_dir(worktree)
        .assert()
        .success();
    let stale = root_of(home, worktree);
    git(
        repo,
        &["worktree", "remove", "--force", worktree.to_str().unwrap()],
    );
    graft(home).arg("init").current_dir(repo).assert().success();
    (stale, root_of(home, repo))
}

fn add_worktree(repo: &Path, worktree: &Path) {
    git(
        repo,
        &[
            "worktree",
            "add",
            "-q",
            worktree.to_str().unwrap(),
            "-b",
            "feat",
        ],
    );
}

#[test]
fn a_worktree_of_a_registered_repository_is_that_root() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let root = root_of(home.path(), repo.path());
    let worktree = tempfile::tempdir().unwrap();
    let worktree = worktree.path().join("wt");
    add_worktree(repo.path(), &worktree);

    let out = stdout_of(graft(home.path()).arg("init").current_dir(&worktree));
    assert!(out.contains("is part of Root"), "{out}");
    assert!(out.contains(&root), "{out}");
    let roots: Vec<_> = std::fs::read_dir(home.path().join("roots"))
        .unwrap()
        .collect();
    assert_eq!(roots.len(), 1, "a worktree must not become a second Root");
}

#[test]
fn a_clone_that_shares_objects_is_a_root_of_its_own() {
    // Legitimately a separate repository: it has its own branches and can
    // diverge, so graft must not fold it into the Root it was cloned from.
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let elsewhere = tempfile::tempdir().unwrap();
    let clone = elsewhere.path().join("clone");
    git(
        repo.path(),
        &["clone", "-q", "--shared", ".", clone.to_str().unwrap()],
    );

    let out = stdout_of(graft(home.path()).arg("init").current_dir(&clone));
    assert!(out.starts_with("Registered Root "), "{out}");
    let shown = stdout_of(graft(home.path()).arg("root").current_dir(&clone));
    assert!(
        shown.contains(&clone.canonicalize().unwrap().display().to_string()),
        "{shown}"
    );
    graft(home.path())
        .arg("root")
        .current_dir(&clone)
        .assert()
        .stderr(predicate::str::is_empty());
}

#[test]
fn an_adopted_worktree_is_a_graft_of_its_root() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let root = root_of(home.path(), repo.path());
    let elsewhere = tempfile::tempdir().unwrap();
    let worktree = elsewhere.path().join("wt");
    add_worktree(repo.path(), &worktree);

    graft(home.path())
        .args(["adopt", worktree.to_str().unwrap()])
        .current_dir(repo.path())
        .assert()
        .success();

    // Commands inside the adopted checkout act on its graft, not on a Root
    // of its own.
    std::fs::write(worktree.join("README.md"), "changed\n").unwrap();
    let status = stdout_of(
        graft(home.path())
            .args(["status", "wt"])
            .current_dir(repo.path()),
    );
    assert!(status.contains("README.md"), "{status}");
    // `graft root` names the Root the adopted checkout belongs to.
    let shown = stdout_of(graft(home.path()).arg("root").current_dir(&worktree));
    assert!(shown.contains(&root), "{shown}");
}

#[test]
fn a_root_left_behind_by_a_removed_checkout_is_named_and_warned_about() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let elsewhere = tempfile::tempdir().unwrap();
    let (stale, root) = root_left_behind(home.path(), repo.path(), &elsewhere.path().join("wt"));
    assert_ne!(stale, root);

    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["root", "--json"])
            .current_dir(repo.path()),
    ))
    .unwrap();
    assert_eq!(json["root"], root);
    assert_eq!(
        json["repository"].as_str().unwrap(),
        repo.path()
            .canonicalize()
            .unwrap()
            .join(".git")
            .to_str()
            .unwrap()
    );
    assert_eq!(json["second_roots"][0]["root"], stale);
    assert_eq!(json["second_roots"][0]["path_state"], "missing");
    assert_eq!(
        json["second_roots"][0]["why"],
        "the checkout it was registered from is gone"
    );

    graft(home.path())
        .arg("root")
        .current_dir(repo.path())
        .assert()
        .stderr(predicate::str::contains(
            "2 Roots are registered for this repository",
        ))
        .stderr(predicate::str::contains(format!(
            "`graft forget {stale}`, which touches no files"
        )));
    let ls: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path())
            .args(["ls", "--json"])
            .current_dir(repo.path()),
    ))
    .unwrap();
    assert_eq!(ls["root_id"], root);
    assert_eq!(ls["second_roots"][0]["root"], stale);
}

#[test]
fn forget_removes_an_empty_roots_records_and_leaves_every_file() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let elsewhere = tempfile::tempdir().unwrap();
    let (stale, root) = root_left_behind(home.path(), repo.path(), &elsewhere.path().join("wt"));
    let before = std::fs::read_to_string(repo.path().join("README.md")).unwrap();

    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home.path()).args(["forget", &stale, "--json"]),
    ))
    .unwrap();
    assert_eq!(json["root"], stale);
    assert_eq!(json["forgotten"], true);
    assert_eq!(json["path_state"], "missing");
    assert!(json["freed_bytes"].as_u64().unwrap() > 0, "{json}");
    assert!(
        !home.path().join("roots").join(&stale).exists(),
        "the Root's directory is gone"
    );
    assert!(
        home.path().join("roots").join(&root).exists(),
        "the other Root stays"
    );
    assert_eq!(
        std::fs::read_to_string(repo.path().join("README.md")).unwrap(),
        before
    );

    // The remaining Root is alone again.
    let out = stdout_of(graft(home.path()).arg("root").current_dir(repo.path()));
    assert!(!out.contains(&stale), "{out}");
    graft(home.path())
        .arg("root")
        .current_dir(repo.path())
        .assert()
        .stderr(predicate::str::is_empty());
}

#[test]
fn forget_takes_a_path_or_the_current_directory_and_names_an_unknown_root() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let elsewhere = tempfile::tempdir().unwrap();
    let worktree = elsewhere.path().join("wt");
    add_worktree(repo.path(), &worktree);
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let root = root_of(home.path(), repo.path());

    graft(home.path())
        .arg("forget")
        .arg("0123456789abcdef0123456789abcdef")
        .assert()
        .failure()
        .stderr(predicate::str::contains("no Root starts with"))
        .stderr(predicate::str::contains(&root));

    // From inside a worktree, `graft forget` removes the record of the Root
    // it is part of, since that is the one the user sees.
    let out = stdout_of(graft(home.path()).arg("forget").current_dir(&worktree));
    assert!(out.contains(&format!("Forgot Root {root}")), "{out}");
    assert!(out.contains("untouched"), "{out}");
    assert!(worktree.is_dir(), "the worktree's files stay");

    // `--path` names the repository instead.
    let other_dir = tempfile::tempdir().unwrap();
    let other = other_dir.path().join("other");
    registered_repo(home.path(), &other);
    let out = stdout_of(graft(home.path()).args(["forget", "--path", other.to_str().unwrap()]));
    assert!(out.contains("Forgot Root "), "{out}");
    assert!(other.join("README.md").is_file());

    graft(home.path())
        .args(["forget", "--path", repo.path().to_str().unwrap()])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "is a git repository but not a Root",
        ));
}

#[test]
fn forget_refuses_a_root_that_holds_grafts() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    let root = root_of(home.path(), repo.path());
    graft(home.path())
        .args(["new", "a"])
        .current_dir(repo.path())
        .assert()
        .success();

    graft(home.path())
        .args(["forget", &root])
        .assert()
        .failure()
        .stderr(predicate::str::contains("holds grafts"))
        .stderr(predicate::str::contains("graft a (live)"))
        .stderr(predicate::str::contains("`graft prune a`"));
    assert!(
        home.path()
            .join("roots")
            .join(&root)
            .join("graft.db")
            .is_file()
    );

    // Pruning the graft is what proves its work is landed or discarded, and
    // then forget goes through.
    graft(home.path())
        .args(["prune", "a"])
        .current_dir(repo.path())
        .assert()
        .success();
    graft(home.path())
        .args(["forget", &root])
        .assert()
        .success();
    assert!(!home.path().join("roots").join(&root).exists());
    assert!(repo.path().join("README.md").is_file());
}

#[test]
fn init_writes_a_template_that_declares_nothing() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let file = repo.path().join("graft.toml");

    let first = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(first.contains("Wrote"), "{first}");
    let written = std::fs::read_to_string(&file).unwrap();
    for heading in [
        "[[layer]]",
        "[radar]",
        "[integrate]",
        "[sandbox]",
        "[shell]",
        "[blueprint.default]",
    ] {
        assert!(
            written
                .lines()
                .any(|l| l.trim_start().starts_with(&format!("# {heading}"))
                    || written.lines().any(|l| l.trim() == format!("# {heading}"))),
            "{heading} missing from the template:\n{written}"
        );
    }
    // Every line is a comment, so nothing in it is a setting: Graft reads
    // no layer, no gate and no radar test from it.
    for line in written.lines().filter(|l| !l.trim().is_empty()) {
        assert!(line.starts_with('#'), "uncommented line {line:?}");
    }
    // Untracked, it is not in the base commit at all; committed, it is in
    // the base commit and still declares nothing to run.
    let before = stdout_of(graft(home.path()).arg("trust").current_dir(repo.path()));
    assert!(before.contains("No graft.toml at HEAD"), "{before}");
    git(repo.path(), &["add", "-f", "graft.toml"]);
    git(repo.path(), &["commit", "-q", "-m", "template"]);
    std::fs::write(&file, &written).unwrap();
    let trust = stdout_of(graft(home.path()).arg("trust").current_dir(repo.path()));
    assert!(trust.contains("declares nothing to approve"), "{trust}");

    // A second init leaves the file exactly as it is.
    let second = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(!second.contains("Wrote"), "{second}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), written);
}

#[test]
fn init_never_touches_an_existing_graft_toml() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let theirs = "[integrate]\ntest = \"true\"\n";
    std::fs::write(repo.path().join("graft.toml"), theirs).unwrap();

    let out = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(!out.contains("Wrote"), "{out}");
    assert_eq!(
        std::fs::read_to_string(repo.path().join("graft.toml")).unwrap(),
        theirs
    );
}

#[test]
fn init_can_be_asked_for_no_template() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    graft(home.path())
        .args(["init", "--no-template"])
        .current_dir(repo.path())
        .assert()
        .success();
    assert!(!repo.path().join("graft.toml").exists());
}

#[test]
fn init_says_what_a_graft_will_cost_on_this_filesystem() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let reflinks = crate::reflinks_here(home.path(), repo.path());

    let out = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    let line = out
        .lines()
        .find(|l| l.starts_with("Filesystem ") || l.starts_with("Grafts here"))
        .unwrap_or_else(|| panic!("no filesystem line in:\n{out}"));
    if reflinks {
        assert!(
            line.contains("supports reflinks") && line.contains("costs only what it changes"),
            "{line}"
        );
    } else {
        assert!(line.contains("cannot reflink"), "{line}");
        assert!(
            line.contains("costs its full size on disk"),
            "the cost must be named, not implied: {line}"
        );
    }

    // The same facts, named, in JSON.
    let home2 = tempfile::tempdir().unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout_of(
        graft(home2.path())
            .args(["init", "--json"])
            .current_dir(repo.path()),
    ))
    .unwrap();
    assert_eq!(json["filesystem"]["reflink"], reflinks);
    assert!(json["filesystem"]["checkout_files"].as_u64().unwrap() >= 1);
    assert_eq!(
        json["filesystem"]["cost"],
        if reflinks { "reflink" } else { "full copy" }
    );
    assert_eq!(json["blueprint"]["written"], false, "already written");
    assert_eq!(json["blueprint"]["reason"], "exists");
}

#[test]
fn init_reports_a_path_dependency_outside_the_root() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    std::fs::write(
        repo.path().join("Cargo.toml"),
        "[package]\nname = \"app\"\n\n[dependencies]\nsecant = { path = \"../secant\" }\n",
    )
    .unwrap();
    git(repo.path(), &["add", "Cargo.toml"]);
    git(repo.path(), &["commit", "-qm", "manifest"]);
    let out = stdout_of(graft(home.path()).arg("init").current_dir(repo.path()));
    assert!(
        out.contains(
            "path dependency ../secant in Cargo.toml points outside this Root and will not resolve inside a graft"
        ),
        "{out}"
    );
    assert!(
        out.contains("use a git or registry dependency, or build in Root"),
        "{out}"
    );

    // A dependency inside the Root is not reported.
    let inside = git_repo();
    std::fs::create_dir_all(inside.path().join("crates/secant")).unwrap();
    std::fs::write(
        inside.path().join("Cargo.toml"),
        "[dependencies]\nsecant = { path = \"crates/secant\" }\n",
    )
    .unwrap();
    let out = stdout_of(graft(home.path()).arg("init").current_dir(inside.path()));
    assert!(!out.contains("points outside this Root"), "{out}");
}
