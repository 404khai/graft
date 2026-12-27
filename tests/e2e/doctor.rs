use std::path::Path;

use predicates::prelude::*;

use crate::{fake_repo, git, git_repo, graft};

fn doctor_stdout(home: &Path, repo: &Path) -> String {
    let out = graft(home)
        .args(["doctor"])
        .arg(repo)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    String::from_utf8(out).unwrap()
}

fn line<'a>(stdout: &'a str, label: &str) -> &'a str {
    stdout
        .lines()
        .find(|l| l.trim_start().starts_with(label))
        .unwrap_or_else(|| panic!("no {label:?} line in:\n{stdout}"))
}

#[test]
fn reports_every_section() {
    let home = tempfile::tempdir().unwrap();
    let repo = fake_repo();
    let stdout = doctor_stdout(home.path(), repo.path());
    for label in [
        "platform",
        "repository",
        "filesystem",
        "reflink",
        "graft home",
        "same fs",
        "config",
        "fuse",
        "nfs client",
    ] {
        line(&stdout, label);
    }
    assert!(line(&stdout, "platform").contains(std::env::consts::OS));
    let top = repo.path().canonicalize().unwrap();
    assert!(line(&stdout, "repository").contains(&top.display().to_string()));
    assert!(line(&stdout, "config").contains("not present, using defaults"));
}

/// The acceptance check for reflink reporting: what doctor prints matches
/// the filesystem it runs on. CI runs this on APFS (macOS) and ext4 (Ubuntu).
#[test]
fn reflink_report_matches_the_filesystem() {
    let home = tempfile::tempdir().unwrap();
    let repo = fake_repo();
    let stdout = doctor_stdout(home.path(), repo.path());
    let fs = graft_fs::filesystem_type(repo.path()).unwrap();
    assert!(line(&stdout, "filesystem").ends_with(fs.name()), "{stdout}");

    let reflink = line(&stdout, "reflink");
    let probed = graft_fs::probe_reflink(repo.path()).unwrap();
    let expected = if probed { "supported" } else { "not supported" };
    assert!(
        reflink.contains(&format!("reflink     {expected}")),
        "{stdout}"
    );
    if let Some(known) = fs.reflink_expected() {
        assert_eq!(probed, known, "{fs}: {reflink}");
    }
}

#[test]
fn leaves_no_trace_in_the_repository_or_graft_home() {
    let home = tempfile::tempdir().unwrap();
    let not_created = home.path().join("graft");
    let repo = fake_repo();
    std::fs::write(repo.path().join("README.md"), "hi\n").unwrap();
    let stdout = doctor_stdout(&not_created, repo.path());
    assert!(line(&stdout, "graft home").contains("not created yet"));
    assert!(!not_created.exists(), "doctor must not create $GRAFT_HOME");
    let entries = |p: &Path| std::fs::read_dir(p).unwrap().count();
    assert_eq!(entries(repo.path()), 2, ".git and README.md only");
    assert_eq!(
        entries(&repo.path().join(".git")),
        0,
        "probe left files in .git"
    );
}

#[test]
fn finds_the_repository_from_a_subdirectory() {
    let home = tempfile::tempdir().unwrap();
    let repo = fake_repo();
    let sub = repo.path().join("src/nested");
    std::fs::create_dir_all(&sub).unwrap();
    let stdout = doctor_stdout(home.path(), &sub);
    let top = repo.path().canonicalize().unwrap();
    assert_eq!(
        line(&stdout, "repository"),
        format!("repository    {}", top.display())
    );
}

#[test]
fn notes_a_directory_that_is_not_a_repository() {
    let home = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let stdout = doctor_stdout(home.path(), dir.path());
    assert!(line(&stdout, "repository").contains("not a git repository"));
}

#[test]
fn fails_on_an_invalid_config() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("config.toml"), "[log]\nlevel = 3\n").unwrap();
    let repo = fake_repo();
    graft(home.path())
        .arg("doctor")
        .arg(repo.path())
        .assert()
        .failure()
        .stdout(predicate::str::contains("error: invalid config file"))
        .stdout(predicate::str::contains("line 2"));
}

#[test]
fn reports_a_loaded_config() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(
        home.path().join("config.toml"),
        "[log]\nfilter = \"info\"\n",
    )
    .unwrap();
    let repo = fake_repo();
    let stdout = doctor_stdout(home.path(), repo.path());
    assert!(line(&stdout, "config").contains("(loaded)"));
}

