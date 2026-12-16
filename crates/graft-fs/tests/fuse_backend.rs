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
use std::time::{Duration, Instant};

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

/// A fixture Root with `files` files under `gen/`, committed.
fn fixture_of(parent: &Path, files: usize) -> Fixture {
    let fixture = Fixture::new_in(parent);
    let root = fixture.dir.path();
    for d in 0..files / 200 {
        let dir = root.join(format!("gen/d{d}"));
        std::fs::create_dir_all(&dir).unwrap();
        for i in 0..200 {
            std::fs::write(dir.join(format!("f{i}.txt")), format!("{d}/{i}")).unwrap();
        }
    }
    conformance::git(root, &["add", "-A"]);
    conformance::git(root, &["commit", "-q", "-m", "generated"]);
    let base = conformance::git(root, &["rev-parse", "HEAD"])
        .parse()
        .unwrap();
    Fixture { base, ..fixture }
}

/// The fastest of `rounds` mounts of `fixture`, each pruned after. The
/// fastest, not the average: one call stalled by the host is weather, and a
/// mount whose cost follows the tree is slow in every round.
fn fastest_mount(backend: &FuseBackend, fixture: &Fixture, name: &str, rounds: u32) -> Duration {
    let mut best = Duration::MAX;
    for round in 0..rounds {
        let started = Instant::now();
        let g = create(backend, fixture, &format!("{name}{round}"));
        best = best.min(started.elapsed());
        backend.prune(&g.name, g.id).unwrap();
    }
    best
}

/// How much more a fifty-times-larger tree may cost to mount. Mounting is a
/// metadata operation: it does not read the tree, so its cost must not
/// follow the tree's size. Measured on main the ratio sits between 0.6x and
/// 1.4x (17 ms to 34 ms); a mount path that resolved an entry at a time
/// would put it in the tens, which is what this leaves room to catch.
const MAX_SIZE_RATIO: f64 = 10.0;

/// A mount this slow is not the size effect under test; it is a host that
/// never came back.
const MOUNT_STALL: Duration = Duration::from_secs(30);

