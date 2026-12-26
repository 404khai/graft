//! `graft integrate`, `graft queue` and `graft rebase` (AGENTS.md Phase 13,
//! ADR 0017), on reflink grafts.
//!
//! The structural-merge test needs Mergiraf (`$GRAFT_MERGIRAF` or `PATH`);
//! with `GRAFT_TEST_MERGIRAF=1` its absence is a failure. Without it, the
//! same fixture is checked to stop as a conflict.

use std::path::{Path, PathBuf};
use std::process::Command;

use predicates::prelude::*;

use crate::{git, git_repo, graft};

const CONFIG: &str = "pub struct Config {\n    pub name: String,\n}\n";

#[test]
fn integrate_scratch_never_runs_repository_git_hooks() {
    for moved in [false, true] {
        let f = Fixture::new("", &[]);
        let dir = f.new_graft("hooks");
        let marker = f.repo.path().join("hook-ran");
        std::fs::create_dir(dir.join("hooks")).unwrap();
        for hook in [
            "pre-commit",
            "prepare-commit-msg",
            "post-commit",
            "post-checkout",
        ] {
            let path = dir.join("hooks").join(hook);
            std::fs::write(
                &path,
                format!("#!/bin/sh\nprintf triggered > '{}'\n", marker.display()),
            )
            .unwrap();
            std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o755))
                .unwrap();
        }
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "test: add hooks"]);
        std::fs::write(dir.join("pending"), "pending\n").unwrap();
        if moved {
            let other = f.new_graft("other");
            std::fs::write(other.join("other"), "other\n").unwrap();
            f.ok(&["integrate", "other", "--onto", "land"]);
        }
        git(f.repo.path(), &["config", "core.hooksPath", "hooks"]);
        let target = f.rev("land");
        f.ok(&["integrate", "hooks", "--onto", "land", "--dry-run"]);
        assert_eq!(f.rev("land"), target);
        assert!(
            !marker.exists(),
            "a dry run executed a hook outside confinement"
        );
        f.ok(&["integrate", "hooks", "--onto", "land"]);
        assert!(
            !marker.exists(),
            "landing executed a hook outside confinement"
        );
        assert_eq!(out(f.repo.path(), &["config", "core.hooksPath"]), "hooks\n");
    }
}