#[test]
fn fails_on_a_relative_graft_home() {
    let repo = fake_repo();
    graft(Path::new("relative/home"))
        .arg("doctor")
        .arg(repo.path())
        .assert()
        .failure()
        .stdout(predicate::str::contains("must be an absolute path"));
}

#[test]
fn fails_on_a_missing_path() {
    let home = tempfile::tempdir().unwrap();
    graft(home.path())
        .args(["doctor", "/definitely/not/here"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("cannot inspect"));
}

/// A graft home with a space (the macOS default) makes doctor say how to
/// quote graft paths; one without says nothing (ADR 0022).
#[test]
fn warns_when_graft_paths_contain_a_space() {
    let base = tempfile::tempdir().unwrap();
    let repo = fake_repo();
    let spaced = base.path().join("Application Support").join("graft");
    let stdout = doctor_stdout(&spaced, repo.path());
    assert!(
        line(&stdout, "spaces").contains("cd \"$(graft path NAME)\""),
        "{stdout}"
    );
    let plain = doctor_stdout(&base.path().join("graft"), repo.path());
    assert!(!plain.contains("spaces"), "{plain}");
}

#[test]
fn json_has_the_same_findings() {
    let home = tempfile::tempdir().unwrap();
    let repo = fake_repo();
    let out = graft(home.path())
        .args(["doctor", "--json"])
        .arg(repo.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["healthy"], true);
    assert_eq!(v["version"], env!("CARGO_PKG_VERSION"));
    for key in [
        "platform",
        "repository",
        "reflink",
        "graft_home",
        "fuse",
        "sandbox",
    ] {
        assert!(v[key].is_string(), "{key} missing from {v}");
    }
}

/// The bug-report bundle: findings, Roots, graftd's log and crash files,
/// with secret-looking values redacted.
#[test]
fn report_bundles_diagnostics_and_redacts_secrets() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    graft(home.path())
        .arg("init")
        .current_dir(repo.path())
        .assert()
        .success();
    std::fs::write(
        home.path().join("config.toml"),
        "[log]\nfilter = \"warn\"\n",
    )
    .unwrap();
    // Placeholders made at run time, so no credential-looking literal
    // sits in the source for secret scanners to flag.
    let fake = |n: u32| format!("placeholder{n}x{}", std::process::id());
    let (log_value, crash_value, env_value) = (fake(1), fake(2), fake(3));
    let run = home.path().join("run");
    std::fs::create_dir_all(&run).unwrap();
    std::fs::write(
        run.join("graftd.log"),
        format!("old\nmounted ok\nAPI_TOKEN={log_value} next\n"),
    )
    .unwrap();
    graft_core::crash::write_crash(
        &graft_core::crash::crash_dir(&graft_core::GraftHome::from_path(home.path()).unwrap()),
        "graftd",
        "0.0.0",
        &format!("boom with password={crash_value}"),
        "x.rs:1",
        "bt",
    )
    .unwrap();

    let out = graft(home.path())
        .args(["doctor", "--json", "--report"])
        .current_dir(repo.path())
        .env("GRAFT_SECRET_KEY", &env_value)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: serde_json::Value = serde_json::from_slice(&out).unwrap();
    let path = std::path::PathBuf::from(v["report"].as_str().unwrap());
    assert!(path.starts_with(home.path().join("reports")), "{path:?}");
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "report must be private: {mode:o}");
    }
    let text = std::fs::read_to_string(&path).unwrap();
    for secret in [&log_value, &crash_value, &env_value] {
        assert!(!text.contains(secret), "{secret} leaked into the report");
    }
    let b: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(b["bundle_version"], 1);
    assert_eq!(b["doctor"]["healthy"], true);
    assert_eq!(b["environment"]["GRAFT_SECRET_KEY"], "<redacted>");
    assert!(b["config"].as_str().unwrap().contains("filter = \"warn\""));
    let roots = b["roots"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["integrity"], "ok");
    assert_eq!(
        roots[0]["schema_version"],
        roots[0]["supported_schema_version"]
    );
    assert_eq!(b["daemon"]["status"]["running"], false);
    let log = b["daemon"]["log_tail"].as_str().unwrap();
    assert!(
        log.contains("mounted ok") && log.contains("API_TOKEN=<redacted> next"),
        "{log}"
    );
    let crashes = b["crashes"].as_array().unwrap();
    assert_eq!(crashes.len(), 1);
    assert!(
        crashes[0]["text"]
            .as_str()
            .unwrap()
            .contains("password=<redacted>")
    );
}

