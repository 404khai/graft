//! Deterministic fixture repositories, one per shape the benchmark needs.
//!
//! Three kinds of repository, so a result can say which tree it measured:
//!
//! - [`Kind::Node`]: a Node project with vendored dependencies, so each
//!   method has a real install step and a real test (`npm ci`, `npm test`).
//!   `src/` holds generated modules, `vendor/` the dependency tarballs,
//!   `graft.toml` declares `node_modules` as a layer, and `npm run build`
//!   bundles each `src/` directory like an incremental compiler.
//! - [`Kind::Rust`]: a Cargo workspace of `crates/*` libraries and an `app`
//!   binary whose test builds and runs them (`cargo test`). No registry
//!   dependencies, so it builds offline and every run compiles the same
//!   source.
//! - [`Kind::Tree`]: plain tracked files, for the shapes where the cost is
//!   the tree itself: a few large binaries, or very deep directories. There
//!   is no build and no test; "ready" is create alone.
//!
//! Contents come from a blake3 stream keyed by path, so a fixture is
//! byte-identical on every machine and every run.

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, bail};

/// Bump to regenerate cached fixtures after changing this module.
const GENERATOR_VERSION: &str = "graft-bench fixtures v4";
const MARKER: &str = ".graft-bench-fixture";

/// What a fixture's files are, which decides how a workspace becomes ready
/// and which workloads make sense.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Node project with vendored dependencies.
    Node,
    /// Cargo workspace, built and tested with `cargo`.
    Rust,
    /// Plain tracked files: no build, no test.
    Tree,
}

impl Kind {
    /// The word used in results.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Node => "node",
            Self::Rust => "rust",
            Self::Tree => "tree",
        }
    }
}

/// What one fixture contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    /// Name, used as directory name and in results.
    pub name: &'static str,
    /// What the files are.
    pub kind: Kind,
    /// Generated source modules (`Node`, `Rust`) or plain files (`Tree`).
    pub modules: usize,
    /// Vendored dependencies (`Node` only).
    pub deps: usize,
    /// Files in each dependency (`Node` only).
    pub dep_files: usize,
    /// Large binary assets (`Tree` only).
    pub binaries: usize,
    /// Size of each binary asset (`Tree` only).
    pub binary_bytes: usize,
    /// Directory depth for `Tree`: files sit under `depth` nested directories.
    pub depth: usize,
}

const fn node(name: &'static str, modules: usize, deps: usize, dep_files: usize) -> Spec {
    Spec {
        name,
        kind: Kind::Node,
        modules,
        deps,
        dep_files,
        binaries: 0,
        binary_bytes: 0,
        depth: 0,
    }
}

const fn rust(name: &'static str, crates: usize) -> Spec {
    Spec {
        name,
        kind: Kind::Rust,
        modules: crates,
        deps: 0,
        dep_files: 0,
        binaries: 0,
        binary_bytes: 0,
        depth: 0,
    }
}

const fn tree(
    name: &'static str,
    files: usize,
    binaries: usize,
    binary_bytes: usize,
    depth: usize,
) -> Spec {
    Spec {
        name,
        kind: Kind::Tree,
        modules: files,
        deps: 0,
        dep_files: 0,
        binaries,
        binary_bytes,
        depth,
    }
}

/// Every fixture the harness knows.
pub const SPECS: [Spec; 9] = [
    // AGENTS.md Phase 4's three Node fixtures.
    node("small", 1_000, 2, 50),
    node("medium", 20_000, 20, 500),
    node("large", 200_000, 2, 50),
    // A small Rust repository: 24 library crates and a binary that uses them.
    rust("rust", 24),
    // The same plain tree at the three magnitudes the program targets.
    tree("tree-1k", 1_000, 0, 0, 0),
    tree("tree-10k", 10_000, 0, 0, 0),
    tree("tree-100k", 100_000, 0, 0, 0),
    // 10k files plus 8 assets of 8 MiB: sizes that reflink, and that a copy
    // fallback cannot make cheap.
    tree("mixed", 10_000, 8, 8 << 20, 0),
    // 10k files nested 40 directories deep.
    tree("deep", 10_000, 0, 0, 40),
];

