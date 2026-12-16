//! The FUSE backend, mounted for real (Linux).
//!
//! Enabled with `--features fuse-tests` and `GRAFT_TEST_FUSE=1`; needs
//! `/dev/fuse` and `fusermount3`:
//!
//! ```text
//! GRAFT_TEST_FUSE=1 cargo test -p graft-fs --features fuse-tests --test fuse_backend
//! ```

#![cfg(all(feature = "fuse-tests", target_os = "linux"))]
// Fixture helpers outside #[test] fns: panicking on setup failure is the point.
#![allow(clippy::unwrap_used, clippy::print_stderr)]

mod conformance;

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use conformance::{Fixture, create};
use graft_fs::view::LayerMount;
use graft_fs::{FsBackend, FuseBackend, GraftSpec, Unmounted};

fn require_fuse() {
    assert_eq!(
        std::env::var("GRAFT_TEST_FUSE").as_deref(),
        Ok("1"),
        "fuse-tests needs GRAFT_TEST_FUSE=1 and a usable /dev/fuse"
    );
}

fn backend_in(parent: &Path) -> FuseBackend {
    FuseBackend::new(parent.join("mounts"))
}

#[test]
fn passes_the_conformance_suite() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    conformance::run(&backend, &fixture);
    // Pruning every graft left no blobs, staging files or graft state.
    let leftovers: Vec<_> = walk(&tmp.path().join("blobs"))
        .into_iter()
        .chain(walk(&tmp.path().join("grafts")))
        .filter(|p| p.is_file())
        .collect();
    assert_eq!(leftovers, Vec::<std::path::PathBuf>::new());
}

fn walk(dir: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        }
        out.push(p);
    }
    out
}

/// `git status` inside a graft agrees with what the delta says changed.
#[test]
fn git_status_matches_graft_status() {
    use std::os::unix::fs::PermissionsExt;
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "status");
    let p = &g.path;
    std::fs::write(p.join("README.md"), "changed\n").unwrap();
    std::fs::write(p.join("src/new.rs"), "new\n").unwrap();
    std::fs::create_dir(p.join("dir")).unwrap();
    std::fs::write(p.join("dir/nested.txt"), "n").unwrap();
    std::fs::rename(p.join("src/lib.rs"), p.join("src/moved.rs")).unwrap();
    std::fs::set_permissions(p.join("large.bin"), std::fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink("README.md", p.join("link")).unwrap();
    // Ignored files are hidden from both.
    std::fs::write(p.join(".gitignore"), "*.log\ntarget/\n").unwrap();
    std::fs::write(p.join("debug.log"), "x").unwrap();
    std::fs::create_dir_all(p.join("target/debug")).unwrap();
    std::fs::write(p.join("target/debug/out"), "x").unwrap();
    // Rewriting a file with its own contents is not a change.
    std::fs::write(
        p.join("large.bin.copy"),
        std::fs::read(p.join("large.bin")).unwrap(),
    )
    .unwrap();
    std::fs::remove_file(p.join("large.bin.copy")).unwrap();

    let out = Command::new("git")
        .args([
            "status",
            "--porcelain",
            "--untracked-files=all",
            "--no-renames",
        ])
        .current_dir(p)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let mut from_git: Vec<(String, char)> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| {
            let code = match &l[..2] {
                "??" => 'A',
                c if c.contains('D') => 'D',
                _ => 'M',
            };
            (l[3..].to_owned(), code)
        })
        .collect();
    from_git.sort();
    let mut from_delta: Vec<(String, char)> = backend
        .diff(&g.name, &fixture.base)
        .unwrap()
        .into_iter()
        .map(|c| (c.path.display().to_string(), c.kind.code()))
        .collect();
    from_delta.sort();
    assert_eq!(from_delta, from_git);
    assert!(
        from_delta.iter().any(|(p, _)| p == "src/moved.rs"),
        "{from_delta:?}"
    );
    backend.prune(&g.name, g.id).unwrap();
}