#[test]
fn report_can_be_written_to_a_chosen_file() {
    let home = tempfile::tempdir().unwrap();
    let repo = fake_repo();
    let dest = tempfile::tempdir().unwrap();
    let file = dest.path().join("bug.json");
    graft(home.path())
        .args(["doctor", "--report-to"])
        .arg(&file)
        .arg(repo.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("report written to"));
    let b: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
    assert_eq!(b["roots"], serde_json::json!([]));
}

/// The database migrations an older graft would have run, in order.
const MIGRATIONS: [&str; 14] = [
    include_str!("../../crates/graft-store/src/schema/v1.sql"),
    include_str!("../../crates/graft-store/src/schema/v2.sql"),
    include_str!("../../crates/graft-store/src/schema/v3.sql"),
    include_str!("../../crates/graft-store/src/schema/v4.sql"),
    include_str!("../../crates/graft-store/src/schema/v5.sql"),
    include_str!("../../crates/graft-store/src/schema/v6.sql"),
    include_str!("../../crates/graft-store/src/schema/v7.sql"),
    include_str!("../../crates/graft-store/src/schema/v8.sql"),
    include_str!("../../crates/graft-store/src/schema/v9.sql"),
    include_str!("../../crates/graft-store/src/schema/v10.sql"),
    include_str!("../../crates/graft-store/src/schema/v11.sql"),
    include_str!("../../crates/graft-store/src/schema/v12.sql"),
    include_str!("../../crates/graft-store/src/schema/v13.sql"),
    include_str!("../../crates/graft-store/src/schema/v14.sql"),
];

/// The Root's directory under `$GRAFT_HOME`.
fn root_dir(home: &Path) -> std::path::PathBuf {
    std::fs::read_dir(home.join("roots"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.join("graft.db").is_file())
        .unwrap()
}

/// Sets a database's schema version without touching its tables.
fn set_schema_version(dir: &Path, version: u32) {
    let conn = rusqlite::Connection::open(dir.join("graft.db")).unwrap();
    conn.pragma_update(None, "user_version", version).unwrap();
}

/// Rebuilds the Root's database exactly as a graft at `version` left it,
/// keeping the Root record it has now, and records `written_by` as the graft
/// that wrote it.
fn rebuild_database_at(dir: &Path, version: u32, written_by: &str) {
    assert_eq!(
        u32::try_from(MIGRATIONS.len()).unwrap(),
        graft_store::SCHEMA_VERSION,
        "add every new migration here"
    );
    let db = dir.join("graft.db");
    let row: (String, Vec<u8>, String) = {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.query_row("SELECT root_id, path, first_commit FROM roots", [], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })
        .unwrap()
    };
    for suffix in ["graft.db", "graft.db-wal", "graft.db-shm"] {
        let _ = std::fs::remove_file(dir.join(suffix));
    }
    let conn = rusqlite::Connection::open(&db).unwrap();
    for sql in &MIGRATIONS[..version as usize] {
        conn.execute_batch(sql).unwrap();
    }
    conn.pragma_update(None, "user_version", version).unwrap();
    conn.execute(
        "INSERT INTO roots VALUES (1, ?1, ?2, ?3, 42)",
        (&row.0, &row.1, &row.2),
    )
    .unwrap();
    drop(conn);
    std::fs::write(
        dir.join("written-by"),
        format!("version={written_by}\nschema={version}\nopened=2026-12-15T09:00:00.000Z\n"),
    )
    .unwrap();
}

fn doctor_json(home: &Path, repo: &Path) -> serde_json::Value {
    let out = graft(home)
        .args(["doctor", "--json"])
        .arg(repo)
        .assert()
        .get_output()
        .stdout
        .clone();
    serde_json::from_slice(&out).unwrap()
}

#[test]
fn reports_the_schema_of_each_root_and_who_wrote_it() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    graft(home.path())
        .arg("init")
        .arg(repo.path())
        .assert()
        .success();

    let stdout = doctor_stdout(home.path(), repo.path());
    let expected = format!(
        "schema v{}, current (written by graft {}",
        graft_store::SCHEMA_VERSION,
        env!("CARGO_PKG_VERSION")
    );
    assert!(line(&stdout, "root ").contains(&expected), "{stdout}");

    let json = doctor_json(home.path(), repo.path());
    assert_eq!(json["healthy"], true);
    let roots = json["roots"].as_array().unwrap();
    assert_eq!(roots.len(), 1);
    assert_eq!(roots[0]["standing"], "current");
    assert_eq!(roots[0]["schema_version"], graft_store::SCHEMA_VERSION);
    assert_eq!(
        roots[0]["supported_schema_version"],
        graft_store::SCHEMA_VERSION
    );
    assert_eq!(roots[0]["written_by"], env!("CARGO_PKG_VERSION"));
    assert_eq!(
        roots[0]["path"],
        repo.path().canonicalize().unwrap().display().to_string()
    );
}