/// A fixture small enough for unit tests of the harness itself.
#[cfg(test)]
pub const TINY: Spec = node("tiny", 120, 1, 3);

/// Looks up a fixture by name.
///
/// # Errors
///
/// If no fixture has that name.
pub fn spec(name: &str) -> anyhow::Result<Spec> {
    SPECS
        .iter()
        .copied()
        .find(|s| s.name == name)
        .with_context(|| {
            format!(
                "unknown fixture {name:?} ({})",
                SPECS.map(|s| s.name).join(", ")
            )
        })
}

impl Spec {
    /// The command that proves the workspace works, as `argv`.
    #[must_use]
    pub const fn test_argv(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Node => &["npm", "test", "--silent"],
            Kind::Rust => &["cargo", "test", "--quiet"],
            Kind::Tree => &["true"],
        }
    }
}

/// Deterministic printable bytes for `key`.
fn payload(key: &str, len: usize) -> String {
    let mut xof = blake3::Hasher::new_derive_key(GENERATOR_VERSION)
        .update(key.as_bytes())
        .finalize_xof();
    let mut raw = vec![0u8; len.div_ceil(2)];
    xof.read_exact(&mut raw).unwrap_or_default();
    let mut out = String::with_capacity(len);
    for b in raw {
        let _ = write!(out, "{b:02x}");
    }
    out.truncate(len);
    out
}

/// Deterministic binary bytes for `key`.
fn binary_payload(key: &str, len: usize) -> Vec<u8> {
    let mut xof = blake3::Hasher::new_derive_key(GENERATOR_VERSION)
        .update(key.as_bytes())
        .finalize_xof();
    let mut raw = vec![0u8; len];
    xof.read_exact(&mut raw).unwrap_or_default();
    raw
}

/// The test every Node method must pass: dependencies load and modules
/// agree with their contents.
fn test_js(spec: &Spec) -> String {
    let mut js = String::from("const assert = require(\"assert\");\n");
    for d in 0..spec.deps {
        let _ = writeln!(
            js,
            "assert.strictEqual(require(\"dep{d}\").files, {});",
            spec.dep_files
        );
    }
    for i in sample(spec.modules) {
        let _ = writeln!(
            js,
            "assert.strictEqual(require(\"./{}\"), \"{}\");",
            module_path(i).display(),
            payload(&format!("module {i}"), module_size(i))
        );
    }
    js.push_str("console.log(\"ok\");\n");
    js
}

/// The build every method runs in the in-graft workloads: reads every
/// module, writes one bundle per directory, and keeps a size-and-mtime
/// signature per directory in `dist/.cache.json` so a rebuild after a
/// one-file edit rewrites only that file's bundle.
const BUILD_JS: &str = r#"const fs = require("fs");
const path = require("path");
const cacheFile = path.join("dist", ".cache.json");
let cache = {};
try { cache = JSON.parse(fs.readFileSync(cacheFile, "utf8")); } catch {}
fs.mkdirSync("dist", { recursive: true });
const next = {};
let built = 0;
for (const dir of fs.readdirSync("src").sort()) {
  const files = fs.readdirSync(path.join("src", dir)).sort();
  let sig = "";
  for (const f of files) {
    const st = fs.statSync(path.join("src", dir, f));
    sig += `${f}:${st.size}:${st.mtimeMs};`;
  }
  next[dir] = sig;
  const out = path.join("dist", `${dir}.js`);
  if (cache[dir] === sig && fs.existsSync(out)) continue;
  let bundle = "";
  for (const f of files) {
    const src = fs.readFileSync(path.join("src", dir, f), "utf8");
    bundle += `exports[${JSON.stringify(f)}] = (function (module) {\n${src}\nreturn module.exports;\n})({});\n`;
  }
  fs.writeFileSync(out, bundle);
  built++;
}
fs.writeFileSync(cacheFile, JSON.stringify(next));
console.log(`built ${built} of ${Object.keys(next).length} bundles`);
"#;