/// `git commit` works inside a graft: objects go to the graft's own
/// repository, never Root's.
#[test]
fn git_commit_inside_a_graft() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "commit");
    std::fs::write(g.path.join("README.md"), "committed\n").unwrap();
    conformance::git(&g.path, &["add", "-A"]);
    conformance::git(&g.path, &["commit", "-q", "-m", "in a graft"]);
    assert_eq!(conformance::git(&g.path, &["status", "--porcelain"]), "");
    let head = conformance::git(&g.path, &["rev-parse", "HEAD"]);
    let root_has = Command::new("git")
        .args(["cat-file", "-e", &head])
        .current_dir(fixture.dir.path())
        .status()
        .unwrap();
    assert!(!root_has.success(), "the commit must not land in Root");
    backend.prune(&g.name, g.id).unwrap();
}

/// Output of `cmd` run in `dir`, which must succeed.
fn output(dir: &Path, cmd: &str, args: &[&str]) -> Vec<u8> {
    let out = Command::new(cmd)
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{cmd} {args:?} in {}: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
}

fn on_path(cmd: &str) -> bool {
    Command::new(cmd).arg("--version").output().is_ok()
}

/// `ls -R`, `cat`, `grep -r` and `rg` see the same tree in a graft as in
/// Root (Root's `.git` aside).
#[test]
fn tools_see_the_same_tree_as_root() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let root = &fixture.dir.path().to_owned();
    std::fs::create_dir_all(root.join("docs/deep")).unwrap();
    std::fs::write(
        root.join("docs/deep/todo.md"),
        "TODO: one\nfine\nTODO: two\n",
    )
    .unwrap();
    std::os::unix::fs::symlink("../../README.md", root.join("docs/deep/readme")).unwrap();
    conformance::git(root, &["add", "-A"]);
    conformance::git(root, &["commit", "-q", "-m", "more"]);
    let base = conformance::git(root, &["rev-parse", "HEAD"])
        .parse()
        .unwrap();
    let fixture = Fixture { base, ..fixture };

    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "tools");
    // Compare against a copy of Root without .git, so both trees match.
    let plain = tmp.path().join("plain");
    std::fs::create_dir(&plain).unwrap();
    for e in std::fs::read_dir(root).unwrap() {
        let e = e.unwrap();
        if e.file_name() != ".git" {
            assert!(
                Command::new("cp")
                    .arg("-a")
                    .arg(e.path())
                    .arg(&plain)
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
    // Grafts have a .git and the plain copy does not: skip it on both sides.
    let runs: &[(&str, &[&str])] = &[
        ("ls", &["-R", "--ignore=.git"]),
        ("ls", &["-lRn", "--time-style=+", "--ignore=.git"]),
        ("cat", &["README.md", "src/lib.rs", "docs/deep/readme"]),
        ("grep", &["-rn", "--exclude-dir=.git", "TODO", "."]),
        ("sha256sum", &["large.bin"]),
        (
            "find",
            &[
                ".", "-path", "./.git", "-prune", "-o", "-type", "f", "-print",
            ],
        ),
    ];
    for (cmd, args) in runs {
        let mut ours = output(&g.path, cmd, args);
        let mut theirs = output(&plain, cmd, args);
        if *cmd == "find" || args.contains(&"-lRn") {
            // Order (find) and owner/size columns of directories differ by
            // design; compare file lines only.
            let norm = |b: &[u8]| {
                let mut lines: Vec<String> = String::from_utf8_lossy(b)
                    .lines()
                    .filter(|l| !l.starts_with('d') && !l.starts_with("total"))
                    .map(|l| {
                        let cols: Vec<_> = l.split_whitespace().collect();
                        if cols.len() > 5 && *cmd != "find" {
                            // perms, size, name
                            format!("{} {} {}", cols[0], cols[4], cols[5..].join(" "))
                        } else {
                            l.to_owned()
                        }
                    })
                    .collect();
                lines.sort();
                lines.join("\n").into_bytes()
            };
            ours = norm(&ours);
            theirs = norm(&theirs);
        }
        assert_eq!(
            String::from_utf8_lossy(&ours),
            String::from_utf8_lossy(&theirs),
            "{cmd} {args:?}"
        );
    }
    if on_path("rg") {
        let args = ["--sort", "path", "-n", "TODO"];
        assert_eq!(output(&g.path, "rg", &args), output(&plain, "rg", &args));
    } else {
        eprintln!("rg not installed; skipped the rg comparison");
        assert!(
            std::env::var_os("GRAFT_TEST_REQUIRE_RG").is_none(),
            "rg is required"
        );
    }
    backend.prune(&g.name, g.id).unwrap();
}

#[test]
fn mounting_does_not_depend_on_repo_size() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let root = &fixture.dir.path().to_owned();
    for d in 0..50 {
        let dir = root.join(format!("gen/d{d}"));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..200 {
            std::fs::write(dir.join(format!("f{i}.txt")), format!("{d}/{i}")).unwrap();
        }
    }
    conformance::git(root, &["add", "-A"]);
    conformance::git(root, &["commit", "-q", "-m", "10k files"]);
    let base = conformance::git(root, &["rev-parse", "HEAD"])
        .parse()
        .unwrap();
    let fixture = Fixture { base, ..fixture };
    let backend = backend_in(tmp.path());
    let started = Instant::now();
    let g = create(&backend, &fixture, "big");
    let took = started.elapsed();
    eprintln!("mounted a 10k-file graft in {took:?}");
    assert!(took.as_secs_f64() < 1.0, "{took:?}");
    assert_eq!(
        std::fs::read_to_string(g.path.join("gen/d49/f199.txt")).unwrap(),
        "49/199"
    );
    backend.prune(&g.name, g.id).unwrap();
}

#[test]
fn layer_writes_stay_private() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let layer = tmp.path().join("layer");
    std::fs::create_dir_all(layer.join("pkg")).unwrap();
    std::fs::write(layer.join("pkg/index.js"), "ok").unwrap();
    let backend = backend_in(tmp.path());
    let name = "layers".parse().unwrap();
    let id = graft_core::GraftId::random().unwrap();
    let path = backend
        .mount(
            &fixture.root(),
            &GraftSpec {
                id,
                name: &name,
                base: &fixture.base,
                read_only: false,
            },
            vec![LayerMount {
                path: "node_modules".into(),
                source: layer.clone(),
            }],
        )
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(path.join("node_modules/pkg/index.js")).unwrap(),
        "ok"
    );
    std::fs::write(path.join("node_modules/pkg/index.js"), "mine").unwrap();
    assert_eq!(
        std::fs::read_to_string(path.join("node_modules/pkg/index.js")).unwrap(),
        "mine"
    );
    assert_eq!(
        std::fs::read_to_string(layer.join("pkg/index.js")).unwrap(),
        "ok",
        "the layer cache is never written"
    );
    backend.prune(&name, id).unwrap();
}