#[test]
fn reports_a_root_written_by_an_older_graft_without_migrating_it() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    graft(home.path())
        .arg("init")
        .arg(repo.path())
        .assert()
        .success();
    let dir = root_dir(home.path());
    rebuild_database_at(&dir, 10, "0.2.1");

    let stdout = doctor_stdout(home.path(), repo.path());
    let root = line(&stdout, "root ");
    assert!(root.contains("schema v10"), "{stdout}");
    assert!(root.contains("older than this graft's"), "{stdout}");
    assert!(root.contains("migrates it, one way"), "{stdout}");
    assert!(
        root.contains("graft 0.2.1 will no longer be able to open it"),
        "{stdout}"
    );

    let json = doctor_json(home.path(), repo.path());
    assert_eq!(json["healthy"], true, "an older Root still opens");
    assert_eq!(json["roots"][0]["standing"], "older");
    assert_eq!(json["roots"][0]["written_by"], "0.2.1");

    // Doctor said the next command migrates it, and doctor itself did not.
    let conn = rusqlite::Connection::open(dir.join("graft.db")).unwrap();
    let version: u32 = conn
        .pragma_query_value(None, "user_version", |r| r.get(0))
        .unwrap();
    assert_eq!(version, 10, "doctor must not migrate the Root it reports");
}