fn sample(n: usize) -> impl Iterator<Item = usize> {
    let step = (n / 10).max(1);
    (0..n).step_by(step).take(10)
}

/// Payload size of module `i`: a fixed, repeating mix of 600 B, 3 KB, 8 KB
/// and 20 KB (mean ≈ 5.6 KB), like real source trees. Every size is above
/// btrfs's 2 KiB inline limit except the smallest, so data blocks (and
/// therefore reflinks) matter as they do in real repositories.
fn module_size(i: usize) -> usize {
    const MIX: [usize; 10] = [
        600, 3_000, 3_000, 3_000, 8_000, 8_000, 3_000, 600, 8_000, 20_000,
    ];
    MIX[i % MIX.len()]
}

fn module_path(i: usize) -> PathBuf {
    PathBuf::from(format!("src/d{:04}/m{i:06}.js", i / 100))
}

/// A plain tree file: 1 in 200 is 256 KiB (like an asset or generated
/// code), the rest follow the module mix.
fn tree_file_size(i: usize) -> usize {
    if i.is_multiple_of(200) {
        262_144
    } else {
        module_size(i)
    }
}

/// Where file `i` lives in a plain tree. With `depth > 0` it sits under that
/// many nested directories, 100 leaves with 100 files each.
fn tree_path(i: usize, depth: usize) -> PathBuf {
    let leaf = i / 100;
    let name = format!("f{i:06}.dat");
    if depth == 0 {
        PathBuf::from(format!("src/d{leaf:05}/{name}"))
    } else {
        let mut path = PathBuf::from("src");
        for level in 0..depth {
            path.push(format!("l{level:02}"));
        }
        path.push(format!("leaf{leaf:04}"));
        path.join(name)
    }
}

/// The path the edit-driven workloads touch in a plain tree.
fn tree_edited() -> PathBuf {
    PathBuf::from("src/d00000/f000000.dat")
}

/// The path the edit-driven workloads touch, whatever the kind.
#[must_use]
pub fn edited_path(spec: &Spec) -> PathBuf {
    match spec.kind {
        Kind::Node => PathBuf::from("src/d0000/m000000.js"),
        Kind::Rust => PathBuf::from("app/src/lib.rs"),
        Kind::Tree => tree_edited(),
    }
}

fn git(dir: &Path, args: &[&str]) -> anyhow::Result<()> {
    let status = crate::command("git", dir)
        .args(args)
        .env("GIT_AUTHOR_DATE", "2026-01-01T00:00:00Z")
        .env("GIT_COMMITTER_DATE", "2026-01-01T00:00:00Z")
        .status()
        .with_context(|| format!("running git {args:?}"))?;
    if !status.success() {
        bail!("git {args:?} failed in {}", dir.display());
    }
    Ok(())
}

fn write_dep(vendor: &Path, scratch: &Path, d: usize, files: usize) -> anyhow::Result<()> {
    let pkg = scratch.join(format!("dep{d}/package"));
    std::fs::create_dir_all(pkg.join("lib"))?;
    std::fs::write(
        pkg.join("package.json"),
        format!("{{\"name\":\"dep{d}\",\"version\":\"1.0.0\",\"main\":\"index.js\"}}\n"),
    )?;
    std::fs::write(
        pkg.join("index.js"),
        format!("module.exports = {{ files: {files} }};\n"),
    )?;
    for f in 2..files {
        std::fs::write(
            pkg.join(format!("lib/f{f:04}.js")),
            format!(
                "module.exports = \"{}\";\n",
                payload(&format!("dep {d} {f}"), 120)
            ),
        )?;
    }
    // Fixed mtimes and gzip -n make the tarball, and so the lockfile's
    // integrity hashes, reproducible.
    let epoch = std::time::UNIX_EPOCH + std::time::Duration::from_hours(490_896);
    for entry in walk(&pkg)? {
        std::fs::File::open(&entry)?.set_modified(epoch)?;
    }
    let tarball = vendor.join(format!("dep{d}-1.0.0.tgz"));
    let status = Command::new("sh")
        .arg("-c")
        .arg("tar -cf - package | gzip -n > \"$0\"")
        .arg(&tarball)
        .current_dir(scratch.join(format!("dep{d}")))
        .status()?;
    if !status.success() {
        bail!("packing {}", tarball.display());
    }
    Ok(())
}