#[test]
fn integrate_replays_merge_trees_and_keeps_side_commits_reachable() {
    for ours in [false, true] {
        let f = Fixture::new("", &[]);
        let dir = f.new_graft("history");
        let base = f.rev("land");
        git(&dir, &["checkout", "-qb", "side"]);
        std::fs::write(dir.join("side"), "side\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "feat: side"]);
        git(&dir, &["checkout", "--detach", &base]);
        std::fs::write(dir.join("main"), "main\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "feat: main"]);
        let mut merge = vec!["merge", "--no-ff", "-m", "merge: side"];
        if ours {
            merge.extend(["-s", "ours"]);
        }
        merge.push("side");
        git(&dir, &merge);
        let originals = out(
            &dir,
            &[
                "rev-list",
                "--reverse",
                "--topo-order",
                &format!("{base}..HEAD"),
            ],
        );
        let other = f.new_graft("other");
        std::fs::write(other.join("other"), "other\n").unwrap();
        f.ok(&["integrate", "other", "--onto", "land"]);
        let target = f.rev("land");
        let result: serde_json::Value =
            serde_json::from_str(&f.ok(&["integrate", "history", "--onto", "land", "--json"]))
                .unwrap();
        let commits = result["results"][0]["commits"].as_array().unwrap();
        assert_eq!(commits.len(), 3);
        for (original, landed) in originals.lines().zip(commits) {
            let landed = landed.as_str().unwrap();
            assert_eq!(
                out(&dir, &["show", "-s", "--format=%B%an%ae%aI", original]),
                out(
                    f.repo.path(),
                    &["show", "-s", "--format=%B%an%ae%aI", landed]
                ),
            );
            assert_eq!(
                out(f.repo.path(), &["merge-base", landed, "land"]).trim(),
                landed
            );
            assert_eq!(
                out(&dir, &["show", "-s", "--format=%P", original])
                    .split_whitespace()
                    .count(),
                out(f.repo.path(), &["show", "-s", "--format=%P", landed])
                    .split_whitespace()
                    .count(),
            );
        }
        assert_eq!(
            out(
                f.repo.path(),
                &["rev-list", "--count", &format!("{target}..land")]
            )
            .trim(),
            "3"
        );
        assert_eq!(out(f.repo.path(), &["show", "land:main"]), "main\n");
        assert_eq!(out(f.repo.path(), &["show", "land:other"]), "other\n");
        assert_eq!(
            out(f.repo.path(), &["ls-tree", "--name-only", "land", "side"]).is_empty(),
            ours
        );
        assert_eq!(out(f.repo.path(), &["show", "land^2:side"]), "side\n");
        f.assert_root_clean();
    }
}

/// Staging what the gate wrote does not rely on modification times: a gate
/// that rewrites a tracked file to the same length and puts its mtime back
/// leaves only the content (and the ctime, which no process can set) saying
/// it changed, and the landing must still carry it.
///
/// Repeated, because the one write `git add` cannot see on its own is the one
/// that lands in the same whole second as the index entry it recorded: git
/// keeps an entry's change time in seconds, so inside that window the stat
/// data matches and `add` leaves the file alone. Whether a round falls in the
/// window depends on how the seconds fall, and on APFS 8 of 40 landings used
/// to drop the edit (ADR 0069). 20 rounds put a regression at roughly a 1 in
/// 100 chance of passing unseen.
#[test]
fn a_gate_edit_with_a_restored_mtime_still_lands() {
    // Same length as "one\n", so size cannot give it away either.
    let gate = "cp -p tracked reference && printf 'two\\n' > tracked && touch -r reference tracked && rm reference";
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(240);
    for round in 1..=20 {
        assert!(
            std::time::Instant::now() < deadline,
            "round {round}: the rounds before this one took over four minutes, so the \
             loop cannot reach a rate that would catch the flake"
        );
        let f = Fixture::new("", &[("tracked", "one\n"), ("change", "old\n")]);
        let dir = f.new_graft("history");
        std::fs::write(dir.join("change"), "new\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "feat: the change to land"]);
        let result: serde_json::Value = serde_json::from_str(&f.ok(&[
            "integrate",
            "history",
            "--onto",
            "land",
            "--test",
            gate,
            "--json",
        ]))
        .unwrap();
        assert_eq!(
            result["results"][0]["commit_count"], 2,
            "round {round}: the gate's edit is one more commit: {result}"
        );
        assert_eq!(
            out(f.repo.path(), &["show", "land:tracked"]),
            "two\n",
            "round {round}"
        );
        assert_eq!(
            out(f.repo.path(), &["show", "land:change"]),
            "new\n",
            "round {round}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("change")).unwrap(),
            "new\n",
            "round {round}: the graft's own file is untouched"
        );
        f.assert_root_clean();
    }
}

/// The other shapes a gate's edit can take, which staging by stat (ADR 0064)
/// took over from `git add -A --force` and must keep: a mode change, a
/// tracked file replaced by a symlink, one replaced by a directory, a write
/// only a clean filter makes visible, and a file never tracked before.
#[test]
fn a_gate_edit_of_any_shape_still_lands() {
    for (gate, filtered, mode, path, expect) in [
        ("chmod +x tracked", false, "100755", "land:tracked", "one\n"),
        (
            "rm tracked && ln -s change tracked",
            false,
            "120000",
            "land:tracked",
            "change",
        ),
        (
            "rm tracked && mkdir tracked && printf 'inner\\n' > tracked/inner",
            false,
            "040000",
            "land:tracked/inner",
            "inner\n",
        ),
        (
            "printf 'GENERATED\\n' > tracked",
            true,
            "100644",
            "land:tracked",
            "generated\n",
        ),
        (
            "printf 'fresh\\n' > fresh",
            false,
            "100644",
            "land:fresh",
            "fresh\n",
        ),
        (
            "cp -p tracked reference && printf 'two\\n' > tracked \
             && touch -r reference tracked && git update-index --assume-unchanged tracked",
            false,
            "100644",
            "land:tracked",
            "two\n",
        ),
    ] {
        let mut files = vec![("tracked", "one\n"), ("change", "old\n")];
        if filtered {
            files.push((".gitattributes", "tracked filter=caps\n"));
        }
        let f = Fixture::new("", &files);
        git(
            f.repo.path(),
            &["config", "filter.caps.clean", "tr A-Z a-z"],
        );
        let dir = f.new_graft("history");
        std::fs::write(dir.join("change"), "new\n").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", "feat: the change to land"]);
        f.ok(&["integrate", "history", "--onto", "land", "--test", gate]);
        let landed = out(f.repo.path(), &["ls-tree", "land", "--", "tracked"]);
        assert_eq!(
            landed.split_whitespace().next(),
            Some(mode),
            "gate `{gate}` staged mode: {landed}"
        );
        assert_eq!(
            out(f.repo.path(), &["show", path]),
            expect,
            "gate `{gate}` left {path}: {landed}"
        );
        f.assert_root_clean();
    }
}

#[test]
fn integrate_preserves_successful_gate_edits_in_a_final_commit() {
    for moved in [false, true] {
        for (gate, changed, failed) in [
            ("true", false, false),
            (
                "printf gated > tracked; printf generated > generated",
                true,
                false,
            ),
            (
                "printf gated > tracked; printf generated > generated; false",
                true,
                true,
            ),
        ] {
            let f = Fixture::new("", &[("tracked", "base\n")]);
            let dir = f.new_graft("history");
            std::fs::write(dir.join("tracked"), "source\n").unwrap();
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-qm", "feat: source"]);
            if moved {
                let other = f.new_graft("other");
                std::fs::write(other.join("other"), "other\n").unwrap();
                f.ok(&["integrate", "other", "--onto", "land"]);
            }
            let target = f.rev("land");
            let args = [
                "integrate",
                "history",
                "--onto",
                "land",
                "--test",
                gate,
                "--json",
            ];
            if failed {
                let result = f.cmd().args(args).output().unwrap();
                assert!(!result.status.success());
                assert_eq!(f.rev("land"), target);
            } else {
                let result: serde_json::Value = serde_json::from_str(&f.ok(&args)).unwrap();
                assert_eq!(
                    result["results"][0]["commit_count"],
                    if changed { 2 } else { 1 }
                );
                assert_eq!(
                    out(f.repo.path(), &["show", "land:tracked"]),
                    if changed { "gated" } else { "source\n" }
                );
                if changed {
                    assert_eq!(out(f.repo.path(), &["show", "land:generated"]), "generated");
                    assert_eq!(out(f.repo.path(), &["show", "land^:tracked"]), "source\n");
                }
            }
            assert_eq!(
                std::fs::read_to_string(dir.join("tracked")).unwrap(),
                "source\n"
            );
            assert!(!dir.join("generated").exists());
            assert_eq!(f.scratch_dirs(), 1, "the landing bay is the only checkout");
            f.assert_root_clean();
        }
    }
}

#[test]
fn integrate_uses_target_filters_when_target_removes_filter() {
    for mode in ["replay", "pending", "squash"] {
        let f = Fixture::new(
            "",
            &[
                (".gitattributes", "*.txt filter=caps\n"),
                ("file.txt", "one\n"),
            ],
        );
        git(
            f.repo.path(),
            &["config", "filter.caps.clean", "tr A-Z a-z"],
        );
        git(
            f.repo.path(),
            &["config", "filter.caps.smudge", "tr a-z A-Z"],
        );
        std::fs::write(f.repo.path().join("file.txt"), "ONE\n").unwrap();
        let dir = f.new_graft("filtered");
        std::fs::write(dir.join("file.txt"), "TWO\n").unwrap();
        if mode != "pending" {
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-qm", "feat: change filtered file"]);
        }
        // The target drops the filter without touching file.txt.
        let index = f.repo.path().join(".git/attributes-index");
        let plumb = |args: &[&str]| {
            let o = Command::new("git")
                .args(args)
                .current_dir(f.repo.path())
                .env("GIT_INDEX_FILE", &index)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .output()
                .unwrap();
            assert!(o.status.success(), "git {args:?}");
            String::from_utf8(o.stdout).unwrap().trim().to_owned()
        };
        plumb(&["read-tree", "land"]);
        plumb(&["rm", "-q", "--cached", ".gitattributes"]);
        let tree = plumb(&["write-tree"]);
        let commit = plumb(&[
            "commit-tree",
            &tree,
            "-p",
            "land",
            "-m",
            "chore: drop filter",
        ]);
        plumb(&["update-ref", "refs/heads/land", &commit]);
        std::fs::remove_file(&index).unwrap();
        let mut args = vec!["integrate", "filtered", "--onto", "land"];
        if mode == "squash" {
            args.push("--squash");
        }
        f.ok(&args);
        assert_eq!(
            out(f.repo.path(), &["show", "land:file.txt"]),
            "two\n",
            "{mode}"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("file.txt")).unwrap(),
            "TWO\n"
        );
        f.assert_root_clean();
    }
}

#[test]
fn integrate_filter_modes_preserve_concurrent_target_symlink() {
    for mode in ["replay", "pending"] {
        for target in ["one", "ONE"] {
            let f = Fixture::new(
                "",
                &[
                    (".gitattributes", "*.txt filter=caps\n"),
                    ("file.txt", "one"),
                ],
            );
            git(
                f.repo.path(),
                &["config", "filter.caps.clean", "tr A-Z a-z"],
            );
            git(
                f.repo.path(),
                &["config", "filter.caps.smudge", "tr a-z A-Z"],
            );
            std::fs::write(f.repo.path().join("file.txt"), "ONE").unwrap();
            git(f.repo.path(), &["add", "-A"]);
            let dir = f.new_graft("filtered");
            std::fs::write(dir.join("file.txt"), "TWO").unwrap();
            if mode == "replay" {
                git(&dir, &["add", "-A"]);
                git(&dir, &["commit", "-qm", "feat: edit file"]);
            }
            let other = f.new_graft("other");
            std::fs::remove_file(other.join("file.txt")).unwrap();
            std::os::unix::fs::symlink(target, other.join("file.txt")).unwrap();
            git(&other, &["add", "-A"]);
            git(
                &other,
                &["commit", "-qm", "feat: replace file with symlink"],
            );
            git(
                f.repo.path(),
                &["fetch", "--no-tags", other.to_str().unwrap(), "HEAD"],
            );
            git(
                f.repo.path(),
                &["update-ref", "refs/heads/land", "FETCH_HEAD"],
            );
            let before = f.rev("land");
            f.cmd()
                .args(["integrate", "filtered", "--onto", "land"])
                .assert()
                .failure()
                .stdout(predicate::str::contains("conflict"));
            assert_eq!(f.rev("land"), before, "{mode}");
            assert!(out(f.repo.path(), &["ls-tree", "land", "file.txt"]).starts_with("120000"));
            assert_eq!(out(f.repo.path(), &["show", "land:file.txt"]), target);
            f.assert_root_clean();
        }
    }
}

#[test]
fn integrate_filter_modes_clean_old_regular_side_of_symlink_replacement() {
    for mode in ["pending", "squash"] {
        let f = Fixture::new(
            "",
            &[
                (".gitattributes", "*.txt filter=rev\n"),
                ("file.txt", "one\n"),
            ],
        );
        git(f.repo.path(), &["config", "filter.rev.clean", "rev"]);
        git(f.repo.path(), &["config", "filter.rev.smudge", "rev"]);
        std::fs::write(f.repo.path().join("file.txt"), "eno\n").unwrap();
        git(f.repo.path(), &["add", "-A"]);
        let dir = f.new_graft("filtered");
        std::fs::remove_file(dir.join("file.txt")).unwrap();
        std::os::unix::fs::symlink("destination", dir.join("file.txt")).unwrap();
        if mode == "squash" {
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-qm", "feat: replace file with symlink"]);
        }
        let mut args = vec!["integrate", "filtered", "--onto", "land"];
        if mode == "squash" {
            args.push("--squash");
        }
        f.ok(&args);
        assert!(
            out(f.repo.path(), &["ls-tree", "land", "file.txt"]).starts_with("120000"),
            "{mode}"
        );
        assert_eq!(
            out(f.repo.path(), &["show", "land:file.txt"]),
            "destination",
            "{mode}"
        );
        f.assert_root_clean();
    }
}

#[test]
fn integrate_filter_sides_delete_crlf_attributes() {
    check_filter_sides("attributes");
}

#[test]
fn integrate_filter_sides_remove_filter_and_delete_file() {
    check_filter_sides("delete");
}

#[test]
fn integrate_filter_sides_replace_regular_file_with_symlink() {
    check_filter_sides("symlink");
}

fn check_filter_sides(case: &str) {
    for mode in ["replay", "pending", "squash"] {
        let attributes = if case == "attributes" {
            "* text eol=crlf\n"
        } else {
            "*.txt filter=caps\n"
        };
        let f = Fixture::new("", &[(".gitattributes", attributes), ("file.txt", "one\n")]);
        git(
            f.repo.path(),
            &["config", "filter.caps.clean", "tr A-Z a-z"],
        );
        git(
            f.repo.path(),
            &["config", "filter.caps.smudge", "tr a-z A-Z"],
        );
        if case == "attributes" {
            std::fs::write(
                f.repo.path().join(".gitattributes"),
                attributes.replace('\n', "\r\n"),
            )
            .unwrap();
            std::fs::write(f.repo.path().join("file.txt"), "one\r\n").unwrap();
        } else {
            std::fs::write(f.repo.path().join("file.txt"), "ONE\n").unwrap();
        }
        git(f.repo.path(), &["add", "-A"]);
        f.assert_root_clean();
        let dir = f.new_graft("filtered");
        if case == "attributes" {
            std::fs::remove_file(dir.join(".gitattributes")).unwrap();
        } else {
            std::fs::remove_file(dir.join("file.txt")).unwrap();
            if case == "delete" {
                std::fs::remove_file(dir.join(".gitattributes")).unwrap();
            } else {
                std::os::unix::fs::symlink("destination", dir.join("file.txt")).unwrap();
            }
        }
        if mode != "pending" {
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-qm", "feat: update filtered entries"]);
        }
        let other = f.new_graft("other");
        std::fs::write(other.join("other"), "other\n").unwrap();
        f.ok(&["integrate", "other", "--onto", "land"]);
        let mut args = vec!["integrate", "filtered", "--onto", "land"];
        if mode == "squash" {
            args.push("--squash");
        }
        f.ok(&args);
        if case == "symlink" {
            assert!(
                out(f.repo.path(), &["ls-tree", "land", "file.txt"]).starts_with("120000"),
                "{mode}"
            );
            assert_eq!(
                out(f.repo.path(), &["show", "land:file.txt"]),
                "destination",
                "{mode}"
            );
        } else {
            assert_eq!(
                out(f.repo.path(), &["ls-tree", "land", ".gitattributes"]),
                "",
                "{mode}"
            );
            if case == "delete" {
                assert_eq!(
                    out(f.repo.path(), &["ls-tree", "land", "file.txt"]),
                    "",
                    "{mode}"
                );
            }
        }
        f.assert_root_clean();
    }
}

#[test]
fn integrate_applies_filters_the_graft_adds() {
    for mode in ["replay", "pending", "squash"] {
        let f = Fixture::new("", &[("file.txt", "one\n")]);
        git(f.repo.path(), &["config", "filter.rev.clean", "rev"]);
        git(f.repo.path(), &["config", "filter.rev.smudge", "rev"]);
        let dir = f.new_graft("filtered");
        std::fs::write(dir.join(".gitattributes"), "new.txt filter=rev\n").unwrap();
        std::fs::write(dir.join("new.txt"), "wen\n").unwrap();
        if mode != "pending" {
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-qm", "feat: add filtered file"]);
        }
        let other = f.new_graft("other");
        std::fs::write(other.join("file.txt"), "two\n").unwrap();
        f.ok(&["integrate", "other", "--onto", "land"]);
        let mut args = vec!["integrate", "filtered", "--onto", "land"];
        if mode == "squash" {
            args.push("--squash");
        }
        f.ok(&args);
        assert_eq!(
            out(f.repo.path(), &["show", "land:new.txt"]),
            "new\n",
            "{mode}"
        );
        f.assert_root_clean();
    }
}

#[test]
fn integrate_replay_uses_worktree_filters_for_both_sides() {
    for crlf in [false, true] {
        let attributes = if crlf {
            "*.txt text eol=crlf\n"
        } else {
            "*.txt filter=caps\n"
        };
        let f = Fixture::new(
            "",
            &[
                (".gitattributes", attributes),
                ("file.txt", "one\ntwo\nthree\n"),
            ],
        );
        if !crlf {
            git(
                f.repo.path(),
                &["config", "filter.caps.clean", "tr A-Z a-z"],
            );
            git(
                f.repo.path(),
                &["config", "filter.caps.smudge", "tr a-z A-Z"],
            );
            git(f.repo.path(), &["config", "filter.caps.required", "true"]);
        }
        let worktree = |text: &str| {
            if crlf {
                text.replace('\n', "\r\n")
            } else {
                text.to_uppercase()
            }
        };
        std::fs::write(
            f.repo.path().join("file.txt"),
            worktree("one\ntwo\nthree\n"),
        )
        .unwrap();
        git(f.repo.path(), &["add", "file.txt"]);
        assert_eq!(
            crate::porcelain(f.repo.path()),
            "",
            "Root was dirty before integration, crlf={crlf}"
        );
        let dir = f.new_graft("history");
        for (subject, text) in [
            ("feat: first", "first\ntwo\nthree\n"),
            ("feat: last", "first\ntwo\nlast\n"),
        ] {
            std::fs::write(dir.join("file.txt"), worktree(text)).unwrap();
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-qm", subject]);
        }
        let other = f.new_graft("other");
        std::fs::write(other.join("other"), "other\n").unwrap();
        f.ok(&["integrate", "other", "--onto", "land"]);
        let gate = if crlf {
            "printf 'first\\r\\ntwo\\r\\nlast\\r\\n' | cmp - file.txt"
        } else {
            "printf 'FIRST\\nTWO\\nLAST\\n' | cmp - file.txt"
        };
        let result: serde_json::Value = serde_json::from_str(&f.ok(&[
            "integrate",
            "history",
            "--onto",
            "land",
            "--test",
            gate,
            "--json",
        ]))
        .unwrap();
        assert_eq!(result["results"][0]["commit_count"], 2);
        assert_eq!(
            out(f.repo.path(), &["show", "land:file.txt"]),
            "first\ntwo\nlast\n"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("file.txt")).unwrap(),
            worktree("first\ntwo\nlast\n")
        );
        assert_eq!(
            std::fs::read_to_string(f.repo.path().join("file.txt")).unwrap(),
            worktree("one\ntwo\nthree\n"),
            "Root's bytes changed, crlf={crlf}"
        );
        assert_eq!(
            crate::porcelain(f.repo.path()),
            "",
            "Root became dirty, crlf={crlf}"
        );
        f.assert_root_clean();
    }
}

#[test]
fn integrate_history_links_layers_once_across_replay_and_pending_conflicts() {
    let resolver = "[integrate]\nresolver = 'test -f deps/lock && printf resolved > v.txt'\ntest = 'test -f deps/lock'\n";
    let f = Fixture::new(
        &format!("{LAYER}{resolver}"),
        &[
            ("deps.lock", "v1\n"),
            (".gitignore", "deps/\n"),
            ("v.txt", "base\n"),
        ],
    );
    let dir = f.new_graft("history");
    for value in ["first\n", "second\n"] {
        std::fs::write(dir.join("v.txt"), value).unwrap();
        git(&dir, &["commit", "-qam", value.trim()]);
    }
    std::fs::write(dir.join("v.txt"), "pending\n").unwrap();
    let other = f.new_graft("other");
    std::fs::write(other.join("v.txt"), "target\n").unwrap();
    f.ok(&["integrate", "other", "--onto", "land"]);
    let target = f.rev("land");
    let (report, stderr) = f.integrate_timed(&["history", "--onto", "land"]);
    assert!(report.contains("landed   history → land"), "{report}");
    assert_eq!(steps(&stderr, "integrate: link layers"), 1);
    assert_eq!(out(f.repo.path(), &["show", "land:v.txt"]), "resolved");
    assert_eq!(
        out(
            f.repo.path(),
            &["rev-list", "--count", &format!("{target}..land")]
        )
        .trim(),
        "3"
    );
    assert_eq!(
        out(f.repo.path(), &["ls-tree", "--name-only", "land", "deps"]),
        ""
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("v.txt")).unwrap(),
        "pending\n"
    );
    assert_eq!(f.scratch_dirs(), 1, "the landing bay is the only checkout");
    f.assert_root_clean();
}

#[test]
fn integrate_preserves_order_messages_authors_and_reachability() {
    for moved in [false, true] {
        let f = Fixture::new("", &[]);
        let dir = f.new_graft("history");
        let base = f.rev("land");
        let mut originals = Vec::new();
        for n in 1..=3 {
            std::fs::write(dir.join(format!("file{n}")), format!("{n}\n")).unwrap();
            git(&dir, &["add", "-A"]);
            git(
                &dir,
                &[
                    "commit",
                    "-qm",
                    &format!("feat: step {n}\n\nBody {n}"),
                    "--author",
                    &format!("Author {n} <author{n}@example.com>"),
                ],
            );
            originals.push(out(&dir, &["rev-parse", "HEAD"]).trim().to_owned());
        }
        if moved {
            let other = f.new_graft("other");
            std::fs::write(other.join("other"), "other\n").unwrap();
            f.ok(&["integrate", "other", "--onto", "land"]);
        }
        let target = f.rev("land");
        let dry: serde_json::Value = serde_json::from_str(&f.ok(&[
            "integrate",
            "history",
            "--onto",
            "land",
            "--dry-run",
            "--json",
        ]))
        .unwrap();
        assert_eq!(dry["results"][0]["commit_count"], 3);
        assert_eq!(f.rev("land"), target);
        let result: serde_json::Value =
            serde_json::from_str(&f.ok(&["integrate", "history", "--onto", "land", "--json"]))
                .unwrap();
        let commits = result["results"][0]["commits"].as_array().unwrap();
        assert_eq!(commits.len(), 3);
        assert_eq!(result["results"][0]["commit"], commits[2]);
        for (original, landed) in originals.iter().zip(commits) {
            let landed = landed.as_str().unwrap();
            assert_eq!(
                out(&dir, &["show", "-s", "--format=%B%an%ae%aI", original]),
                out(
                    f.repo.path(),
                    &["show", "-s", "--format=%B%an%ae%aI", landed]
                )
            );
            assert_eq!(
                out(f.repo.path(), &["merge-base", landed, "land"]).trim(),
                landed
            );
            if !moved {
                assert_eq!(landed, original);
            }
        }
        assert_eq!(
            out(
                f.repo.path(),
                &["rev-list", "--count", &format!("{target}..land")]
            )
            .trim(),
            "3"
        );
        assert_ne!(base, f.rev("land"));
        f.assert_root_clean();
    }
}