#[test]
fn the_first_command_that_opens_an_older_root_says_it_migrated_it() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    graft(home.path())
        .arg("init")
        .arg(repo.path())
        .assert()
        .success();
    let dir = root_dir(home.path());
    rebuild_database_at(&dir, 10, "0.2.1");

    graft(home.path())
        .arg("root")
        .current_dir(repo.path())
        .assert()
        .success()
        .stderr(
            predicate::str::contains("upgraded the Root")
                .and(predicate::str::contains("one-way"))
                .and(predicate::str::contains("graft 0.2.1 (which wrote it)")),
        );

    let stdout = doctor_stdout(home.path(), repo.path());
    assert!(line(&stdout, "root ").contains("current"), "{stdout}");
    let json = doctor_json(home.path(), repo.path());
    assert_eq!(json["roots"][0]["standing"], "current");
    assert_eq!(json["roots"][0]["written_by"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn reports_a_root_written_by_a_newer_graft_and_refuses_to_open_it() {
    let home = tempfile::tempdir().unwrap();
    let repo = crate::git_repo();
    graft(home.path())
        .arg("init")
        .arg(repo.path())
        .assert()
        .success();
    let dir = root_dir(home.path());
    let newer = graft_store::SCHEMA_VERSION + 1;
    rebuild_database_at(&dir, graft_store::SCHEMA_VERSION, "0.4.0");
    set_schema_version(&dir, newer);

    // Doctor names it, does not migrate it, and calls it a problem: Graft
    // cannot open the Root it was asked about.
    let out = graft(home.path())
        .args(["doctor"])
        .arg(repo.path())
        .assert()
        .failure()
        .get_output()
        .stdout
        .clone();
    let stdout = String::from_utf8(out).unwrap();
    let root = line(&stdout, "root ");
    assert!(root.contains(&format!("schema v{newer}")), "{stdout}");
    assert!(root.contains("newer than this graft's"), "{stdout}");
    assert!(root.contains("upgrade graft"), "{stdout}");

    let json = doctor_json(home.path(), repo.path());
    assert_eq!(json["healthy"], false);
    assert_eq!(json["roots"][0]["standing"], "newer");
    assert_eq!(json["roots"][0]["written_by"], "0.4.0");
    assert_eq!(json["roots"][0]["schema_version"], newer);

    // The refusal says why instead of "not registered", which would send the
    // user to `graft init` and a second Root.
    graft(home.path())
        .arg("root")
        .arg(repo.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(format!("has schema v{newer}")))
        .stderr(predicate::str::contains("upgrade graft"))
        .stderr(predicate::str::contains("not registered as a Root").not());
}

#[test]
fn space_names_each_graft_and_what_pruning_would_free() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    std::fs::write(repo.path().join(".gitignore"), "dep/\n").unwrap();
    std::fs::write(repo.path().join("lock"), "v1\n").unwrap();
    std::fs::write(
        repo.path().join("graft.toml"),
        "[[layer]]\npath = \"dep\"\ninputs = [\"lock\"]\n\
         build = \"mkdir -p dep && dd if=/dev/zero of=dep/blob bs=1M count=2 status=none\"\n",
    )
    .unwrap();
    git(repo.path(), &["add", "-A"]);
    git(repo.path(), &["commit", "-qm", "fixture"]);
    let run = |args: &[&str]| {
        graft(home.path())
            .args(args)
            .current_dir(repo.path())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone()
    };
    run(&["init"]);
    run(&["trust"]);
    for name in ["big", "small"] {
        run(&["new", name]);
    }

    let stdout = String::from_utf8(run(&["doctor", "--json"])).unwrap();
    let json: serde_json::Value = serde_json::from_str(&stdout).unwrap();
    let space = &json["space"][0];
    assert_eq!(space["grafts"].as_array().unwrap().len(), 2, "{space}");
    let names: Vec<&str> = space["grafts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["name"].as_str().unwrap())
        .collect();
    assert!(
        names.contains(&"big") && names.contains(&"small"),
        "{names:?}"
    );
    // The layer's bytes are accounted for, apart from the grafts' trees.
    let layers = space["graft_data_parts"]["layers"].as_u64().unwrap();
    assert!(layers >= 2 << 20, "the layer is 2 MiB: {space}");
    // Per graft, freed + shared is exactly what it occupies: the accounting
    // never claims pruning frees bytes another file still holds.
    for g in space["grafts"].as_array().unwrap() {
        let on_disk = g["on_disk_bytes"].as_u64().unwrap();
        let freed = g["freed_by_prune_bytes"].as_u64().unwrap();
        let shared = g["shared_bytes"].as_u64().unwrap();
        assert_eq!(freed + shared, on_disk, "{g}");
        assert!(freed <= on_disk, "{g}");
        if graft_fs::probe_reflink(repo.path()).unwrap() {
            // Reflinked from the layer cache and Root's files: some of every
            // graft's tree is shared, so pruning frees less than it holds.
            assert!(shared >= 2 << 20, "reflinked layer is shared: {g}");
        }
    }
    let total = space["total_bytes"].as_u64().unwrap();
    let parts = space["worktree_bytes"].as_u64().unwrap()
        + space["git_dir_bytes"].as_u64().unwrap()
        + space["graft_data_bytes"].as_u64().unwrap()
        + space["grafts_on_disk_bytes"].as_u64().unwrap();
    assert!(total >= parts, "{total} < {parts}");

    let text = String::from_utf8(run(&["doctor"])).unwrap();
    assert!(line(&text, "space").contains("in all"), "{text}");
    assert!(
        text.contains("graft data ") && text.contains("layers"),
        "{text}"
    );
    let grafts = line(&text, "grafts");
    assert!(
        grafts.contains("frees") && grafts.contains("shared"),
        "the summary names both halves: {text}"
    );
    assert!(text.contains("big") && text.contains("small"), "{text}");
    assert!(text.contains("pruning frees"), "{text}");
}

#[test]
fn space_is_skipped_with_no_space() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    let stdout = String::from_utf8(
        graft(home.path())
            .args(["doctor", "--no-space"])
            .arg(repo.path())
            .assert()
            .success()
            .get_output()
            .stdout
            .clone(),
    )
    .unwrap();
    assert!(line(&stdout, "space").contains("not measured"), "{stdout}");
}

#[test]
fn path_dependency_outside_the_root_is_reported() {
    let home = tempfile::tempdir().unwrap();
    let repo = git_repo();
    std::fs::write(
        repo.path().join("Cargo.toml"),
        "[dependencies]\nsecant = { path = \"../secant\" }\n",
    )
    .unwrap();
    let stdout = doctor_stdout(home.path(), repo.path());
    let row = line(&stdout, "path deps");
    assert!(
        row.contains("../secant")
            && row.contains("Cargo.toml")
            && row.contains("git or registry dependency, or build in Root"),
        "{stdout}"
    );

    let plain = git_repo();
    let stdout = doctor_stdout(home.path(), plain.path());
    assert!(!stdout.contains("path deps"), "{stdout}");
}