fn walk(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    let mut out = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            out.extend(walk(&path)?);
        }
        out.push(path);
    }
    Ok(out)
}

/// Creates the fixture `spec` as a committed git repository at
/// `root/<name>`, reusing it if an identical one is already there.
///
/// # Errors
///
/// If any file, git or npm step fails.
pub fn ensure(root: &Path, spec: &Spec) -> anyhow::Result<PathBuf> {
    let dir = root.join(spec.name);
    let marker = format!("{GENERATOR_VERSION}\n{spec:?}\n");
    if std::fs::read_to_string(dir.join(".git").join(MARKER)).is_ok_and(|m| m == marker) {
        return Ok(dir);
    }
    if dir.exists() {
        std::fs::remove_dir_all(&dir)
            .with_context(|| format!("removing stale {}", dir.display()))?;
    }
    eprintln!(
        "graft-bench: generating fixture {} ({} {}, kind {})",
        spec.name,
        spec.modules,
        if spec.kind == Kind::Node {
            "modules"
        } else {
            "files"
        },
        spec.kind.name()
    );
    std::fs::create_dir_all(&dir)?;
    match spec.kind {
        Kind::Node => write_node(&dir, spec)?,
        Kind::Rust => write_rust(&dir, spec)?,
        Kind::Tree => write_tree(&dir, spec)?,
    }
    git(&dir, &["init", "-q", "-b", "main"])?;
    git(&dir, &["add", "-A"])?;
    git(
        &dir,
        &[
            "commit",
            "-q",
            "-m",
            &format!("bench fixture {}", spec.name),
        ],
    )?;
    std::fs::write(dir.join(".git").join(MARKER), marker)?;
    Ok(dir)
}

fn write_node(dir: &Path, spec: &Spec) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir.join("vendor"))?;
    let deps: Vec<String> = (0..spec.deps)
        .map(|d| format!("\"dep{d}\": \"file:vendor/dep{d}-1.0.0.tgz\""))
        .collect();
    std::fs::write(
        dir.join("package.json"),
        format!(
            "{{\n  \"name\": \"bench-{}\",\n  \"version\": \"1.0.0\",\n  \"private\": true,\n  \"scripts\": {{ \"build\": \"node build.js\", \"test\": \"node test.js\" }},\n  \"dependencies\": {{ {} }}\n}}\n",
            spec.name,
            deps.join(", ")
        ),
    )?;
    std::fs::write(dir.join(".gitignore"), "node_modules/\ndist/\n")?;
    std::fs::write(
        dir.join("graft.toml"),
        "[[layer]]\npath = \"node_modules\"\ninputs = [\"package.json\", \"package-lock.json\"]\nbuild = \"npm ci --offline --no-audit --no-fund --ignore-scripts\"\n",
    )?;
    std::fs::write(dir.join("test.js"), test_js(spec))?;
    std::fs::write(dir.join("build.js"), BUILD_JS)?;
    for i in 0..spec.modules {
        let path = dir.join(module_path(i));
        if i % 100 == 0 {
            std::fs::create_dir_all(path.parent().unwrap_or(dir))?;
        }
        std::fs::write(
            &path,
            format!(
                "module.exports = \"{}\";\n",
                payload(&format!("module {i}"), module_size(i))
            ),
        )?;
    }
    let scratch = scratch_dir(dir.parent().unwrap_or(dir))?;
    for d in 0..spec.deps {
        write_dep(&dir.join("vendor"), &scratch, d, spec.dep_files)?;
    }
    std::fs::remove_dir_all(&scratch)?;

    let status = crate::command("npm", dir)
        .args([
            "install",
            "--offline",
            "--no-audit",
            "--no-fund",
            "--ignore-scripts",
            "--package-lock-only",
        ])
        // Progress, not output: `graft-bench fixture` prints only the path.
        .stdout(std::process::Stdio::from(std::io::stderr()))
        .status()
        .context("running npm (is Node installed?)")?;
    if !status.success() {
        bail!(
            "npm install --package-lock-only failed for fixture {}",
            spec.name
        );
    }
    Ok(())
}