#[test]
fn unmounts_lazily_when_a_file_is_open() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "busy");
    let mut open = std::fs::File::open(g.path.join("README.md")).unwrap();
    assert_eq!(backend.unmount(&g.name).unwrap(), Some(Unmounted::Lazy));
    backend.remove_mount_point(&g.name).unwrap();
    assert!(!g.path.exists(), "the mount point is gone");
    // The open file keeps working until it is closed.
    let mut text = String::new();
    std::io::Read::read_to_string(&mut open, &mut text).unwrap();
    assert_eq!(text, "hello\n");
    drop(open);

    let g = create(&backend, &fixture, "idle");
    assert_eq!(backend.unmount(&g.name).unwrap(), Some(Unmounted::Clean));
    assert_eq!(backend.unmount(&g.name).unwrap(), None);
    backend.remove_mount_point(&g.name).unwrap();
}

/// The kernel keeps cached pages of a file as in the base tree across opens
/// (`FOPEN_KEEP_CACHE`). A write in the graft must still be visible to every
/// later reader of that graft at once, and never in Root or another graft.
#[test]
fn kept_page_cache_never_hides_a_write() {
    use std::io::Read as _;
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let mount = |n: &str| {
        let name: graft_core::GraftName = n.parse().unwrap();
        let id = graft_core::GraftId::random().unwrap();
        let spec = GraftSpec {
            id,
            name: &name,
            base: &fixture.base,
            read_only: false,
        };
        (
            backend.mount(&fixture.root(), &spec, Vec::new()).unwrap(),
            name,
            id,
        )
    };
    let (a, a_name, a_id) = mount("kept-a");
    let (b, b_name, b_id) = mount("kept-b");
    let original = std::fs::read(fixture.dir.path().join("README.md")).unwrap();
    // Warm the page cache through several opens.
    for _ in 0..3 {
        assert_eq!(std::fs::read(a.join("README.md")).unwrap(), original);
    }
    // A reader that opened the file before the write.
    let mut early = std::fs::File::open(a.join("README.md")).unwrap();
    std::fs::write(a.join("README.md"), b"rewritten in a\n").unwrap();
    assert_eq!(
        std::fs::read(a.join("README.md")).unwrap(),
        b"rewritten in a\n"
    );
    let mut seen = Vec::new();
    early.read_to_end(&mut seen).unwrap();
    assert_eq!(seen, b"rewritten in a\n", "an open reader saw stale pages");
    for _ in 0..3 {
        assert_eq!(
            std::fs::read(a.join("README.md")).unwrap(),
            b"rewritten in a\n"
        );
    }
    assert_eq!(
        std::fs::read(b.join("README.md")).unwrap(),
        original,
        "another graft saw it"
    );
    assert_eq!(
        std::fs::read(fixture.dir.path().join("README.md")).unwrap(),
        original,
        "Root saw it"
    );
    backend.prune(&a_name, a_id).unwrap();
    backend.prune(&b_name, b_id).unwrap();
}