#[test]
fn integrate_squash_combines_all_subjects_and_hashes() {
    let f = Fixture::new("", &[]);
    let dir = f.new_graft("history");
    let base = f.rev("land");
    let mut hashes = Vec::new();
    for n in 1..=3 {
        std::fs::write(dir.join(format!("file{n}")), "data").unwrap();
        git(&dir, &["add", "-A"]);
        git(&dir, &["commit", "-qm", &format!("feat: step {n}")]);
        hashes.push(
            out(&dir, &["rev-parse", "--short", "HEAD"])
                .trim()
                .to_owned(),
        );
    }
    let preview = f.ok(&[
        "integrate",
        "history",
        "--onto",
        "land",
        "--squash",
        "--dry-run",
    ]);
    assert!(preview.contains("would land 1 commit:"), "{preview}");
    assert!(preview.contains("would squash 3 commits:"), "{preview}");
    assert_eq!(f.rev("land"), base);
    let result: serde_json::Value = serde_json::from_str(&f.ok(&[
        "integrate",
        "history",
        "--onto",
        "land",
        "--squash",
        "--json",
    ]))
    .unwrap();
    assert_eq!(result["results"][0]["commit_count"], 1);
    assert!(
        result["results"][0]["output"]
            .as_str()
            .unwrap()
            .contains("squashed 3 commits")
    );
    assert_eq!(
        out(
            f.repo.path(),
            &["rev-list", "--count", &format!("{base}..land")]
        )
        .trim(),
        "1"
    );
    let message = out(f.repo.path(), &["show", "-s", "--format=%B", "land"]);
    for (n, hash) in hashes.iter().enumerate() {
        assert!(message.contains(&format!("feat: step {} ({hash})", n + 1)));
    }
}

#[test]
fn integrate_history_appends_dirty_changes_and_gate_failure_lands_nothing() {
    let f = Fixture::new("", &[]);
    let dir = f.new_graft("history");
    let base = f.rev("land");
    std::fs::write(dir.join("committed"), "committed").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: committed"]);
    let original = out(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    std::fs::write(dir.join("dirty"), "dirty").unwrap();
    f.cmd()
        .args(["integrate", "history", "--onto", "land", "--test", "false"])
        .assert()
        .failure();
    assert_eq!(f.rev("land"), base);
    f.ok(&[
        "integrate",
        "history",
        "--onto",
        "land",
        "--message",
        "feat: dirty",
    ]);
    assert_eq!(f.rev("land^"), original);
    assert!(
        out(f.repo.path(), &["show", "-s", "--format=%B", "land"]).starts_with("feat: dirty\n")
    );
    assert_eq!(out(f.repo.path(), &["show", "land:dirty"]), "dirty");
}

struct Fixture {
    home: tempfile::TempDir,
    repo: tempfile::TempDir,
    /// Environment every `graft` this fixture runs gets on top of the
    /// caller's: `None` removes a variable the test runner set.
    env: Vec<(&'static str, Option<&'static str>)>,
}

#[test]
fn integrate_preserves_empty_and_net_zero_commits() {
    let f = Fixture::new("", &[]);
    let dir = f.new_graft("history");
    let base = f.rev("land");
    git(&dir, &["commit", "--allow-empty", "-qm", "feat: empty"]);
    std::fs::write(dir.join("temporary"), "data").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: add"]);
    git(&dir, &["rm", "temporary"]);
    git(&dir, &["commit", "-qm", "revert: add"]);
    let original = out(&dir, &["rev-parse", "HEAD"]).trim().to_owned();
    f.ok(&["integrate", "history", "--onto", "land"]);
    assert_eq!(f.rev("land"), original);
    assert_eq!(f.rev("land^{tree}"), f.rev(&format!("{base}^{{tree}}")));
    assert_eq!(
        out(
            f.repo.path(),
            &["rev-list", "--count", &format!("{base}..land")]
        )
        .trim(),
        "3"
    );
}

#[test]
fn integrate_history_replay_conflict_lands_nothing() {
    let f = Fixture::new("", &[("value", "base\n")]);
    let dir = f.new_graft("history");
    for value in ["first\n", "second\n"] {
        std::fs::write(dir.join("value"), value).unwrap();
        git(&dir, &["commit", "-qam", value.trim()]);
    }
    let other = f.new_graft("other");
    std::fs::write(other.join("value"), "other\n").unwrap();
    f.ok(&["integrate", "other", "--onto", "land"]);
    let target = f.rev("land");
    let result = f
        .cmd()
        .args(["integrate", "history", "--onto", "land", "--json"])
        .output()
        .unwrap();
    assert!(!result.status.success());
    let result: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(result["results"][0]["code"], "conflict");
    assert_eq!(f.rev("land"), target);
    assert_eq!(result["results"][0]["commit_count"], 0);
}

#[test]
fn integrate_history_replays_renames_symlinks_and_modes() {
    let f = Fixture::new("", &[("old", "data\n")]);
    let dir = f.new_graft("history");
    git(&dir, &["mv", "old", "renamed"]);
    git(&dir, &["commit", "-qm", "refactor: rename"]);
    std::os::unix::fs::symlink("renamed", dir.join("link")).unwrap();
    std::fs::set_permissions(
        dir.join("renamed"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: link and mode"]);
    let other = f.new_graft("other");
    std::fs::write(other.join("other"), "other\n").unwrap();
    f.ok(&["integrate", "other", "--onto", "land"]);
    f.ok(&["integrate", "history", "--onto", "land"]);
    let tree = out(f.repo.path(), &["ls-tree", "land"]);
    assert!(!tree.contains("\told\n"), "{tree}");
    assert!(tree.contains("100755 blob"), "{tree}");
    assert!(tree.contains("120000 blob"), "{tree}");
    assert_eq!(out(f.repo.path(), &["show", "land:link"]), "renamed");
    assert_eq!(out(f.repo.path(), &["show", "land:renamed"]), "data\n");
}

/// `git` in `dir`, returning stdout.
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

impl Fixture {
    fn new(toml: &str, files: &[(&str, &str)]) -> Self {
        Self::with_env(toml, files, &[])
    }

    fn with_env(
        toml: &str,
        files: &[(&str, &str)],
        env: &[(&'static str, Option<&'static str>)],
    ) -> Self {
        let home = tempfile::tempdir().unwrap();
        let repo = git_repo();
        git(repo.path(), &["config", "user.name", "Graft Test"]);
        git(repo.path(), &["config", "user.email", "test@graft.invalid"]);
        std::fs::write(repo.path().join("graft.toml"), toml).unwrap();
        for (p, c) in files {
            let path = repo.path().join(p);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, c).unwrap();
        }
        git(repo.path(), &["add", "-A"]);
        git(repo.path(), &["commit", "-qm", "fixture"]);
        git(repo.path(), &["branch", "land"]);
        let f = Self {
            home,
            repo,
            env: env.to_vec(),
        };
        f.ok(&["init"]);
        f.ok(&["trust"]);
        f
    }

    fn cmd(&self) -> assert_cmd::Command {
        let mut c = graft(self.home.path());
        c.current_dir(self.repo.path())
            .env_remove("GRAFT_FS")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for (key, value) in &self.env {
            match value {
                Some(value) => c.env(key, value),
                None => c.env_remove(key),
            };
        }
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

    fn new_graft(&self, name: &str) -> PathBuf {
        self.ok(&["new", name, "--backend", "reflink", "--from", "land"]);
        PathBuf::from(self.ok(&["path", name]).trim())
    }

    /// Runs a graft command that must fail, returning its stderr.
    fn fails(&self, args: &[&str]) -> String {
        let o = self.cmd().args(args).output().unwrap();
        assert!(
            !o.status.success(),
            "graft {args:?} succeeded: {}",
            String::from_utf8_lossy(&o.stdout)
        );
        String::from_utf8(o.stderr).unwrap()
    }

    fn rev(&self, r: &str) -> String {
        out(self.repo.path(), &["rev-parse", r]).trim().to_owned()
    }

    /// `git fsck` and a clean Root working tree.
    fn assert_root_clean(&self) {
        let fsck = Command::new("git")
            .args(["fsck", "--strict", "--no-progress"])
            .current_dir(self.repo.path())
            .output()
            .unwrap();
        assert!(
            fsck.status.success(),
            "fsck: {}",
            String::from_utf8_lossy(&fsck.stderr)
        );
        assert_eq!(
            crate::porcelain(self.repo.path()),
            "",
            "Root's working tree changed"
        );
    }
}

const GATE: &str = "[integrate]\ntest = \"sh check.sh\"\ntimeout_secs = 60\n";
const CHECK: &str =
    "#!/bin/sh\n# The gate: fails if any graft left a file called broken.\ntest ! -e broken\n";

/// A gate runs with a home of its own, so pnpm would resolve a store the
/// tree's markers do not name and purge the cloned tree before the test
/// (ADR 0084). The store the marker names is the one the gate gets.
#[test]
fn the_gate_runs_with_the_store_its_dependency_markers_name() {
    let store = tempfile::tempdir().unwrap();
    let toml = format!(
        "[integrate]\ntest = 'test \"$npm_config_store_dir\" = \"{}\"'\nshell = \"sh\"\ntimeout_secs = 60\n",
        store.path().display()
    );
    let marker = format!(
        "layoutVersion: 5\npackageManager: pnpm@10.18.3\nstoreDir: {}\n",
        store.path().display()
    );
    let f = Fixture::new(&toml, &[("web/node_modules/.modules.yaml", &marker)]);
    let a = f.new_graft("a");
    std::fs::write(a.join("change.txt"), "x\n").unwrap();
    let report = f.ok(&["integrate", "a", "--onto", "land"]);
    assert!(report.contains("landed   a → land"), "{report}");
}

/// A gate has no terminal either: when the store is not on this machine,
/// pnpm is allowed the reinstall it would otherwise abort on.
#[test]
fn the_gate_lets_pnpm_reinstall_where_no_one_can_be_asked() {
    let toml = "[integrate]\ntest = 'test \"$CI\" = \"1\"'\nshell = \"sh\"\ntimeout_secs = 60\n";
    // A CI runner sets `CI` itself, which is exactly the "already said yes"
    // case: clear it so this tests what graft adds.
    let f = Fixture::with_env(
        toml,
        &[(
            "web/node_modules/.modules.yaml",
            "storeDir: /nonexistent/pnpm/store/v10\n",
        )],
        &[("CI", None)],
    );
    let a = f.new_graft("a");
    std::fs::write(a.join("change.txt"), "x\n").unwrap();
    let report = f.ok(&["integrate", "a", "--onto", "land"]);
    assert!(report.contains("landed   a → land"), "{report}");
}

#[test]
fn non_overlapping_grafts_integrate_unattended() {
    let f = Fixture::new(
        GATE,
        &[
            ("check.sh", CHECK),
            ("src/a.txt", "a\n"),
            ("src/b.txt", "b\n"),
        ],
    );
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("src/a.txt"), "a changed\n").unwrap();
    std::fs::write(b.join("src/b.txt"), "b changed\n").unwrap();
    std::fs::write(b.join("src/new.txt"), "new\n").unwrap();
    git(&b, &["add", "src/new.txt"]);
    git(&b, &["commit", "-qm", "feat: add new.txt"]);
    let before = f.rev("main");
    let report = f.ok(&["integrate", "a", "b", "--onto", "land"]);
    assert!(
        report.contains("landed   a → land") && report.contains("landed   b → land"),
        "{report}"
    );
    // One commit for a, b's original commit, then b's uncommitted changes.
    let log = out(f.repo.path(), &["log", "--format=%s%n%b", "land", "-3"]);
    assert!(log.contains("feat: add new.txt"), "{log}");
    assert!(log.contains("chore: integrate graft a"), "{log}");
    assert!(
        log.contains("Graft: a ") && log.contains("Graft: b "),
        "{log}"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "land:src/a.txt"]),
        "a changed\n"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "land:src/b.txt"]),
        "b changed\n"
    );
    assert_eq!(out(f.repo.path(), &["show", "land:src/new.txt"]), "new\n");
    assert_eq!(f.rev("main"), before, "main moved");
    f.assert_root_clean();
    let ls = f.ok(&["ls"]);
    assert!(ls.contains("integrated"), "{ls}");
    let q = f.ok(&["queue"]);
    assert_eq!(q.matches("landed").count(), 2, "{q}");
    // An integrated graft prunes without --force.
    f.ok(&["prune", "a"]);
    let refs = out(f.repo.path(), &["for-each-ref", "refs/graft/integrating"]);
    assert_eq!(refs, "", "staging refs left");
}