/// A Cargo workspace of `spec.modules` library crates and one `app` binary
/// that depends on all of them. No registry dependencies, so `cargo test`
/// builds offline.
fn write_rust(dir: &Path, spec: &Spec) -> anyhow::Result<()> {
    let crates = spec.modules.max(1);
    let mut members = vec!["\"app\"".to_owned()];
    for c in 0..crates {
        members.push(format!("\"crates/c{c:03}\""));
    }
    std::fs::write(
        dir.join("Cargo.toml"),
        format!(
            "[workspace]\nresolver = \"3\"\nmembers = [{}]\n\n[workspace.package]\nedition = \"2024\"\nversion = \"0.1.0\"\n",
            members.join(", ")
        ),
    )?;
    std::fs::write(dir.join(".gitignore"), "target/\nCargo.lock\n")?;
    std::fs::write(
        dir.join("Cargo.lock"),
        "# ignored: generated by the first build\n",
    )?;
    let mut uses = String::new();
    let mut sum = String::new();
    for c in 0..crates {
        let crate_dir = dir.join(format!("crates/c{c:03}"));
        std::fs::create_dir_all(crate_dir.join("src"))?;
        std::fs::write(
            crate_dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"c{c:03}\"\nedition.workspace = true\nversion.workspace = true\n"
            ),
        )?;
        let mut lib = format!("pub const CRATE: u64 = {c};\npub fn value() -> u64 {{ {c} }}\n");
        for m in 0..8 {
            let _ = writeln!(lib, "pub mod m{m};");
            std::fs::write(
                crate_dir.join(format!("src/m{m}.rs")),
                format!(
                    "// {}\npub fn f() -> u64 {{ {m} }}\n",
                    payload(&format!("rust c{c} m{m}"), 200)
                ),
            )?;
        }
        std::fs::write(crate_dir.join("src/lib.rs"), lib)?;
        let _ = writeln!(uses, "use c{c:03} as k{c:03};");
        let _ = write!(sum, " + k{c:03}::value()");
    }
    std::fs::create_dir_all(dir.join("app/src"))?;
    std::fs::create_dir_all(dir.join("app/tests"))?;
    std::fs::write(
        dir.join("app/Cargo.toml"),
        format!(
            "[package]\nname = \"app\"\nedition.workspace = true\nversion.workspace = true\n\n[dependencies]\n{}",
            (0..crates).fold(String::new(), |mut deps, c| {
                let _ = writeln!(deps, "c{c:03} = {{ path = \"../crates/c{c:03}\" }}");
                deps
            })
        ),
    )?;
    std::fs::write(
        dir.join("app/src/lib.rs"),
        format!("{uses}\n/// Sum of every crate's value.\npub fn total() -> u64 {{ 0{sum} }}\n"),
    )?;
    std::fs::write(
        dir.join("app/src/main.rs"),
        "fn main() {\n    println!(\"{}\", app::total());\n}\n",
    )?;
    std::fs::write(
        dir.join("app/tests/smoke.rs"),
        format!(
            "#[test]\nfn sums() {{\n    assert_eq!(app::total(), {});\n}}\n",
            (0..crates).sum::<usize>()
        ),
    )?;
    Ok(())
}