/// A file closed in a graft is in its delta, byte for byte, while seven
/// other writers are closing theirs (ADR 0061). graftd journals a file when
/// its close arrives, so the kernel may not acknowledge a write before the
/// daemon has its bytes: with `FUSE_WRITEBACK_CACHE` a close could journal a
/// file whose data was still on its way, and the delta kept the old bytes.
/// A write to a file that is still open is in graftd's staging file and not
/// in the delta. Anything that decides on a whole change set — a landing, a
/// prune's safety check — syncs first, and a sync must journal what an open
/// file holds (ADR 0068). Without it, landing a graft while a writer still
/// has the file open writes the file as empty.
#[test]
fn a_sync_journals_a_write_to_an_open_file() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "open");
    let mut open = std::fs::File::create(g.path.join("pending.txt")).unwrap();
    std::io::Write::write_all(&mut open, b"still open\n").unwrap();
    let journaled = || {
        backend
            .diffs(&g.name)
            .unwrap()
            .into_iter()
            .find(|d| d.change.path.to_string_lossy() == "pending.txt")
            .and_then(|d| d.new)
    };
    backend.sync(&g.name).unwrap();
    assert_eq!(
        journaled().as_deref(),
        Some(&b"still open\n"[..]),
        "the delta must hold what an open file was written with"
    );
    // The file is still usable afterwards: the sync journals, it does not
    // close.
    std::io::Write::write_all(&mut open, b"and more\n").unwrap();
    backend.sync(&g.name).unwrap();
    assert_eq!(
        journaled().as_deref(),
        Some(&b"still open\nand more\n"[..]),
        "writing after a sync must still reach the delta"
    );
    drop(open);
    backend.prune(&g.name, g.id).unwrap();
}

/// The writers check from the shared conformance suite, repeated with other
/// shapes in one run: the lost writes it covers (ADR 0061, ADR 0067) were
/// timing-dependent, so one pass was a coin toss rather than a test.
#[test]
fn concurrent_writers_hold_over_repetition() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    for (round, (threads, files)) in [(8, 50), (16, 25), (4, 100), (12, 34), (8, 50)]
        .into_iter()
        .enumerate()
    {
        let name = format!("conc-{round}");
        conformance::concurrent_writers_with(&backend, &fixture, &name, threads, files);
    }
}

#[test]
fn closing_a_file_journals_every_byte() {
    const WRITERS: usize = 8;
    const FILES: usize = 200;
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "closed");
    std::thread::scope(|scope| {
        for t in 0..WRITERS {
            let path = g.path.clone();
            scope.spawn(move || {
                for i in 0..FILES {
                    std::fs::write(path.join(format!("t{t}-{i}.txt")), format!("{t}:{i}")).unwrap();
                }
            });
        }
    });
    let diffs = backend.diffs(&g.name).unwrap();
    let mut lost: Vec<String> = Vec::new();
    for t in 0..WRITERS {
        for i in 0..FILES {
            let rel = format!("t{t}-{i}.txt");
            let want = format!("{t}:{i}");
            let got = diffs
                .iter()
                .find(|d| d.change.path.to_string_lossy() == rel)
                .and_then(|d| d.new.clone());
            if got.as_deref() != Some(want.as_bytes()) {
                lost.push(rel);
            }
        }
    }
    assert!(
        lost.is_empty(),
        "{} of {} closed files are not in the delta (first: {:?})",
        lost.len(),
        WRITERS * FILES,
        lost.iter().take(5).collect::<Vec<_>>()
    );
    backend.prune(&g.name, g.id).unwrap();
}