/// A `[integrate]` table whose gate is `script`, escaped as a TOML basic
/// string, with a one-minute timeout.
fn integrate_toml(script: &str) -> String {
    let escaped = script.replace('\\', "\\\\").replace('"', "\\\"");
    format!("[integrate]\ntest = \"{escaped}\"\ntimeout_secs = 60\n")
}

/// A gate gets a writable home and temp directories of its own, outside
/// the checkout and removed when the run ends: a suite that writes
/// `user://` data, caches or logs under `$HOME`, `$XDG_*` or `$TMPDIR`
/// passes without redirecting them into the tree, so it cannot leak a
/// `.gate-home/` of its own into what lands (ADR 0053).
#[test]
fn a_gate_gets_a_writable_home_outside_the_checkout() {
    let gate = concat!(
        "printf '%s\\n' \"$HOME\" \"$XDG_CONFIG_HOME\" \"$XDG_CACHE_HOME\" ",
        "\"$XDG_DATA_HOME\" \"$XDG_STATE_HOME\" \"$XDG_RUNTIME_DIR\" ",
        "\"$TMPDIR\" \"$GRAFT_SANDBOX_HOME\" \"$PWD\" > gate-env",
        " && mkdir -p \"$HOME/.local/share/godot/app_userdata\"",
        " \"$XDG_CACHE_HOME/godot\"",
        " && printf cache > \"$HOME/.local/share/godot/app_userdata/log.txt\"",
        " && printf tmp > \"$TMPDIR/scratch\"",
        " && printf cfg > \"$XDG_CONFIG_HOME/godot.cfg\"",
    );
    let f = Fixture::new(&integrate_toml(gate), &[]);
    let dir = f.new_graft("home");
    std::fs::write(dir.join("app.txt"), "changed\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: change"]);
    f.ok(&["integrate", "home", "--onto", "land"]);

    // What the gate wrote inside the checkout is the caller's output; the
    // paths it wrote them through are not inside the checkout at all.
    let env = out(f.repo.path(), &["show", "land:gate-env"]);
    let lines: Vec<&str> = env.lines().collect();
    assert_eq!(lines.len(), 9, "{env}");
    let (home, config, cache, data, state, run, tmp, scratch, cwd) = (
        Path::new(lines[0]),
        Path::new(lines[1]),
        Path::new(lines[2]),
        Path::new(lines[3]),
        Path::new(lines[4]),
        Path::new(lines[5]),
        Path::new(lines[6]),
        Path::new(lines[7]),
        Path::new(lines[8]),
    );
    for (what, path) in [
        ("HOME", home),
        ("XDG_CONFIG_HOME", config),
        ("XDG_CACHE_HOME", cache),
        ("XDG_DATA_HOME", data),
        ("XDG_STATE_HOME", state),
        ("XDG_RUNTIME_DIR", run),
        ("TMPDIR", tmp),
        ("GRAFT_SANDBOX_HOME", scratch),
    ] {
        assert!(
            path.starts_with(f.home.path()),
            "{what} is {path:?}, outside $GRAFT_HOME"
        );
        assert!(
            !path.starts_with(cwd),
            "{what} is inside the checkout {cwd:?}"
        );
        assert!(path != cwd, "{what} is the checkout");
    }
    assert!(
        home.starts_with(scratch) && tmp.starts_with(scratch),
        "{env}"
    );
    assert_eq!(cache, home.join(".cache"));
    assert_eq!(data, home.join(".local/share"), "XDG_DATA_HOME");
    assert!(
        !cwd.join(".gate-home").exists() && !cwd.join(".graft-scratch-tmp").exists(),
        "the gate's own scratch paths are in the checkout"
    );
    assert_eq!(out(f.repo.path(), &["show", "land:app.txt"]), "changed\n");
    assert_eq!(f.scratch_homes(), 0, "a scratch home outlived the run");
    f.assert_root_clean();
}

/// Only what the gate wrote into the checkout itself can land; a home it
/// was given cannot.
#[test]
fn a_scratch_home_never_reaches_a_landed_commit() {
    let f = Fixture::new(
        &integrate_toml("mkdir -p $XDG_DATA_HOME/godot && printf x > $HOME/.cache/lock"),
        &[],
    );
    let dir = f.new_graft("quiet");
    std::fs::write(dir.join("app.txt"), "changed\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: change"]);
    f.ok(&["integrate", "quiet", "--onto", "land"]);
    assert_eq!(
        out(f.repo.path(), &["ls-tree", "-r", "--name-only", "land"]),
        "README.md\napp.txt\ngraft.toml\n"
    );
    assert_eq!(f.scratch_homes(), 0);
}

/// A gate's shell is `bash` when it is on `PATH`: arrays, `[[ ... ]]` and
/// `local` are what suites and agents write, and on Debian and Ubuntu
/// `/bin/sh` is dash, which rejects them (ADR 0053).
#[test]
#[allow(clippy::print_stderr)] // skipping says so in the log
fn a_gate_runs_under_bash_when_it_is_available() {
    if Command::new("bash").arg("-c").arg("true").output().is_err() {
        eprintln!("skipping: bash is not installed");
        return;
    }
    let gate = "files=(one two); for f in \"${files[@]}\"; do [[ -n $f ]] || exit 1; done; printf '%s' \"${#files[@]}\" > count";
    let f = Fixture::new(&integrate_toml(gate), &[]);
    let dir = f.new_graft("bashy");
    std::fs::write(dir.join("app.txt"), "changed\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: change"]);
    f.ok(&["integrate", "bashy", "--onto", "land"]);
    assert_eq!(out(f.repo.path(), &["show", "land:count"]), "2");
    f.assert_root_clean();
}