fn write_tree(dir: &Path, spec: &Spec) -> anyhow::Result<()> {
    std::fs::write(dir.join(".gitignore"), "bench-writes/\n")?;
    for i in 0..spec.modules {
        let path = dir.join(tree_path(i, spec.depth));
        if i % 100 == 0 {
            std::fs::create_dir_all(path.parent().unwrap_or(dir))?;
        }
        std::fs::write(
            &path,
            format!(
                "// {}\n{}",
                i,
                payload(&format!("tree file {i}"), tree_file_size(i))
            ),
        )?;
    }
    for b in 0..spec.binaries {
        let assets = dir.join("assets");
        std::fs::create_dir_all(&assets)?;
        std::fs::write(
            assets.join(format!("bin-{b:02}.bin")),
            binary_payload(&format!("binary {b}"), spec.binary_bytes),
        )?;
    }
    Ok(())
}

fn scratch_dir(root: &Path) -> anyhow::Result<PathBuf> {
    let dir = root.join(format!(".scratch-{}", std::process::id()));
    if dir.exists() {
        std::fs::remove_dir_all(&dir)?;
    }
    std::fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Tracked files in a fixture, as the summary reports them.
#[must_use]
pub fn tracked_files(spec: &Spec) -> usize {
    match spec.kind {
        // package.json, package-lock.json, .gitignore, graft.toml, test.js,
        // build.js
        Kind::Node => spec.modules + spec.deps + 6,
        // Root Cargo.toml and .gitignore, the app's manifest, lib, main and
        // test, and each crate's manifest, lib and 8 modules.
        Kind::Rust => 4 + spec.modules * 10,
        // .gitignore, the tree's files and its binary assets.
        Kind::Tree => 1 + spec.modules + spec.binaries,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_is_deterministic_and_sized() {
        assert_eq!(payload("a", 10), payload("a", 10));
        assert_ne!(payload("a", 10), payload("b", 10));
        assert_eq!(payload("a", 7).len(), 7);
        assert!(payload("a", 64).bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(binary_payload("a", 33), binary_payload("a", 33));
        assert_ne!(binary_payload("a", 33), binary_payload("b", 33));
    }

    #[test]
    fn fixtures_match_the_program_sizes() {
        let files = |n| tracked_files(&spec(n).unwrap());
        assert!((900..=1_200).contains(&files("small")));
        assert!((19_000..=21_000).contains(&files("medium")));
        assert!((190_000..=210_000).contains(&files("large")));
        assert!((1_000..=1_200).contains(&files("tree-1k")));
        assert!((9_500..=10_100).contains(&files("tree-10k")));
        assert!((99_500..=100_100).contains(&files("tree-100k")));
        assert!((240..=260).contains(&files("rust")));
        assert!(spec("huge").is_err());
    }

    #[test]
    fn module_paths_spread_over_directories() {
        assert_eq!(module_path(0), Path::new("src/d0000/m000000.js"));
        assert_eq!(module_path(199_999), Path::new("src/d1999/m199999.js"));
        assert_eq!(sample(1000).count(), 10);
    }

    #[test]
    fn deep_trees_nest() {
        let p = tree_path(250, 40);
        // src, 40 levels, one leaf directory, the file.
        assert_eq!(p.components().count(), 1 + 40 + 1 + 1);
        assert_eq!(tree_path(0, 0), Path::new("src/d00000/f000000.dat"));
    }

    #[test]
    fn generated_fixtures_are_byte_identical() {
        let dir = tempfile::tempdir().unwrap();
        let spec = Spec {
            kind: Kind::Tree,
            modules: 50,
            binaries: 1,
            binary_bytes: 1024,
            ..spec("tree-1k").unwrap()
        };
        let digest = |root: &Path| -> Vec<String> {
            let mut sums = Vec::new();
            for entry in walk(root).unwrap() {
                if entry.starts_with(root.join(".git")) || entry.is_dir() {
                    continue;
                }
                let bytes = std::fs::read(&entry).unwrap();
                sums.push(format!(
                    "{}:{}",
                    entry.strip_prefix(root).unwrap().display(),
                    blake3::hash(&bytes)
                ));
            }
            sums.sort();
            sums
        };
        let a = ensure(dir.path(), &spec).unwrap();
        let b = ensure(&dir.path().join("again"), &spec).unwrap();
        assert_eq!(digest(&a), digest(&b));
    }
}