#[test]
fn mounting_does_not_depend_on_repo_size() {
    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let backend = backend_in(tmp.path());
    let small_fixture = fixture_of(tmp.path(), 200);
    let big_fixture = fixture_of(tmp.path(), 10_000);
    // The first mount in a process pages in the FUSE helper and the git
    // objects, so it measures the machine rather than the tree.
    fastest_mount(&backend, &small_fixture, "warm", 1);
    let small = fastest_mount(&backend, &small_fixture, "small", 3);
    let big = fastest_mount(&backend, &big_fixture, "big", 3);
    let ratio = big.as_secs_f64() / small.as_secs_f64().max(f64::MIN_POSITIVE);
    eprintln!("mounted a 200-file graft in {small:?} and a 10k-file one in {big:?} ({ratio:.1}x)");
    // A shared runner is not a fixed number of seconds, so the claim is the
    // ratio: both grafts are mounted by one process, on one machine, in the
    // same moments, and the small one absorbs whatever the machine costs.
    assert!(
        ratio < MAX_SIZE_RATIO,
        "a 10k-file graft took {big:?} against {small:?} for 200 files ({ratio:.1}x)"
    );
    assert!(big < MOUNT_STALL, "mounting a 10k-file graft took {big:?}");
    // A big graft still serves the files under it.
    let g = create(&backend, &big_fixture, "read");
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

/// Everything a reader sees of a file another thread has finished writing is
/// that file: its size, its bytes, and the same through a directory walk that
/// asks for every entry's attributes (KHA-9).
///
/// A build tool creates an object file empty and fills it in place. The
/// kernel caches whatever a `readdirplus` reply says for its whole attribute
/// timeout, so an answer taken from the directory's snapshot rather than from
/// the delta made `rustc` see a 2 MiB object as 0 bytes — "memory map must
/// have a non-zero length" — and made `execve` of a freshly built binary fail
/// with `Exec format error`. The same mechanism truncated the objects
/// `rust-lld` read, which is how it reached the benchmark. It needs sustained
/// concurrent load: a build alone does not walk a directory while a file in
/// it is still being filled.
#[test]
#[allow(clippy::too_many_lines)]
fn reads_hold_while_other_threads_write() {
    use std::io::Write as _;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    const WRITERS: usize = 4;
    const FILES: usize = 25;
    /// Above a page and above the read the kernel asks for at once.
    const BODY: usize = 1 << 20;
    /// How many completed files one walk reads back in full. A walk hands
    /// every entry's attributes to the kernel (which is the strain that
    /// matters); reading all of them would spend the test's time on bytes.
    const READ_PER_PASS: usize = 3;

    /// The bytes of file `t`:`i`: distinct per pair, so a page from one file
    /// cannot pass for another's.
    fn body(t: usize, i: usize) -> Vec<u8> {
        let mut seed = (t as u64) << 32 | i as u64;
        let mut out = Vec::with_capacity(BODY);
        while out.len() < BODY {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            out.extend_from_slice(&seed.to_le_bytes());
        }
        out.truncate(BODY);
        out
    }

    require_fuse();
    let tmp = tempfile::tempdir().unwrap();
    let fixture = Fixture::new_in(tmp.path());
    let backend = backend_in(tmp.path());
    let g = create(&backend, &fixture, "load");
    let deps = g.path.join("target/deps");
    std::fs::create_dir_all(&deps).unwrap();
    let lower: Vec<u8> = std::fs::read(g.path.join("large.bin")).unwrap();

    // Writers raise `done` as they finish; the walkers run until every one
    // has, so the readers never outlive the writes they are reading.
    let done = std::sync::Arc::new(AtomicUsize::new(0));
    let checked = Arc::new(AtomicUsize::new(0));
    let wrong: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

    // One walk of the directory, checking every file whose marker says it is
    // complete.
    let pass = |root: &Path,
                wrong: &Mutex<Vec<String>>,
                checked: &AtomicUsize,
                lower: &[u8],
                nth: usize,
                count: usize| {
        let deps = root.join("target/deps");
        let deps = &deps;
        let mut complete: Vec<String> = Vec::new();
        for e in std::fs::read_dir(deps).unwrap().flatten() {
            // Asking for every entry's attributes is what `ls -l`, `find`
            // and cargo's own listings do.
            let _ = e.metadata();
            let name = e.file_name().to_string_lossy().into_owned();
            if let Some(stem) = name.strip_suffix(".done") {
                complete.push(stem.to_owned());
            }
        }
        for stem in complete.iter().skip(nth).take(count) {
            let rest = stem.trim_start_matches('t');
            let (t, i) = rest.split_once('-').unwrap();
            let want = body(t.parse().unwrap(), i.parse().unwrap());
            let out = deps.join(format!("{stem}.o"));
            match std::fs::metadata(&out) {
                Ok(m) if m.len() == want.len() as u64 => {}
                Ok(m) => {
                    wrong.lock().unwrap().push(format!(
                        "{stem}.o: size {} not {}",
                        m.len(),
                        want.len()
                    ));
                    continue;
                }
                Err(e) => {
                    wrong.lock().unwrap().push(format!("{stem}.o: {e}"));
                    continue;
                }
            }
            match std::fs::read(&out) {
                Ok(got) if got == want => {}
                Ok(got) => wrong.lock().unwrap().push(format!(
                    "{stem}.o: {} bytes, first difference at {:?}",
                    got.len(),
                    got.iter().zip(&want).position(|(a, b)| a != b)
                )),
                Err(e) => wrong.lock().unwrap().push(format!("{stem}.o: {e}")),
            }
            checked.fetch_add(1, Ordering::AcqRel);
        }
        // The lower tree is read the same way throughout.
        if nth.is_multiple_of(8) {
            let big = std::fs::read(root.join("large.bin")).unwrap();
            assert!(
                big == lower,
                "a lower file changed under concurrent writes ({} bytes, want {})",
                big.len(),
                lower.len()
            );
        }
    };

    std::thread::scope(|scope| {
        for t in 0..WRITERS {
            let deps = deps.clone();
            let done = Arc::clone(&done);
            let wrong = Arc::clone(&wrong);
            let checked = Arc::clone(&checked);
            scope.spawn(move || {
                for i in 0..FILES {
                    // Created empty under its final name and filled in place,
                    // as `rustc` writes an object file, so the name is in the
                    // directory while it is still empty.
                    let name = format!("t{t}-{i}.o");
                    let mut f = std::fs::File::create(deps.join(&name)).unwrap();
                    let want = body(t, i);
                    f.write_all(&want[..BODY / 2]).unwrap();
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    f.write_all(&want[BODY / 2..]).unwrap();
                    drop(f);
                    // A build reads back what it has just written, after
                    // listing the directory it lives in: `metadata` here is
                    // the stat that made `rustc` refuse to map an object.
                    for e in std::fs::read_dir(&deps).unwrap().flatten() {
                        let _ = e.metadata();
                    }
                    match std::fs::metadata(deps.join(&name)) {
                        Ok(m) if m.len() == want.len() as u64 => {}
                        Ok(m) => wrong.lock().unwrap().push(format!(
                            "{name}: its writer sees size {} not {}",
                            m.len(),
                            want.len()
                        )),
                        Err(e) => wrong.lock().unwrap().push(format!("{name}: {e}")),
                    }
                    checked.fetch_add(1, Ordering::AcqRel);
                    std::fs::write(deps.join(format!("t{t}-{i}.done")), b"").unwrap();
                }
                done.fetch_add(1, Ordering::AcqRel);
            });
        }
        for _ in 0..2 {
            let root = g.path.clone();
            let wrong = Arc::clone(&wrong);
            let checked = Arc::clone(&checked);
            let done = Arc::clone(&done);
            let lower = &lower;
            scope.spawn(move || {
                let mut nth = 0;
                while done.load(Ordering::Acquire) < WRITERS {
                    pass(&root, &wrong, &checked, lower, nth, READ_PER_PASS);
                    nth += READ_PER_PASS;
                    // The walk is a strain, not a firehose: the writers must
                    // still make progress while it runs.
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            });
        }
    });
    // Once every writer has stopped, one more walk checks the rest, so the
    // test cannot pass on an empty directory.
    pass(&g.path, &wrong, &checked, &lower, 0, usize::MAX);

    let wrong = Arc::into_inner(wrong).unwrap().into_inner().unwrap();
    assert!(
        wrong.is_empty(),
        "{} of {} files did not read back (first: {:#?})",
        wrong.len(),
        checked.load(Ordering::Acquire) + wrong.len(),
        &wrong[..wrong.len().min(5)]
    );
    assert!(
        checked.load(Ordering::Acquire) >= WRITERS * FILES,
        "only {} files were checked",
        checked.load(Ordering::Acquire)
    );
    backend.prune(&g.name, g.id).unwrap();
}