/// A gate that fails under `sh` says which shell ran it and, when the
/// output is a shell syntax error rather than a failing test, names the
/// setting that changes it.
#[test]
fn a_gate_names_its_shell_and_how_to_change_it() {
    // An unterminated `if` is a syntax error under dash and under bash in
    // sh mode alike, so the hint is checked on every platform.
    let f = Fixture::new(
        &format!(
            "{}shell = \"sh\"\n",
            integrate_toml("if true; then printf open")
        ),
        &[],
    );
    let dir = f.new_graft("dash");
    std::fs::write(dir.join("app.txt"), "changed\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: change"]);
    let o = f
        .cmd()
        .args(["integrate", "dash", "--onto", "land"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let log = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(
        log.contains("test gate `if true; then printf open` failed") && log.contains(" under `"),
        "{log}"
    );
    assert!(
        log.contains("hint: that is a shell syntax error, not a failing test"),
        "{log}"
    );
    assert!(log.contains("[integrate] shell = \"bash\""), "{log}");
    assert_eq!(f.scratch_homes(), 0);
}

/// Changing only the shell changes what is approved: a gate approved
/// under one shell is not approved under another.
#[test]
fn the_shell_is_part_of_what_the_gate_approves() {
    let f = Fixture::new("[integrate]\ntest = \"true\"\n", &[]);
    let dir = f.new_graft("approved");
    std::fs::write(dir.join("app.txt"), "changed\n").unwrap();
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "feat: change"]);
    // The table is read at the target's head, which is where a gate lands.
    git(f.repo.path(), &["checkout", "-q", "land"]);
    std::fs::write(
        f.repo.path().join("graft.toml"),
        "[integrate]\ntest = \"true\"\nshell = \"sh\"\n",
    )
    .unwrap();
    git(f.repo.path(), &["commit", "-qam", "gate: pin sh"]);
    git(f.repo.path(), &["checkout", "-q", "main"]);
    let o = f
        .cmd()
        .args(["integrate", "approved", "--onto", "land"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let log = String::from_utf8_lossy(&o.stdout);
    assert!(log.contains("not approved"), "{log}");
    assert!(log.contains("test `true` under `sh`"), "{log}");
}

#[test]
fn a_failing_gate_keeps_the_graft_live_and_root_unchanged() {
    let f = Fixture::new(GATE, &[("check.sh", CHECK)]);
    let a = f.new_graft("a");
    std::fs::write(a.join("broken"), "oops\n").unwrap();
    let before = f.rev("land");
    let o = f
        .cmd()
        .args(["integrate", "a", "--onto", "land"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.contains("failed   a → land"), "{stdout}");
    assert!(
        stdout.contains("test gate `sh check.sh` failed"),
        "{stdout}"
    );
    assert_eq!(
        f.rev("land"),
        before,
        "Root received a commit that failed the gate"
    );
    let objects_before = out(f.repo.path(), &["count-objects", "-v"]);
    assert!(f.ok(&["ls"]).contains(" live "), "graft not live");
    f.cmd()
        .arg("queue")
        .assert()
        .success()
        .stdout(predicate::str::contains("failed").and(predicate::str::contains("test gate")));
    // Fixed, it lands; a dry run first changes nothing.
    std::fs::remove_file(a.join("broken")).unwrap();
    std::fs::write(a.join("fixed.txt"), "ok\n").unwrap();
    let dry = f.ok(&["integrate", "a", "--onto", "land", "--dry-run"]);
    assert!(dry.contains("checked  a → land"), "{dry}");
    assert_eq!(f.rev("land"), before);
    assert_eq!(out(f.repo.path(), &["count-objects", "-v"]), objects_before);
    f.ok(&[
        "integrate",
        "a",
        "--onto",
        "land",
        "-m",
        "fix: add fixed.txt",
    ]);
    assert_eq!(
        out(f.repo.path(), &["log", "-1", "--format=%s", "land"]),
        "fix: add fixed.txt\n"
    );
    f.assert_root_clean();
}

/// A missing target is an error that names `--create-branch`; with it,
/// the branch starts at Root's HEAD, a dry run creates nothing, and later
/// requests stack on the new branch.
#[test]
fn create_branch_makes_a_missing_target_at_roots_head() {
    let f = Fixture::new("", &[("x.txt", "x\n"), ("y.txt", "y\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("x.txt"), "x changed\n").unwrap();
    std::fs::write(b.join("y.txt"), "y changed\n").unwrap();
    f.cmd()
        .args(["integrate", "a", "--onto", "feat/new", "--dry-run"])
        .assert()
        .failure()
        .stderr(
            predicate::str::contains("no branch feat/new")
                .and(predicate::str::contains("--create-branch")),
        );

    let dry = f.ok(&[
        "integrate",
        "a",
        "--onto",
        "feat/new",
        "--create-branch",
        "--dry-run",
    ]);
    assert!(dry.contains("checked  a → feat/new"), "{dry}");
    assert_eq!(
        out(f.repo.path(), &["branch", "--list", "feat/new"]),
        "",
        "a dry run created the branch"
    );

    let head = f.rev("HEAD");
    let report = f.ok(&[
        "integrate",
        "a",
        "b",
        "--onto",
        "feat/new",
        "--create-branch",
    ]);
    assert!(
        report.contains("landed   a → feat/new") && report.contains("landed   b → feat/new"),
        "{report}"
    );
    assert_eq!(
        f.rev("feat/new~2"),
        head,
        "the branch did not start at Root's HEAD"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "feat/new:x.txt"]),
        "x changed\n"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "feat/new:y.txt"]),
        "y changed\n"
    );
    assert_eq!(f.rev("HEAD"), head, "Root's checkout moved");
    f.assert_root_clean();
}

/// `--test` gates one call with no `[integrate]` table and no `graft
/// trust`, and replaces graft.toml's gate for that call.
#[test]
fn a_per_call_gate_needs_no_graft_toml() {
    let f = Fixture::new("", &[("check.sh", CHECK)]);
    let a = f.new_graft("a");
    std::fs::write(a.join("broken"), "oops\n").unwrap();
    let before = f.rev("land");
    let o = f
        .cmd()
        .args([
            "integrate",
            "a",
            "--onto",
            "land",
            "--test",
            "sh check.sh",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["gated"], true, "{v}");
    assert_eq!(v["results"][0]["code"], "gate_failed", "{v}");
    assert_eq!(
        f.rev("land"),
        before,
        "Root received a commit that failed the gate"
    );
    assert!(f.ok(&["ls"]).contains(" live "), "graft not live");

    std::fs::remove_file(a.join("broken")).unwrap();
    std::fs::write(a.join("fixed.txt"), "ok\n").unwrap();
    let report = f.ok(&["integrate", "a", "--onto", "land", "--test", "sh check.sh"]);
    assert!(report.contains("landed   a → land"), "{report}");
    assert!(!report.contains("no test gate ran"), "{report}");
    f.assert_root_clean();
}

/// The caller's gate replaces an unapproved one from graft.toml: what the
/// operator typed is not repository input, and graft.toml's is never run.
#[test]
fn a_per_call_gate_replaces_graft_tomls() {
    let f = Fixture::new("", &[("x.txt", "x\n")]);
    // A gate committed after `graft trust`, so it is not approved.
    std::fs::write(
        f.repo.path().join("graft.toml"),
        "[integrate]\ntest = \"touch ran-toml-gate\"\n",
    )
    .unwrap();
    git(f.repo.path(), &["commit", "-qam", "gate"]);
    git(f.repo.path(), &["branch", "-f", "land"]);
    let a = f.new_graft("a");
    std::fs::write(a.join("x.txt"), "x changed\n").unwrap();
    f.cmd()
        .args(["integrate", "a", "--onto", "land"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("not approved"));
    f.ok(&["integrate", "a", "--onto", "land", "--test", "true"]);
    assert_eq!(out(f.repo.path(), &["show", "land:x.txt"]), "x changed\n");
    assert!(!f.repo.path().join("ran-toml-gate").exists());
}

#[test]
fn the_checked_out_branch_needs_update_checkout() {
    let f = Fixture::new("", &[("x.txt", "x\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("x.txt"), "y\n").unwrap();
    let o = f
        .cmd()
        .args(["integrate", "a", "--onto", "main"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("checked out in Root"));
    assert_eq!(
        std::fs::read_to_string(f.repo.path().join("x.txt")).unwrap(),
        "x\n"
    );
    f.ok(&["integrate", "a", "--onto", "main", "--update-checkout"]);
    assert_eq!(
        std::fs::read_to_string(f.repo.path().join("x.txt")).unwrap(),
        "y\n"
    );
    f.assert_root_clean();
}

/// AGENTS.md Phase 13: a conflict that a line-based merge fails is
/// resolved by the structural merge step.
#[test]
fn a_reordering_conflict_is_resolved_structurally() {
    let f = Fixture::new("", &[("src/config.rs", CONFIG)]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(
        a.join("src/config.rs"),
        CONFIG.replace("String,\n", "String,\n    pub port: u16,\n"),
    )
    .unwrap();
    std::fs::write(
        b.join("src/config.rs"),
        CONFIG.replace("String,\n", "String,\n    pub verbose: bool,\n"),
    )
    .unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let mergiraf = graft_integrate::Merger::detect();
    if mergiraf.mergiraf().is_none() {
        assert_ne!(
            std::env::var("GRAFT_TEST_MERGIRAF").as_deref(),
            Ok("1"),
            "mergiraf required"
        );
        let o = f
            .cmd()
            .args(["integrate", "b", "--onto", "land"])
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&o.stdout);
        assert!(
            stdout.contains("conflict b → land")
                && stdout.contains("src/config.rs: conflicts a line merge could not resolve")
                && stdout.contains("Mergiraf is not installed"),
            "{stdout}"
        );
        return;
    }
    let report = f.ok(&["integrate", "b", "--onto", "land"]);
    assert!(report.contains("landed   b → land"), "{report}");
    let merged = out(f.repo.path(), &["show", "land:src/config.rs"]);
    assert!(
        merged.contains("pub port: u16,") && merged.contains("pub verbose: bool,"),
        "{merged}"
    );
    assert!(
        f.ok(&["queue", "--verbose"])
            .contains("structural merge (Mergiraf): src/config.rs")
    );
    f.assert_root_clean();
}

#[test]
fn the_resolver_hook_settles_conflicts() {
    let resolver = "[integrate]\nresolver = \"sh resolve.sh\"\n";
    // The resolver keeps the graft's side: theirs is after the =======.
    let script = "for f in $GRAFT_CONFLICTS; do test -s \"$GRAFT_INTEGRATE_INFO/graft.diff\" || exit 1; sed -e '/^<<<<<<< /,/^=======$/d' -e '/^>>>>>>> /d' \"$f\" > \"$f.new\" && mv \"$f.new\" \"$f\"; done\n";
    let f = Fixture::new(resolver, &[("resolve.sh", script), ("v.txt", "1\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("v.txt"), "2\n").unwrap();
    std::fs::write(b.join("v.txt"), "3\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let report = f.ok(&["integrate", "b", "--onto", "land"]);
    assert!(report.contains("landed   b → land"), "{report}");
    assert_eq!(out(f.repo.path(), &["show", "land:v.txt"]), "3\n");
}

/// A graft whose commits only conflict one at a time merges cleanly as a
/// whole, as `git merge` of its tip would: integrate lands it instead of
/// reporting a conflict no merge has.
#[test]
fn integrate_lands_a_change_whose_history_replay_conflicts_alone() {
    let f = Fixture::new("", &[("value", "base\n")]);
    let dir = f.new_graft("history");
    std::fs::write(dir.join("value"), "parked\n").unwrap();
    git(&dir, &["commit", "-qam", "wip: park the value"]);
    std::fs::write(dir.join("value"), "settled\n").unwrap();
    git(&dir, &["commit", "-qam", "feat: settle the value"]);
    let other = f.new_graft("other");
    std::fs::write(other.join("value"), "settled\n").unwrap();
    f.ok(&["integrate", "other", "--onto", "land"]);
    let report = f.ok(&["integrate", "history", "--onto", "land"]);
    assert!(report.contains("landed   history → land"), "{report}");
    assert!(!report.contains("conflicts:"), "{report}");
    assert_eq!(out(f.repo.path(), &["show", "land:value"]), "settled\n");
    assert!(
        f.ok(&["queue", "--verbose"])
            .contains("one at a time conflicted (at "),
        "the fallback is not recorded"
    );
}

/// A conflict's reason says what happened; Mergiraf is named only as a
/// missing tool, never as the cause of the conflict.
#[test]
fn integrate_conflicts_do_not_blame_a_missing_tool() {
    let f = Fixture::new("", &[("v.txt", "1\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("v.txt"), "2\n").unwrap();
    std::fs::write(b.join("v.txt"), "3\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let o = f
        .cmd()
        .args(["integrate", "b", "--onto", "land"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let stderr = String::from_utf8_lossy(&o.stderr);
    let stdout = String::from_utf8_lossy(&o.stdout);
    let listed = stdout
        .lines()
        .find(|l| l.contains("v.txt: "))
        .unwrap_or_default()
        .to_owned();
    // What happened, in one of two forms depending on whether Mergiraf was
    // there to try the file; never a claim that something is missing.
    assert!(
        listed.contains("conflicts a line merge could not resolve")
            || listed.contains("conflicts neither a line merge nor Mergiraf resolved"),
        "{stdout}"
    );
    assert!(!listed.contains("is not installed"), "{listed}");
    let installed = graft_integrate::Merger::detect().mergiraf().is_some();
    // A note when nothing could try it, and never a claim it is missing
    // when it is there.
    assert_eq!(
        stdout.contains("Mergiraf is not installed"),
        !installed,
        "{stdout}"
    );
    assert!(!stderr.contains("Mergiraf is not installed"), "{stderr}");
}

/// A path whose `.gitattributes` sets `merge=union` resolves conflicting
/// lines by keeping both sides, as a plain `git merge` would (Andre's
/// field report: a lockfile configured for union landed in a plain merge
/// but integrate called it a conflict).
#[test]
fn integrate_honours_merge_union_attributes() {
    let f = Fixture::new(
        "",
        &[
            (".gitattributes", "f.txt merge=union\n"),
            ("f.txt", "A\nB\nC\n"),
        ],
    );
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("f.txt"), "A1\nB\nC\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    std::fs::write(b.join("f.txt"), "A2\nB\nC\n").unwrap();
    let o = f
        .cmd()
        .args(["integrate", "b", "--onto", "land"])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(
        out(f.repo.path(), &["show", "land:f.txt"]),
        "A1\nA2\nB\nC\n"
    );
    f.assert_root_clean();
}

/// A resolver that keeps the graft's side drops changes the target made
/// since the graft's base: integrate says so, naming the files, and lands
/// what the merge produced.
#[test]
fn integrate_warns_when_it_drops_newer_changes_on_the_target() {
    let resolver = "[integrate]\nresolver = \"sh resolve.sh\"\n";
    let script = "for f in $GRAFT_CONFLICTS; do sed -e '/^<<<<<<< /,/^=======$/d' -e '/^>>>>>>> /d' \"$f\" > \"$f.new\" && mv \"$f.new\" \"$f\"; done\n";
    let f = Fixture::new(resolver, &[("resolve.sh", script), ("v.txt", "one\ntwo\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("v.txt"), "one changed\ntwo\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    std::fs::write(b.join("v.txt"), "one\ntwo changed\n").unwrap();
    let o = f
        .cmd()
        .args(["integrate", "b", "--onto", "land"])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(
        stderr.contains("your branch is behind shared files you touch") && stderr.contains("v.txt"),
        "{stderr}"
    );
    // The warning does not change what lands.
    assert_eq!(
        out(f.repo.path(), &["show", "land:v.txt"]),
        "one\ntwo changed\n"
    );
    assert!(
        f.ok(&["queue", "--verbose"])
            .contains("shared files you touch")
    );
    f.assert_root_clean();
}

/// A merge that keeps the target's newer changes warns about nothing.
#[test]
fn integrate_keeps_quiet_when_the_merge_keeps_the_targets_changes() {
    let f = Fixture::new("", &[("v.txt", "one\ntwo\nthree\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("v.txt"), "one\ntwo\nthree\nfour\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    std::fs::write(b.join("v.txt"), "zero\none\ntwo\nthree\n").unwrap();
    let o = f
        .cmd()
        .args(["integrate", "b", "--onto", "land"])
        .output()
        .unwrap();
    assert!(o.status.success());
    let stderr = String::from_utf8_lossy(&o.stderr);
    assert!(!stderr.contains("shared files you touch"), "{stderr}");
    assert_eq!(
        out(f.repo.path(), &["show", "land:v.txt"]),
        "zero\none\ntwo\nthree\nfour\n"
    );
}

#[test]
fn unapproved_gates_stop_the_entry() {
    let f = Fixture::new("", &[("check.sh", CHECK)]);
    // A gate added after `graft trust` is not approved.
    std::fs::write(f.repo.path().join("graft.toml"), GATE).unwrap();
    git(f.repo.path(), &["commit", "-qam", "add a gate"]);
    git(f.repo.path(), &["branch", "-f", "land", "main"]);
    let a = f.new_graft("a");
    std::fs::write(a.join("z.txt"), "z\n").unwrap();
    let o = f
        .cmd()
        .args(["integrate", "a", "--onto", "land"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("not approved"));
}

#[test]
fn rebase_moves_a_live_graft_onto_the_new_head() {
    let f = Fixture::new("", &[("one.txt", "1\n"), ("two.txt", "2\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("one.txt"), "one\n").unwrap();
    std::os::unix::fs::symlink("one.txt", a.join("one-link")).unwrap();
    std::fs::write(b.join("two.txt"), "two\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let rebased = f.ok(&["rebase", "b", "--onto", "land"]);
    assert!(rebased.contains("Rebased graft b onto land"), "{rebased}");
    assert_eq!(std::fs::read_to_string(b.join("one.txt")).unwrap(), "one\n");
    assert_eq!(std::fs::read_to_string(b.join("two.txt")).unwrap(), "two\n");
    assert_eq!(
        std::fs::read_link(b.join("one-link")).unwrap(),
        PathBuf::from("one.txt")
    );
    // b's own change is all that differs from its new base.
    assert_eq!(crate::porcelain(&b), " M two.txt\n");
    let status = f.ok(&["status", "b"]);
    assert!(
        status.contains("two.txt") && !status.contains("one.txt"),
        "{status}"
    );
    assert!(
        f.ok(&["rebase", "b", "--onto", "land"])
            .contains("already based")
    );
}

#[test]
fn symlinks_land_as_symlinks() {
    let f = Fixture::new("", &[("target.txt", "t\n")]);
    let a = f.new_graft("a");
    std::os::unix::fs::symlink("target.txt", a.join("link")).unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let tree = out(f.repo.path(), &["ls-tree", "land", "link"]);
    assert!(tree.starts_with("120000 "), "not a symlink in git: {tree}");
    assert_eq!(
        out(f.repo.path(), &["cat-file", "-p", "land:link"]),
        "target.txt"
    );
}

/// `mode = "push"` pushes graft/<name> to the remote and opens a pull
/// request with `gh`. Offline: the remote is a local bare repository and
/// `gh` a stand-in script that records its arguments.
#[test]
fn push_mode_pushes_a_branch_and_opens_a_pull_request() {
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "-q", "--bare"]);
    let toml = format!(
        "[integrate]\nmode = \"push\"\nremote = \"{}\"\npr = true\n",
        remote.path().display()
    );
    let f = Fixture::new(&toml, &[("p.txt", "p\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("p.txt"), "pushed\n").unwrap();
    let bin = tempfile::tempdir().unwrap();
    let args_file = bin.path().join("gh-args");
    std::fs::write(
        bin.path().join("gh"),
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\necho https://example.invalid/pull/1\n",
            args_file.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(
        bin.path().join("gh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let path = format!(
        "{}:{}",
        bin.path().display(),
        std::env::var("PATH").unwrap()
    );
    let before = f.rev("land");
    let o = f
        .cmd()
        .env("PATH", path)
        .args(["integrate", "a", "--onto", "land", "-m", "feat: push p"])
        .output()
        .unwrap();
    assert!(
        o.status.success(),
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert_eq!(f.rev("land"), before, "push mode moved the target");
    assert_eq!(out(remote.path(), &["show", "graft/a:p.txt"]), "pushed\n");
    let gh = std::fs::read_to_string(&args_file).unwrap();
    assert!(
        gh.starts_with("pr\ncreate\n--head\ngraft/a\n--base\nland\n--title\nfeat: push p\n"),
        "{gh}"
    );
    assert!(
        f.ok(&["queue", "--verbose"])
            .contains("opened https://example.invalid/pull/1")
    );
}

const LAYER: &str = "[[layer]]\npath = \"deps\"\ninputs = [\"deps.lock\"]\nbuild = 'mkdir deps && cat deps.lock > deps/lock'\n";

/// How many times `graft integrate` ran each `graft::timing` step.
fn steps(stderr: &[u8], step: &str) -> usize {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|l| l.contains(" timing ") && l.contains(&format!("step=\"{step}\"")))
        .count()
}

impl Fixture {
    /// `graft integrate` with step timings on; stdout and stderr.
    fn integrate_timed(&self, args: &[&str]) -> (String, Vec<u8>) {
        let o = self
            .cmd()
            .arg("integrate")
            .args(args)
            .env("GRAFT_LOG", "graft::timing=debug")
            .env("NO_COLOR", "1")
            .output()
            .unwrap();
        assert!(
            o.status.success(),
            "graft integrate {args:?}: {}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        (String::from_utf8(o.stdout).unwrap(), o.stderr)
    }

    /// Scratch homes left under `roots/*/tmp/` (ADR 0053).
    fn scratch_homes(&self) -> usize {
        let roots = self.home.path().join("roots");
        std::fs::read_dir(roots)
            .unwrap()
            .flatten()
            .filter_map(|r| std::fs::read_dir(r.path().join("tmp")).ok())
            .flat_map(std::iter::Iterator::flatten)
            .filter(|e| e.file_name().to_string_lossy().starts_with("scratch-"))
            .count()
    }

    fn scratch_dirs(&self) -> usize {
        let roots = self.home.path().join("roots");
        std::fs::read_dir(roots)
            .unwrap()
            .flatten()
            .filter_map(|r| std::fs::read_dir(r.path().join("integrate")).ok())
            .flat_map(std::iter::Iterator::flatten)
            .count()
    }
}

/// With no resolver or test gate, nothing runs in the scratch checkout:
/// no layers are cloned into it, and one checkout serves the whole queue
/// run (ADR 0021). The landed history is the same as with fresh ones.
#[test]
fn ungated_queue_runs_share_one_scratch_and_skip_layers() {
    let f = Fixture::new(
        LAYER,
        &[
            ("deps.lock", "v1\n"),
            (".gitignore", "deps/\n"),
            ("src/a.txt", "a\n"),
            ("src/b.txt", "b\n"),
            ("src/c.txt", "c\n"),
        ],
    );
    let names = ["a", "b", "c"];
    for n in names {
        let p = f.new_graft(n);
        assert!(p.join("deps/lock").is_file(), "graft {n} has its layer");
        std::fs::write(p.join(format!("src/{n}.txt")), format!("{n} changed\n")).unwrap();
        std::fs::write(p.join(format!("src/{n}-new.txt")), "new\n").unwrap();
    }
    let (report, stderr) = f.integrate_timed(&["a", "b", "c", "--onto", "land"]);
    for n in names {
        assert!(report.contains(&format!("landed   {n} → land")), "{report}");
        assert_eq!(
            out(f.repo.path(), &["show", &format!("land:src/{n}.txt")]),
            format!("{n} changed\n")
        );
        assert_eq!(
            out(f.repo.path(), &["show", &format!("land:src/{n}-new.txt")]),
            "new\n"
        );
    }
    // Three commits in order, each on top of the previous one.
    let log = out(f.repo.path(), &["log", "--format=%s", "land", "-3"]);
    assert_eq!(
        log,
        "chore: integrate graft c\nchore: integrate graft b\nchore: integrate graft a\n"
    );
    // The layer never reached a commit.
    assert_eq!(
        out(
            f.repo.path(),
            &["ls-tree", "-r", "--name-only", "land", "deps"]
        ),
        ""
    );
    // One checkout for the whole queue run, kept at the end for the next
    // landing (ADR 0063): each request starts where the last one landed, so
    // the checkout is never rebuilt or reset.
    assert_eq!(steps(&stderr, "integrate: check out scratch tree"), 1);
    assert_eq!(steps(&stderr, "integrate: reset scratch tree"), 0);
    assert_eq!(steps(&stderr, "integrate: link layers"), 0);
    assert_eq!(f.scratch_dirs(), 1, "the landing bay is the only checkout");
    assert!(
        report.contains(
            "note: no test gate configured; grafts land untested (set [integrate] test in graft.toml)"
        ),
        "{report}"
    );
    f.assert_root_clean();
}

/// A test gate still gets the layers, and nothing one gate run leaves
/// behind is seen by the next: the landing bay is cleaned between requests
/// (ADR 0063) instead of being thrown away and checked out again.
#[test]
fn gated_requests_get_layers_and_a_clean_scratch_each() {
    // Fails if the layer is missing or a previous gate run's file is there.
    let check = "#!/bin/sh\ntest -f deps/lock && test ! -e .gate-ran && touch .gate-ran\n";
    let f = Fixture::new(
        &format!("{LAYER}{GATE}"),
        &[
            ("check.sh", check),
            ("deps.lock", "v1\n"),
            (".gitignore", "deps/\n.gate-ran\n"),
            ("src/a.txt", "a\n"),
            ("src/b.txt", "b\n"),
        ],
    );
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    std::fs::write(a.join("src/a.txt"), "a changed\n").unwrap();
    std::fs::write(b.join("src/b.txt"), "b changed\n").unwrap();
    let (report, stderr) = f.integrate_timed(&["a", "b", "--onto", "land"]);
    assert!(
        report.contains("landed   a → land") && report.contains("landed   b → land"),
        "{report}"
    );
    assert!(!report.contains("no test gate"), "{report}");
    assert_eq!(steps(&stderr, "integrate: check out scratch tree"), 1);
    // The gate ran, so the second request cleans what it left behind instead
    // of resetting the whole checkout; the gate above is what proves it.
    assert_eq!(steps(&stderr, "integrate: reset scratch tree"), 0);
    assert_eq!(steps(&stderr, "integrate: clean scratch leftovers"), 1);
    assert_eq!(steps(&stderr, "integrate: link layers"), 2);
    assert_eq!(f.scratch_dirs(), 1, "the landing bay is the only checkout");
    f.assert_root_clean();
}

/// A landing that follows another into the same Root reuses the bay the
/// first one left at the head it landed: the checkout is not rebuilt or
/// reset, and what the last gate left behind is cleaned before the next one
/// runs.
#[test]
fn a_later_landing_reuses_the_bay_the_last_one_landed() {
    let check = "#!/bin/sh\ntest -f src/a.txt && test ! -e .gate-ran && touch .gate-ran\n";
    let f = Fixture::new(
        GATE,
        &[
            ("check.sh", check),
            (".gitignore", ".gate-ran\n"),
            ("src/a.txt", "a\n"),
            ("src/b.txt", "b\n"),
        ],
    );
    let a = f.new_graft("a");
    std::fs::write(a.join("src/a.txt"), "a changed\n").unwrap();
    let (first, stderr) = f.integrate_timed(&["a", "--onto", "main", "--update-checkout"]);
    assert!(first.contains("landed   a → main"), "{first}");
    assert_eq!(steps(&stderr, "integrate: check out scratch tree"), 1);

    let b = f.new_graft("b");
    std::fs::write(b.join("src/b.txt"), "b changed\n").unwrap();
    let (second, stderr) = f.integrate_timed(&["b", "--onto", "main", "--update-checkout"]);
    assert!(second.contains("landed   b → main"), "{second}");
    // The gate above fails if the first run's `.gate-ran` is still there.
    assert_eq!(
        steps(&stderr, "integrate: check out scratch tree"),
        0,
        "the bay the last landing left at the head was rebuilt"
    );
    assert_eq!(
        steps(&stderr, "integrate: reset scratch tree"),
        0,
        "the bay the last landing left at the head was reset"
    );
    assert_eq!(steps(&stderr, "integrate: clean scratch leftovers"), 1);
    assert_eq!(f.scratch_dirs(), 1, "the landing bay is the only checkout");
    f.assert_root_clean();
}

/// A dry run with no gate says so and names the setting.
#[test]
fn a_dry_run_without_a_gate_points_at_the_setting() {
    let f = Fixture::new("", &[("src/a.txt", "a\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("src/a.txt"), "a changed\n").unwrap();
    let before = f.rev("land");
    let report = f.ok(&["integrate", "a", "--onto", "land", "--dry-run"]);
    assert!(report.contains("checked  a → land"), "{report}");
    assert!(
        report.contains(
            "note: no test gate configured; grafts land untested (set [integrate] test in graft.toml)"
        ),
        "{report}"
    );
    assert_eq!(f.rev("land"), before);
    // The landing bay it used stays for the next landing (ADR 0063).
    assert_eq!(f.scratch_dirs(), 1);
}

/// Integrate flags live grafts that overlap the ones it lands (Radar),
/// before landing, without blocking: a warning, and `radar` in the JSON.
#[test]
fn integrate_flags_overlapping_live_grafts() {
    let fx = Fixture::new("", &[("x.txt", "x\n"), ("y.txt", "y\n")]);
    let ga = fx.new_graft("a");
    let gb = fx.new_graft("b");
    let gc = fx.new_graft("c");
    std::fs::write(ga.join("x.txt"), "x from a\n").unwrap();
    std::fs::write(gb.join("x.txt"), "x from b\n").unwrap();
    std::fs::write(gc.join("y.txt"), "y from c\n").unwrap();

    let out = fx
        .cmd()
        .args(["integrate", "a", "--onto", "land", "--dry-run", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("radar: a and b overlap at path level in x.txt"),
        "{stderr}"
    );
    assert!(!stderr.contains(" c "), "c does not overlap: {stderr}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(
        json["radar"][0]["grafts"],
        serde_json::json!(["a", "b"]),
        "{json}"
    );
    assert_eq!(json["radar"].as_array().unwrap().len(), 1, "{json}");

    // A graft nothing overlaps lands with no radar note.
    let out = fx
        .cmd()
        .args(["integrate", "c", "--onto", "land", "--json"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!String::from_utf8_lossy(&out.stderr).contains("radar:"));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["radar"], serde_json::json!([]), "{json}");
}

#[test]
fn a_deletion_in_the_graft_loses_to_a_change_in_root() {
    let f = Fixture::new("", &[("f.txt", "base\n")]);
    let deleter = f.new_graft("deleter");
    std::fs::remove_file(deleter.join("f.txt")).unwrap();
    let changer = f.new_graft("changer");
    std::fs::write(changer.join("f.txt"), "root changed\n").unwrap();
    f.ok(&["integrate", "changer", "--onto", "land"]);
    let report = f.ok(&["integrate", "deleter", "--onto", "land"]);
    assert!(
        report.contains("kept f.txt: deleted in the graft, changed in Root"),
        "{report}"
    );
    assert!(
        report.contains("a change wins over a deletion"),
        "the rule is stated: {report}"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "land:f.txt"]),
        "root changed\n"
    );
    let queue = f.ok(&["queue", "--verbose"]);
    assert!(
        queue.contains("kept f.txt: deleted in the graft, changed in Root"),
        "{queue}"
    );
    f.assert_root_clean();
}

#[test]
fn a_change_in_the_graft_survives_a_deletion_in_root() {
    let f = Fixture::new("", &[("f.txt", "base\n")]);
    let changer = f.new_graft("changer");
    std::fs::write(changer.join("f.txt"), "graft changed\n").unwrap();
    let deleter = f.new_graft("deleter");
    std::fs::remove_file(deleter.join("f.txt")).unwrap();
    f.ok(&["integrate", "deleter", "--onto", "land"]);
    let report = f.ok(&["integrate", "changer", "--onto", "land"]);
    assert!(
        report.contains("kept f.txt: deleted in Root, changed in the graft"),
        "{report}"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "land:f.txt"]),
        "graft changed\n"
    );
    f.assert_root_clean();
}

/// Deletes only the script, leaving its sidecar: the landing must not leave
/// `game/foo.gd.uid` pointing at a file that is gone.
#[test]
fn a_landed_deletion_drops_the_sidecars_it_leaves_behind() {
    for committed in [false, true] {
        let f = Fixture::new(
            "",
            &[
                ("game/foo.gd", "extends Node\n"),
                ("game/foo.gd.uid", "uid://abc\n"),
                ("game/bar.gd", "extends Node\n"),
            ],
        );
        let editor = f.new_graft("editor");
        std::fs::remove_file(editor.join("game/foo.gd")).unwrap();
        if committed {
            git(&editor, &["rm", "-q", "--cached", "game/foo.gd"]);
            git(&editor, &["add", "-A"]);
            git(&editor, &["commit", "-qm", "chore: drop foo.gd"]);
        }
        let report = f.ok(&["integrate", "editor", "--onto", "land"]);
        assert!(
            report.contains("sidecar dropped with game/foo.gd: game/foo.gd.uid"),
            "{report}"
        );
        let tree = out(f.repo.path(), &["ls-tree", "-r", "--name-only", "land"]);
        assert!(!tree.contains("foo.gd"), "{tree}");
        assert!(tree.contains("game/bar.gd\n"), "{tree}");
        f.assert_root_clean();
    }
}

#[test]
fn sidecars_report_keeps_them_and_names_the_setting() {
    let f = Fixture::new(
        "[integrate]\nsidecars = \"report\"\n",
        &[
            ("game/foo.gd", "extends Node\n"),
            ("game/foo.gd.uid", "uid://abc\n"),
        ],
    );
    let editor = f.new_graft("editor");
    std::fs::remove_file(editor.join("game/foo.gd")).unwrap();
    let report = f.ok(&["integrate", "editor", "--onto", "land"]);
    assert!(
        report.contains("sidecar left behind by game/foo.gd: game/foo.gd.uid"),
        "{report}"
    );
    let tree = out(f.repo.path(), &["ls-tree", "-r", "--name-only", "land"]);
    assert!(tree.contains("game/foo.gd.uid\n"), "{tree}");
}

#[test]
fn a_sidecar_the_graft_changed_stays() {
    let f = Fixture::new(
        "",
        &[
            ("game/foo.gd", "extends Node\n"),
            ("game/foo.gd.uid", "uid://abc\n"),
        ],
    );
    let editor = f.new_graft("editor");
    std::fs::remove_file(editor.join("game/foo.gd")).unwrap();
    std::fs::write(editor.join("game/foo.gd.uid"), "uid://kept\n").unwrap();
    f.ok(&["integrate", "editor", "--onto", "land"]);
    assert_eq!(
        out(f.repo.path(), &["show", "land:game/foo.gd.uid"]),
        "uid://kept\n"
    );
}

/// The rows `graft queue` prints, as (state, graft) pairs.
fn queue_rows(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            words.next()?.parse::<u64>().ok()?;
            let state = words.next()?.to_owned();
            let graft = words.next()?.to_owned();
            Some((state, graft))
        })
        .collect()
}

/// Field report (Andre, 2026-12-15): `graft integrate --update-checkout`
/// refused while Root had any uncommitted file, even one no other thread
/// had touched. Root's edits outside the files being landed are allowed
/// with `--allow-dirty`, and are left exactly as they were.
#[test]
fn allow_dirty_lands_when_root_changes_are_outside_the_landed_files() {
    let f = Fixture::new("", &[("x.txt", "x\n"), ("sibling.txt", "sibling\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("x.txt"), "graft x\n").unwrap();
    std::fs::write(
        f.repo.path().join("sibling.txt"),
        "uncommitted work from another thread\n",
    )
    .unwrap();
    let before = f.rev("main");

    // Without the flag the refusal names the file and says how to proceed.
    let o = f
        .cmd()
        .args([
            "integrate",
            "a",
            "--onto",
            "main",
            "--update-checkout",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(json["results"][0]["code"], "root_not_clean", "{json}");
    let output = json["results"][0]["output"].as_str().unwrap();
    assert!(output.contains("sibling.txt"), "{output}");
    assert!(output.contains("--allow-dirty"), "{output}");
    assert_eq!(f.rev("main"), before);

    f.ok(&[
        "integrate",
        "a",
        "--onto",
        "main",
        "--update-checkout",
        "--allow-dirty",
    ]);
    assert_eq!(
        std::fs::read_to_string(f.repo.path().join("x.txt")).unwrap(),
        "graft x\n"
    );
    assert_eq!(
        std::fs::read_to_string(f.repo.path().join("sibling.txt")).unwrap(),
        "uncommitted work from another thread\n",
        "Root's own edit was discarded or overwritten"
    );
    assert_eq!(crate::porcelain(f.repo.path()), " M sibling.txt\n");
    assert_eq!(out(f.repo.path(), &["show", "main:x.txt"]), "graft x\n");
}

/// `--allow-dirty` never overwrites Root's uncommitted work: a path the
/// integration lands is refused, named, and nothing moves.
#[test]
fn allow_dirty_refuses_changes_that_overlap_the_landing() {
    let f = Fixture::new("", &[("x.txt", "x\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("x.txt"), "graft x\n").unwrap();
    std::fs::write(f.repo.path().join("x.txt"), "local edit\n").unwrap();
    let before = f.rev("main");
    for extra in [&[][..], &["--dry-run"][..]] {
        let mut args = vec![
            "integrate",
            "a",
            "--onto",
            "main",
            "--update-checkout",
            "--allow-dirty",
            "--json",
        ];
        args.extend_from_slice(extra);
        let o = f.cmd().args(&args).output().unwrap();
        assert!(!o.status.success(), "a dry run mispredicted the refusal");
        let json: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
        assert_eq!(json["results"][0]["code"], "root_dirty_overlap", "{json}");
        let output = json["results"][0]["output"].as_str().unwrap();
        assert!(output.contains("  x.txt"), "{output}");
        assert!(output.contains("without overwriting them"), "{output}");
        assert_eq!(f.rev("main"), before);
        assert_eq!(
            std::fs::read_to_string(f.repo.path().join("x.txt")).unwrap(),
            "local edit\n"
        );
    }
}

/// An untracked file Root holds where the integration adds one: the
/// fast-forward would overwrite it, so even `--allow-dirty` refuses.
#[test]
fn allow_dirty_refuses_an_untracked_file_the_landing_would_overwrite() {
    let f = Fixture::new("", &[("x.txt", "x\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("added.txt"), "from the graft\n").unwrap();
    std::fs::write(
        f.repo.path().join("added.txt"),
        "someone's untracked work\n",
    )
    .unwrap();
    let before = f.rev("main");
    let o = f
        .cmd()
        .args([
            "integrate",
            "a",
            "--onto",
            "main",
            "--update-checkout",
            "--allow-dirty",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(!o.status.success());
    let json: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(json["results"][0]["code"], "root_dirty_overlap", "{json}");
    assert!(
        json["results"][0]["output"]
            .as_str()
            .unwrap()
            .contains("added.txt"),
        "{json}"
    );
    assert_eq!(f.rev("main"), before);
    assert_eq!(
        std::fs::read_to_string(f.repo.path().join("added.txt")).unwrap(),
        "someone's untracked work\n"
    );
}

#[test]
fn rebasing_drops_the_sidecars_of_the_files_it_deletes() {
    let f = Fixture::new(
        "",
        &[
            ("game/bar.gd", "extends Node\n"),
            ("game/bar.gd.uid", "uid://def\n"),
            ("f.txt", "base\n"),
        ],
    );
    let worker = f.new_graft("worker");
    std::fs::remove_file(worker.join("game/bar.gd")).unwrap();
    let other = f.new_graft("other");
    std::fs::write(other.join("f.txt"), "landed\n").unwrap();
    f.ok(&["integrate", "other", "--onto", "land"]);
    let report = f.ok(&["rebase", "worker", "--onto", "land"]);
    assert!(
        report.contains("sidecar dropped with game/bar.gd: game/bar.gd.uid"),
        "{report}"
    );
    assert!(
        !worker.join("game/bar.gd.uid").exists(),
        "the graft still has the stale sidecar"
    );
    let status = f.ok(&["status", "worker"]);
    assert!(status.contains("D game/bar.gd.uid"), "{status}");
}

#[test]
fn a_rebase_keeps_the_file_a_graft_deleted_but_root_changed() {
    let f = Fixture::new("", &[("f.txt", "base\n")]);
    let worker = f.new_graft("worker");
    std::fs::remove_file(worker.join("f.txt")).unwrap();
    let other = f.new_graft("other");
    std::fs::write(other.join("f.txt"), "root changed\n").unwrap();
    f.ok(&["integrate", "other", "--onto", "land"]);
    let report = f.ok(&["rebase", "worker", "--onto", "land"]);
    assert!(
        report.contains("Kept (a change wins over a deletion):"),
        "{report}"
    );
    assert_eq!(
        std::fs::read_to_string(worker.join("f.txt")).unwrap(),
        "root changed\n"
    );
}

#[test]
fn allow_dirty_needs_update_checkout() {
    let f = Fixture::new("", &[("x.txt", "x\n")]);
    let _ = f.new_graft("a");
    f.cmd()
        .args(["integrate", "a", "--onto", "main", "--allow-dirty"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("--update-checkout"));
}

/// Field report (Andre, 2026-12-15): dead conflict requests accumulated in
/// the queue with no way to remove them. `graft queue --prune` lists the
/// requests that can never run again, then removes them, and keeps every
/// request that still can.
#[test]
fn queue_prune_removes_only_requests_that_cannot_run() {
    let f = Fixture::new(GATE, &[("check.sh", CHECK), ("src/a.txt", "a\n")]);
    let a = f.new_graft("a");
    let b = f.new_graft("b");
    let c = f.new_graft("c");
    std::fs::write(a.join("src/a.txt"), "a changed\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    // Two grafts stopped by the gate stay live: their requests can still run.
    for g in [&b, &c] {
        std::fs::write(g.join("broken"), "oops\n").unwrap();
        f.cmd()
            .args([
                "integrate",
                g.file_name().unwrap().to_str().unwrap(),
                "--onto",
                "land",
            ])
            .assert()
            .failure();
    }
    let rows = queue_rows(&f.ok(&["queue"]));
    assert_eq!(rows.len(), 3, "{rows:?}");
    assert_eq!(rows[0].0, "landed", "{rows:?}");

    // Nothing is dead yet, so --prune leaves the queue alone.
    let nothing = f.ok(&["queue", "--prune"]);
    assert!(nothing.contains("Nothing to prune"), "{nothing}");
    assert_eq!(queue_rows(&f.ok(&["queue"])).len(), 3);

    // Once c is pruned, its request can never run: only that one goes.
    f.ok(&["prune", "c", "--force"]);
    let dry = f.ok(&["queue", "--prune", "--dry-run"]);
    assert!(dry.contains("would remove 1 request"), "{dry}");
    assert!(dry.contains("its graft no longer exists"), "{dry}");
    assert_eq!(
        queue_rows(&f.ok(&["queue"])).len(),
        3,
        "a dry run removed a request"
    );
    let removed = f.ok(&["queue", "--prune"]);
    assert!(removed.contains("removed 1 request"), "{removed}");
    assert!(
        removed.contains("2 requests left in the queue"),
        "{removed}"
    );
    let rows = queue_rows(&f.ok(&["queue"]));
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert!(rows.iter().all(|(_, g)| g != "c"), "{rows:?}");
    assert_eq!(rows[0].0, "landed", "{rows:?}");
    assert_eq!(rows[1].0, "failed", "{rows:?}");

    // --all clears the landed history too, and only when asked.
    let dry = f.ok(&["queue", "--prune", "--all", "--dry-run"]);
    assert!(dry.contains("would remove 2 requests"), "{dry}");
    assert_eq!(queue_rows(&f.ok(&["queue"])).len(), 2);
    let cleared = f.ok(&["queue", "--prune", "--all"]);
    assert!(cleared.contains("removed 2 requests"), "{cleared}");
    assert_eq!(
        f.ok(&["queue"]),
        "The integrate queue is empty.\n",
        "the queue still has requests"
    );
}
/// A landed graft reopens, takes a fix, and lands it as a new commit on top
/// of what already landed (ADR 0052).
#[test]
fn reopen_lands_a_fix_round_as_new_commits() {
    let f = Fixture::new("", &[("a.txt", "a\n")]);
    let dir = f.new_graft("fix");
    std::fs::write(dir.join("a.txt"), "a\nfirst\n").unwrap();
    f.ok(&["integrate", "fix", "--onto", "land"]);
    let landed = f.rev("land");
    assert_eq!(out(f.repo.path(), &["show", "land:a.txt"]), "a\nfirst\n");

    let report = f.ok(&["reopen", "fix"]);
    assert!(
        report.contains("only what changed after landing"),
        "{report}"
    );
    assert!(
        report.contains("nothing changed since it landed"),
        "{report}"
    );
    assert!(f.ok(&["ls"]).contains("live"), "reopen left it integrated");

    std::fs::write(dir.join("a.txt"), "a\nfirst\nsecond\n").unwrap();
    assert!(
        f.ok(&["status", "fix"]).contains("M a.txt"),
        "the fix is its delta"
    );
    f.ok(&["integrate", "fix", "--onto", "land"]);

    assert_eq!(
        out(f.repo.path(), &["show", "land:a.txt"]),
        "a\nfirst\nsecond\n"
    );
    assert_eq!(
        out(f.repo.path(), &["rev-parse", "land~1"]).trim(),
        landed,
        "the fix landed on top of the first landing"
    );
    assert_eq!(
        out(
            f.repo.path(),
            &["rev-list", "--count", &format!("{landed}..land")]
        )
        .trim(),
        "1"
    );
    f.assert_root_clean();
}

/// A landed graft keeps its mount and still looks like a checkout, but
/// nothing done there is integrated again. `graft path` refuses it (so
/// `cd "$(graft path NAME)"` cannot drop an agent into stale code),
/// `graft status` reports where it landed instead of describing a live
/// workspace, and `graft reopen` is named as the way on (GRAF-26, ADR 0057).
#[test]
fn a_landed_graft_is_refused_by_path_and_reported_as_landed() {
    let f = Fixture::new("", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let dir = f.new_graft("sword-grip");
    std::fs::write(dir.join("a.txt"), "a\nsharp\n").unwrap();
    f.ok(&["integrate", "sword-grip", "--onto", "land"]);
    let landed = f.rev("land");

    // Nothing on stdout and a non-zero exit, so the trap cannot be cd'd
    // into silently; the error says where it landed and how to continue.
    for args in [
        vec!["path", "sword-grip"],
        vec!["path", "sword-grip", "--json"],
    ] {
        let refused = f.cmd().args(&args).output().unwrap();
        assert!(!refused.status.success(), "graft {args:?} succeeded");
        assert_eq!(String::from_utf8_lossy(&refused.stdout), "");
        let stderr = String::from_utf8_lossy(&refused.stderr);
        assert!(stderr.contains("has landed"), "{stderr}");
        assert!(stderr.contains("only live grafts can"), "{stderr}");
        assert!(stderr.contains("`graft reopen sword-grip`"), "{stderr}");
    }

    // status says landed, where it landed and what it landed, and never
    // presents the stale tree as a live workspace.
    let status = f.ok(&["status", "sword-grip"]);
    assert!(
        status.contains(&format!("landed into land at {}", &landed[..7])),
        "{status}"
    );
    assert!(status.contains("it is not live"), "{status}");
    assert!(status.contains("`graft reopen sword-grip`"), "{status}");
    assert!(status.contains("what it landed: 1 file"), "{status}");
    assert!(status.contains("M a.txt"), "{status}");
    assert!(!status.contains("working tree clean"), "{status}");

    // The same fact in JSON, with the state word `graft ls --json` uses.
    let v: serde_json::Value =
        serde_json::from_str(&f.ok(&["status", "sword-grip", "--json"])).unwrap();
    let g = &v["grafts"][0];
    assert_eq!(g["state"], "integrated");
    assert_eq!(g["landed"]["target"], "land");
    assert_eq!(g["landed"]["commit"], landed);

    // Running commands there is refused too, and points the same way.
    let ran = f
        .cmd()
        .args(["run", "sword-grip", "--", "true"])
        .output()
        .unwrap();
    assert!(!ran.status.success());
    assert!(
        String::from_utf8_lossy(&ran.stderr).contains("`graft reopen sword-grip`"),
        "{}",
        String::from_utf8_lossy(&ran.stderr)
    );
    let executed = f
        .cmd()
        .args(["exec", "sword-grip", "--", "true"])
        .output()
        .unwrap();
    assert!(!executed.status.success());
    assert!(
        String::from_utf8_lossy(&executed.stderr).contains("`graft reopen sword-grip`"),
        "{}",
        String::from_utf8_lossy(&executed.stderr)
    );

    // Reopen is the supported way back: the path is handed out again.
    f.ok(&["reopen", "sword-grip"]);
    assert_eq!(f.ok(&["path", "sword-grip"]).trim(), dir.to_str().unwrap());
    assert!(f.ok(&["status", "sword-grip"]).contains("(live)"));
}

/// Reopening after another graft landed brings the graft forward, so its
/// next delta does not revert the other graft's work.
#[test]
fn reopen_does_not_revert_what_landed_meanwhile() {
    let f = Fixture::new("", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("a.txt"), "a\nfrom a\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let b = f.new_graft("b");
    std::fs::write(b.join("b.txt"), "b\nfrom b\n").unwrap();
    f.ok(&["integrate", "b", "--onto", "land"]);

    let report = f.ok(&["reopen", "a"]);
    assert!(report.contains("its landed commit"), "{report}");
    let diff = f.ok(&["diff", "a"]);
    assert!(!diff.contains("b.txt"), "reopen would revert b.txt: {diff}");
    assert_eq!(out(f.repo.path(), &["show", "land:b.txt"]), "b\nfrom b\n");

    std::fs::write(a.join("a.txt"), "a\nfrom a\nfixed\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    assert_eq!(
        out(f.repo.path(), &["show", "land:a.txt"]),
        "a\nfrom a\nfixed\n"
    );
    assert_eq!(out(f.repo.path(), &["show", "land:b.txt"]), "b\nfrom b\n");
    f.assert_root_clean();
}

/// A graft that landed on a branch of its own keeps its whole range: the
/// target never had it, so reopening must not pretend it did.
#[test]
fn reopen_keeps_the_range_of_a_graft_that_landed_on_its_own_branch() {
    let f = Fixture::new("[integrate]\nmode = \"branch\"\n", &[("a.txt", "a\n")]);
    let before = f.rev("land");
    let a = f.new_graft("a");
    std::fs::write(a.join("a.txt"), "a\nfrom a\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    assert_eq!(f.rev("land"), before, "branch mode moved the target");
    assert_eq!(
        out(f.repo.path(), &["show", "graft/a:a.txt"]),
        "a\nfrom a\n"
    );

    let report = f.ok(&["reopen", "a"]);
    assert!(
        report.contains("it landed on a branch of its own"),
        "{report}"
    );
    assert_eq!(
        out(f.repo.path(), &["show", "land:a.txt"]),
        "a\n",
        "the target never got the change"
    );
    std::fs::write(a.join("a.txt"), "a\nfrom a\nfixed\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    assert_eq!(
        out(f.repo.path(), &["show", "graft/a:a.txt"]),
        "a\nfrom a\nfixed\n"
    );
}

/// Reopening a graft that is not integrated says what state it is in.
#[test]
fn reopen_refuses_grafts_that_did_not_land() {
    let f = Fixture::new("", &[("a.txt", "a\n")]);
    f.new_graft("live");
    let err = f.cmd().args(["reopen", "live"]).output().unwrap();
    assert!(!err.status.success());
    assert!(
        String::from_utf8_lossy(&err.stderr).contains("already live"),
        "{}",
        String::from_utf8_lossy(&err.stderr)
    );
    let err = f.cmd().args(["reopen", "missing"]).output().unwrap();
    assert!(!err.status.success());
    assert!(
        String::from_utf8_lossy(&err.stderr).contains("no graft named missing"),
        "{}",
        String::from_utf8_lossy(&err.stderr)
    );
}

/// A landed graft keeps its stale working tree, so an agent that keeps
/// writing there leaves work that is in no commit. Prune names it and
/// refuses, and `--discard` is the explicit way to throw it away (GRAF-29,
/// ADR 0060).
#[test]
fn prune_refuses_uncommitted_edits_in_a_landed_graft() {
    let f = Fixture::new("", &[("a.txt", "a\n")]);
    let dir = f.new_graft("w");
    std::fs::write(dir.join("a.txt"), "a\nlanded\n").unwrap();
    f.ok(&["integrate", "w", "--onto", "land"]);

    std::fs::write(dir.join("a.txt"), "a\nlanded\npost\n").unwrap();
    std::fs::write(dir.join("late.txt"), "late\n").unwrap();
    let err = f.fails(&["prune", "w"]);
    assert!(err.contains("has landed"), "{err}");
    assert!(
        err.contains("uncommitted changes it did not land: a.txt, late.txt"),
        "{err}"
    );
    assert!(err.contains("`graft reopen w`"), "{err}");
    assert!(err.contains("--discard"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("late.txt")).unwrap(),
        "late\n",
        "a refused prune touched the tree"
    );
    assert!(
        f.ok(&["status", "w"]).contains("(integrated)"),
        "a refused prune dropped the record"
    );

    let out = f.ok(&["prune", "w", "--discard"]);
    assert!(out.starts_with("Pruned graft w"), "{out}");
    assert!(!dir.exists());
}

/// A landed graft whose tree holds nothing beyond what landed prunes with no
/// flag, even when its landing merged into a target another graft had moved.
#[test]
fn prune_prunes_a_landed_graft_that_holds_only_what_landed() {
    let f = Fixture::new("", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let a = f.new_graft("a");
    std::fs::write(a.join("a.txt"), "a\nfrom a\n").unwrap();
    f.ok(&["integrate", "a", "--onto", "land"]);
    let b = f.new_graft("b");
    std::fs::write(b.join("b.txt"), "b\nfrom b\n").unwrap();
    f.ok(&["integrate", "b", "--onto", "land"]);

    // b landed as a merge of its own commit, which Root never took; that is
    // not lost work.
    let out = f.ok(&["prune", "b"]);
    assert!(out.starts_with("Pruned graft b"), "{out}");
    f.ok(&["prune", "a"]);
}

/// A commit made in a landed graft's stale tree is in no other branch, so
/// prune refuses it too.
#[test]
fn prune_refuses_commits_made_in_a_landed_graft() {
    let f = Fixture::new("", &[("a.txt", "a\n")]);
    let dir = f.new_graft("late");
    std::fs::write(dir.join("a.txt"), "a\nlanded\n").unwrap();
    git(&dir, &["commit", "-qam", "landed"]);
    f.ok(&["integrate", "late", "--onto", "land"]);

    std::fs::write(dir.join("a.txt"), "a\nlanded\nmore\n").unwrap();
    git(&dir, &["commit", "-qam", "after landing"]);
    let err = f.fails(&["prune", "late"]);
    assert!(err.contains("1 commit made since it landed"), "{err}");
    assert!(err.contains("--discard"), "{err}");

    f.ok(&["prune", "late", "--force"]);
    assert!(!dir.exists());
}

/// The trap after a review round: reopening a landed graft so it holds
/// uncommitted work, then pruning, must refuse until that work lands or is
/// discarded explicitly.
#[test]
fn prune_after_reopen_is_refused_until_it_lands_again() {
    let f = Fixture::new("", &[("a.txt", "a\n")]);
    let dir = f.new_graft("fix");
    std::fs::write(dir.join("a.txt"), "a\nfirst\n").unwrap();
    git(&dir, &["commit", "-qam", "first"]);
    f.ok(&["integrate", "fix", "--onto", "land"]);

    std::fs::write(dir.join("a.txt"), "a\nfirst\nreview\n").unwrap();
    f.ok(&["reopen", "fix"]);
    let err = f.fails(&["prune", "fix"]);
    assert!(err.contains("would lose") && err.contains("a.txt"), "{err}");

    // Landing it commits the edit that was still in the tree, so pruning it
    // afterwards is allowed with no flag.
    f.ok(&["integrate", "fix", "--onto", "land"]);
    let out = f.ok(&["prune", "fix"]);
    assert!(out.starts_with("Pruned graft fix"), "{out}");
}

/// `graft queue --prune` can drop the request that recorded a landing. A
/// landed graft is still judged against what it landed (its own HEAD, which
/// no landing moves), so a tree holding only that prunes and later edits are
/// still refused (GRAF-29, ADR 0060).
#[test]
fn prune_of_a_landed_graft_whose_queue_request_is_gone() {
    let f = Fixture::new("", &[("a.txt", "a\n"), ("b.txt", "b\n")]);
    let clean = f.new_graft("clean");
    std::fs::write(clean.join("a.txt"), "a\nlanded\n").unwrap();
    git(&clean, &["commit", "-qam", "landed"]);
    f.ok(&["integrate", "clean", "--onto", "land"]);
    let dirty = f.new_graft("dirty");
    std::fs::write(dirty.join("b.txt"), "b\nlanded\n").unwrap();
    git(&dirty, &["commit", "-qam", "landed"]);
    f.ok(&["integrate", "dirty", "--onto", "land"]);
    f.ok(&["queue", "--prune", "--all"]);

    f.ok(&["prune", "clean"]);

    std::fs::write(dirty.join("b.txt"), "b\nlanded\nlater\n").unwrap();
    let err = f.fails(&["prune", "dirty"]);
    assert!(err.contains("has landed") && err.contains("b.txt"), "{err}");
}

#[test]
fn integrate_reports_the_paths_the_landing_wrote() {
    let f = Fixture::new("", &[("kept.txt", "kept\n"), ("gone.txt", "gone\n")]);
    let dir = f.new_graft("edits");
    std::fs::write(dir.join("kept.txt"), "edited\n").unwrap();
    std::fs::remove_file(dir.join("gone.txt")).unwrap();
    std::fs::write(dir.join("added.txt"), "added\n").unwrap();
    let before = f.rev("land");
    let report = f.ok(&["integrate", "edits", "--onto", "land"]);
    assert!(
        report.contains("landing: 3 paths (1 added, 1 modified, 1 deleted)\n"),
        "{report}"
    );
    // The same set git names between the branch before and after.
    let after = f.rev("land");
    let mut written: Vec<(String, String)> = out(
        f.repo.path(),
        &["diff", "--name-status", "--no-renames", &before, &after],
    )
    .lines()
    .map(|line| {
        let (status, path) = line.split_once('\t').unwrap();
        (path.to_owned(), status.to_owned())
    })
    .collect();
    written.sort();
    assert_eq!(
        written,
        vec![
            ("added.txt".to_owned(), "A".to_owned()),
            ("gone.txt".to_owned(), "D".to_owned()),
            ("kept.txt".to_owned(), "M".to_owned()),
        ]
    );

    // And in the JSON, per graft.
    let dir = f.new_graft("more");
    std::fs::write(dir.join("more.txt"), "more\n").unwrap();
    let json: serde_json::Value =
        serde_json::from_str(&f.ok(&["integrate", "more", "--onto", "land", "--json"])).unwrap();
    assert_eq!(json["results"][0]["landing"]["paths"], 1, "{json}");
    assert_eq!(
        json["results"][0]["landing"]["changes"][0]["path"], "more.txt",
        "{json}"
    );
}
