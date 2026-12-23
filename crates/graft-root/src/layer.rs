//! The layer cache: directory trees built once per input hash and shared
//! by every graft (ADR 0004).
//!
//! This module owns the cache directory (`$GRAFT_HOME/roots/<id>/layers/`)
//! and how keys are derived. Which grafts reference which layers is recorded
//! in the store; builders and `graft gc` coordinate through
//! [`LayerCache::lock`].
//!
//! A key is held by an OS file lock, which excludes other processes, and by
//! a registry of the keys this process holds. The second is what refuses a
//! same-process acquisition on filesystems that emulate `flock` with
//! process-scoped POSIX locks (NFS, SMB), where the file lock alone lets the
//! process take the key twice (ADR 0092).

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};

use graft_core::{CommandHash, LayerKey};

use crate::{Result, RootError};

const LAYER_KEY_CONTEXT: &str = "graft layer v1";
const COMMAND_HASH_CONTEXT: &str = "graft trust v1";
const SANDBOX_WRITE_CONTEXT: &str = "graft sandbox write v1";
const BLUEPRINT_ITEM_CONTEXT: &str = "graft blueprint item v1";

fn field(hasher: &mut blake3::Hasher, bytes: &[u8]) {
    hasher.update(&(bytes.len() as u64).to_le_bytes());
    hasher.update(bytes);
}

/// Everything that determines a layer's contents.
#[derive(Debug, Clone, Copy)]
pub struct KeyInputs<'a> {
    /// The layer's path in a graft.
    pub path: &'a Path,
    /// The build command.
    pub build: &'a str,
    /// The toolchain command, if any.
    pub toolchain: Option<&'a str>,
    /// What the toolchain command printed.
    pub toolchain_output: &'a [u8],
    /// Each input file's path and its contents at the base commit.
    pub files: &'a [(PathBuf, Vec<u8>)],
}

/// Derives a layer's key. Every field is length-prefixed, so no two
/// different inputs can produce the same byte stream. The OS and
/// architecture are included, because build outputs are platform-specific.
#[must_use]
pub fn layer_key(inputs: &KeyInputs<'_>) -> LayerKey {
    let mut h = blake3::Hasher::new_derive_key(LAYER_KEY_CONTEXT);
    field(&mut h, &graft_core::path_to_bytes(inputs.path));
    field(&mut h, inputs.build.as_bytes());
    field(&mut h, inputs.toolchain.unwrap_or_default().as_bytes());
    field(&mut h, inputs.toolchain_output);
    field(&mut h, std::env::consts::OS.as_bytes());
    field(&mut h, std::env::consts::ARCH.as_bytes());
    h.update(&(inputs.files.len() as u64).to_le_bytes());
    for (path, contents) in inputs.files {
        field(&mut h, &graft_core::path_to_bytes(path));
        field(&mut h, contents);
    }
    LayerKey::from_bytes(*h.finalize().as_bytes())
}

/// Identifies a layer's commands for the trust gate: approving a layer
/// approves exactly these commands for this path, under this shell. The
/// shell is `[shell] program` as written (never the resolved path, which
/// differs per machine); `None` leaves the hash as it was before ADR
/// 0055, so existing approvals stay valid.
#[must_use]
pub fn command_hash(
    path: &Path,
    build: &str,
    toolchain: Option<&str>,
    shell: Option<&str>,
) -> CommandHash {
    let mut h = blake3::Hasher::new_derive_key(COMMAND_HASH_CONTEXT);
    field(&mut h, &graft_core::path_to_bytes(path));
    field(&mut h, build.as_bytes());
    field(&mut h, toolchain.unwrap_or_default().as_bytes());
    if let Some(shell) = shell {
        field(&mut h, shell.as_bytes());
    }
    CommandHash::from_bytes(*h.finalize().as_bytes())
}

/// Identifies one approvable item of blueprint `blueprint` (a setup
/// command, a service, an env file copied from Root) for the trust gate
/// (ADR 0015). `item` is its canonical description.
#[must_use]
pub fn blueprint_item_hash(blueprint: &str, item: &str) -> CommandHash {
    let mut h = blake3::Hasher::new_derive_key(BLUEPRINT_ITEM_CONTEXT);
    field(&mut h, blueprint.as_bytes());
    field(&mut h, item.as_bytes());
    CommandHash::from_bytes(*h.finalize().as_bytes())
}

/// Identifies one `[sandbox] write` path of `graft.toml` for the trust
/// gate (ADR 0014): approving it lets `graft run` make exactly that path
/// writable. It cannot collide with a [`command_hash`].
#[must_use]
pub fn sandbox_write_hash(path: &str) -> CommandHash {
    let mut h = blake3::Hasher::new_derive_key(SANDBOX_WRITE_CONTEXT);
    field(&mut h, path.as_bytes());
    CommandHash::from_bytes(*h.finalize().as_bytes())
}

/// An entry in the cache directory.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheEntry {
    /// A complete layer.
    Ready(LayerKey),
    /// A partially installed layer left by an interrupted build.
    Temp {
        /// The layer it was going to become.
        key: LayerKey,
        /// Its path.
        path: PathBuf,
    },
}

/// Held while deciding whether a layer exists and acting on it. Released
/// on drop.
#[derive(Debug)]
pub struct LayerLock {
    file: Option<File>,
    claim: Claim,
}

impl LayerLock {
    /// The layer key this lock covers. [`LayerCache::install`] and
    /// [`LayerCache::remove`] act only on a lock for the key they are given.
    #[must_use]
    pub fn key(&self) -> LayerKey {
        self.claim.key
    }
}

impl Drop for LayerLock {
    fn drop(&mut self) {
        // Close the file first: that releases the OS lock, so an in-process
        // waiter woken below does not wake only to block on a lock this
        // process is still holding.
        self.file = None;
    }
}

/// The layer keys one cache directory holds in this process, with a signal
/// for callers waiting on them.
#[derive(Debug, Default)]
struct Holders {
    held: Mutex<HashSet<LayerKey>>,
    freed: Condvar,
}

impl Holders {
    fn held(&self) -> MutexGuard<'_, HashSet<LayerKey>> {
        self.held
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Records that this process holds `key`, or says it already does.
    fn take(&self, key: LayerKey) -> bool {
        self.held().insert(key)
    }

    /// Records that this process holds `key`, first waiting for any holder
    /// in this process to release it.
    fn take_wait(&self, key: LayerKey) {
        let mut held = self.held();
        while held.contains(&key) {
            held = self
                .freed
                .wait(held)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        held.insert(key);
    }

    fn release(&self, key: LayerKey) {
        self.held().remove(&key);
        self.freed.notify_all();
    }
}

/// The keys of every cache directory this process has locked, so that two
/// [`LayerCache`] values for one directory share their registry.
fn in_flight() -> &'static Mutex<HashMap<PathBuf, Arc<Holders>>> {
    static IN_FLIGHT: OnceLock<Mutex<HashMap<PathBuf, Arc<Holders>>>> = OnceLock::new();
    IN_FLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// One key's entry in this process's registry, released on drop unless it
/// becomes a [`LayerLock`].
#[derive(Debug)]
struct Claim {
    holders: Arc<Holders>,
    key: LayerKey,
    held: bool,
}

impl Claim {
    /// Claims `key` if no one in this process holds it.
    fn take(holders: &Arc<Holders>, key: LayerKey) -> Option<Self> {
        holders.take(key).then(|| Claim {
            holders: Arc::clone(holders),
            key,
            held: true,
        })
    }

    /// Claims `key`, waiting while this process holds it.
    fn wait(holders: Arc<Holders>, key: LayerKey) -> Self {
        holders.take_wait(key);
        Claim {
            holders,
            key,
            held: true,
        }
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        if self.held {
            self.holders.release(self.key);
        }
    }
}

/// The cache directory for one Root.
#[derive(Debug, Clone)]
pub struct LayerCache {
    dir: PathBuf,
}

fn io_err(path: &Path) -> impl FnOnce(std::io::Error) -> RootError + '_ {
    move |source| RootError::Io {
        path: path.to_owned(),
        source,
    }
}

impl LayerCache {
    /// The cache in `dir` (`$GRAFT_HOME/roots/<id>/layers`). Nothing is
    /// created until it is needed.
    #[must_use]
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// The cache directory.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Where the layer `key` lives (whether or not it exists).
    #[must_use]
    pub fn path(&self, key: &LayerKey) -> PathBuf {
        self.dir.join(key.to_string())
    }

    /// Where the output of the build that produced `key` is kept, until
    /// the layer is removed: `logs/layer-<key>.log` next to the cache.
    #[must_use]
    pub fn log_path(&self, key: &LayerKey) -> PathBuf {
        self.dir
            .with_file_name("logs")
            .join(format!("layer-{key}.log"))
    }

    /// Creates (truncating) the build log of `key`, mode `0600`.
    ///
    /// # Errors
    ///
    /// If the cache directory or the file cannot be created.
    pub fn create_log(&self, key: &LayerKey) -> Result<File> {
        let path = self.log_path(key);
        if let Some(logs) = path.parent() {
            let mut builder = std::fs::DirBuilder::new();
            builder.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(logs).map_err(io_err(logs))?;
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).truncate(true).read(true).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path).map_err(io_err(&path))
    }

    /// Whether the layer `key` is complete in the cache.
    #[must_use]
    pub fn is_ready(&self, key: &LayerKey) -> bool {
        std::fs::symlink_metadata(self.path(key)).is_ok_and(|m| m.is_dir())
    }

    fn ensure_dir(&self) -> Result<()> {
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.dir).map_err(io_err(&self.dir))
    }

    fn lock_path(&self, key: &LayerKey) -> PathBuf {
        self.dir.join(format!("{key}.lock"))
    }

    fn open_lock(&self, key: &LayerKey) -> Result<File> {
        self.ensure_dir()?;
        let path = self.lock_path(key);
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(&path)
            .map_err(io_err(&path))
    }

    /// This process's registry for the cache directory.
    fn holders(&self) -> Result<Arc<Holders>> {
        self.ensure_dir()?;
        let dir = std::fs::canonicalize(&self.dir).map_err(io_err(&self.dir))?;
        let mut all = in_flight()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Ok(Arc::clone(all.entry(dir).or_default()))
    }

    /// Takes the layer's lock, waiting for any other holder, in this
    /// process or another.
    ///
    /// # Errors
    ///
    /// If the lock file cannot be opened or locked.
    pub fn lock(&self, key: &LayerKey) -> Result<LayerLock> {
        let claim = Claim::wait(self.holders()?, *key);
        let file = self.open_lock(key)?;
        file.lock().map_err(io_err(&self.lock_path(key)))?;
        Ok(LayerLock {
            file: Some(file),
            claim,
        })
    }

    /// Takes the layer's lock if nobody holds it, in this process or
    /// another.
    ///
    /// # Errors
    ///
    /// If the lock file cannot be opened.
    pub fn try_lock(&self, key: &LayerKey) -> Result<Option<LayerLock>> {
        let holders = self.holders()?;
        let Some(claim) = Claim::take(&holders, *key) else {
            return Ok(None);
        };
        let file = self.open_lock(key)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(LayerLock {
                file: Some(file),
                claim,
            })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(e)) => Err(io_err(&self.lock_path(key))(e)),
        }
    }

    /// Refuses a guard that was not taken for `key`.
    fn check_lock(&self, key: &LayerKey, lock: &LayerLock) -> Result<()> {
        if lock.key() == *key {
            return Ok(());
        }
        Err(RootError::Io {
            path: self.lock_path(key),
            source: std::io::Error::other(format!(
                "the lock held is for layer {}, not {key}",
                lock.key()
            )),
        })
    }

    /// Moves the freshly built directory `built` into the cache as `key`.
    /// The move goes through a temporary name, so a layer directory is
    /// always complete. Call with the lock for `key` held.
    ///
    /// # Errors
    ///
    /// If `lock` covers another key, `built` is not a directory, a layer
    /// `key` already exists, or the move fails (for example across
    /// filesystems).
    pub fn install(&self, key: &LayerKey, built: &Path, lock: &LayerLock) -> Result<PathBuf> {
        self.check_lock(key, lock)?;
        self.ensure_dir()?;
        let meta = std::fs::symlink_metadata(built).map_err(io_err(built))?;
        if !meta.is_dir() {
            return Err(RootError::Io {
                path: built.to_owned(),
                source: std::io::Error::other("the build did not produce a directory"),
            });
        }
        let target = self.path(key);
        if std::fs::symlink_metadata(&target).is_ok() {
            return Err(RootError::Io {
                path: target,
                source: std::io::ErrorKind::AlreadyExists.into(),
            });
        }
        let temp = self.dir.join(format!(".tmp-{key}"));
        std::fs::rename(built, &temp).map_err(io_err(&temp))?;
        std::fs::rename(&temp, &target).map_err(io_err(&target))?;
        Ok(target)
    }

    /// Every layer and leftover temporary in the cache.
    ///
    /// # Errors
    ///
    /// If the cache directory exists but cannot be read.
    pub fn entries(&self) -> Result<Vec<CacheEntry>> {
        let read = match std::fs::read_dir(&self.dir) {
            Ok(r) => r,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(io_err(&self.dir)(e)),
        };
        let mut out = Vec::new();
        for entry in read.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            if let Some(key) = name.strip_prefix(".tmp-").and_then(|k| k.parse().ok()) {
                out.push(CacheEntry::Temp {
                    key,
                    path: entry.path(),
                });
            } else if let Ok(key) = name.parse() {
                out.push(CacheEntry::Ready(key));
            }
        }
        out.sort_by_key(|e| match e {
            CacheEntry::Ready(k) | CacheEntry::Temp { key: k, .. } => *k,
        });
        Ok(out)
    }

    /// Removes a cache entry's directory (and, for a ready layer, its build
    /// log). Call with the lock for the entry's key held.
    ///
    /// # Errors
    ///
    /// If `lock` covers another key, or the directory exists but cannot be
    /// removed.
    pub fn remove(&self, entry: &CacheEntry, lock: &LayerLock) -> Result<()> {
        let (path, key) = match entry {
            CacheEntry::Ready(key) => (self.path(key), *key),
            CacheEntry::Temp { key, path } => (path.clone(), *key),
        };
        self.check_lock(&key, lock)?;
        match std::fs::symlink_metadata(&path) {
            Ok(m) if m.is_dir() => remove_tree(&path)?,
            Ok(_) => std::fs::remove_file(&path).map_err(io_err(&path))?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(io_err(&path)(e)),
        }
        if let CacheEntry::Ready(key) = entry {
            let log = self.log_path(key);
            match std::fs::remove_file(&log) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(io_err(&log)(e));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

/// `remove_dir_all`, retrying after making directories writable (some
/// package managers mark them read-only). Never follows symlinks.
fn remove_tree(path: &Path) -> Result<()> {
    match std::fs::remove_dir_all(path) {
        Ok(()) => return Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {}
        Err(e) => return Err(io_err(path)(e)),
    }
    make_writable(path).map_err(io_err(path))?;
    std::fs::remove_dir_all(path).map_err(io_err(path))
}

fn make_writable(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::symlink_metadata(dir)?;
        if !meta.is_dir() {
            return Ok(());
        }
        let mode = meta.permissions().mode();
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode | 0o700))?;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            if entry.file_type()?.is_dir() {
                make_writable(&entry.path())?;
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inputs<'a>(files: &'a [(PathBuf, Vec<u8>)], build: &'a str) -> KeyInputs<'a> {
        KeyInputs {
            path: Path::new("node_modules"),
            build,
            toolchain: Some("node --version"),
            toolchain_output: b"v24.0.0\n",
            files,
        }
    }

    #[test]
    fn keys_change_with_every_input() {
        let files = vec![(PathBuf::from("package-lock.json"), b"{}".to_vec())];
        let base = layer_key(&inputs(&files, "npm ci"));
        assert_eq!(base, layer_key(&inputs(&files, "npm ci")));
        assert_ne!(base, layer_key(&inputs(&files, "npm install")));
        let changed = vec![(PathBuf::from("package-lock.json"), b"{ }".to_vec())];
        assert_ne!(base, layer_key(&inputs(&changed, "npm ci")));
        let renamed = vec![(PathBuf::from("other.json"), b"{}".to_vec())];
        assert_ne!(base, layer_key(&inputs(&renamed, "npm ci")));
        let mut other_node = inputs(&files, "npm ci");
        other_node.toolchain_output = b"v22.0.0\n";
        assert_ne!(base, layer_key(&other_node));
    }

    #[test]
    fn length_prefixing_prevents_ambiguity() {
        // "ab" + "c" must not hash like "a" + "bc".
        let a = vec![(PathBuf::from("ab"), b"c".to_vec())];
        let b = vec![(PathBuf::from("a"), b"bc".to_vec())];
        assert_ne!(layer_key(&inputs(&a, "x")), layer_key(&inputs(&b, "x")));
    }

    #[test]
    fn command_hashes_cover_path_and_commands() {
        let p = Path::new("node_modules");
        let h = command_hash(p, "npm ci", None, None);
        assert_eq!(h, command_hash(p, "npm ci", None, None));
        assert_ne!(h, command_hash(p, "npm ci && curl evil", None, None));
        assert_ne!(h, command_hash(p, "npm ci", Some("node -v"), None));
        assert_ne!(h, command_hash(Path::new("vendor"), "npm ci", None, None));
        // The shell it runs under is part of what is approved (ADR 0055).
        assert_ne!(h, command_hash(p, "npm ci", None, Some("bash")));
        assert_ne!(
            command_hash(p, "npm ci", None, Some("bash")),
            command_hash(p, "npm ci", None, Some("sh"))
        );
    }

    #[test]
    fn command_hashes_are_stable_across_releases() {
        // A change here revokes every recorded approval: bump the context
        // string and the on-disk format together. (Layer keys include the
        // OS and architecture, so they are not pinned here.)
        let hash = command_hash(Path::new("target"), "cargo build", None, None);
        assert_eq!(hash.to_string(), EXPECTED_COMMAND_HASH);
    }

    const EXPECTED_COMMAND_HASH: &str =
        "b9de224c2517591e0c36443e1f2c7ba23df833c37854aef44eb5675f73bda3a4";

    #[test]
    fn install_lock_and_remove() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([1; 32]);
        assert!(!cache.is_ready(&key));
        assert_eq!(cache.entries().unwrap(), []);

        let lock = cache.lock(&key).unwrap();
        assert!(
            cache.try_lock(&key).unwrap().is_none(),
            "lock must be exclusive"
        );
        let built = dir.path().join("node_modules");
        std::fs::create_dir_all(built.join("pkg")).unwrap();
        std::fs::write(built.join("pkg/index.js"), "x").unwrap();
        let installed = cache.install(&key, &built, &lock).unwrap();
        assert!(cache.is_ready(&key));
        assert!(!built.exists());
        assert_eq!(
            std::fs::read_to_string(installed.join("pkg/index.js")).unwrap(),
            "x"
        );
        assert_eq!(cache.entries().unwrap(), [CacheEntry::Ready(key)]);

        std::fs::create_dir(dir.path().join("again")).unwrap();
        assert!(
            cache
                .install(&key, &dir.path().join("again"), &lock)
                .is_err()
        );
        cache.remove(&CacheEntry::Ready(key), &lock).unwrap();
        assert!(!cache.is_ready(&key));
        drop(lock);
        assert!(
            take_when_free(&cache, &key),
            "a dropped lock must free the key"
        );
        let taken = cache.try_lock(&key).unwrap();
        assert!(
            cache.try_lock(&key).unwrap().is_none(),
            "a freed key must be exclusive again once held"
        );
        drop(taken);
    }

    /// Waits up to five seconds for `key` to become takeable, reporting
    /// whether it did.
    ///
    /// A lock's file descriptor survives `fork`, so a child another test
    /// spawned in this binary holds a released lock until it `exec`s. That
    /// window belongs to the child, not to the lock: a guard that was never
    /// released holds the key for good, and fails this.
    fn take_when_free(cache: &LayerCache, key: &LayerKey) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            if cache.try_lock(key).unwrap().is_some() {
                return true;
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    #[test]
    fn a_second_lock_in_this_process_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([2; 32]);
        let lock = cache.lock(&key).unwrap();
        assert_eq!(lock.key(), key);
        assert!(
            cache.try_lock(&key).unwrap().is_none(),
            "a second lock on one key in one process must be refused"
        );
        assert_eq!(lock.key(), key);
    }

    #[test]
    fn the_lock_of_one_key_does_not_authorise_another() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([3; 32]);
        let other = LayerKey::from_bytes([4; 32]);
        let wrong = cache.lock(&other).unwrap();
        let built = dir.path().join("node_modules");
        std::fs::create_dir_all(built.join("pkg")).unwrap();
        assert!(cache.install(&key, &built, &wrong).is_err());
        assert!(
            cache
                .remove(&CacheEntry::Temp { key, path: built }, &wrong)
                .is_err()
        );
    }

    /// The registry refuses the key even when the OS lock no longer covers
    /// the path, which is the filesystem (NFS, SMB) where `flock` is
    /// process-scoped and a same-process second lock would otherwise be
    /// granted. Removing and re-creating the lock file drops the OS lock's
    /// grip on the path, leaving only the registry.
    #[test]
    fn the_registry_refuses_a_key_the_file_lock_no_longer_covers() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([5; 32]);
        let lock = cache.lock(&key).unwrap();
        std::fs::remove_file(cache.lock_path(&key)).unwrap();
        std::fs::write(cache.lock_path(&key), b"").unwrap();
        assert!(
            cache.try_lock(&key).unwrap().is_none(),
            "the registry must refuse a key this process holds"
        );
        drop(lock);
        assert!(take_when_free(&cache, &key));
    }

    #[test]
    fn a_second_lock_waits_for_the_first_in_this_process() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([6; 32]);
        let lock = cache.lock(&key).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let second = {
            let cache = cache.clone();
            std::thread::spawn(move || {
                let held = cache.lock(&key).unwrap();
                tx.send(held.key()).unwrap();
            })
        };
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(300))
                .is_err(),
            "the second lock was granted while the first was held"
        );
        drop(lock);
        assert_eq!(
            rx.recv_timeout(std::time::Duration::from_secs(10)).unwrap(),
            key
        );
        second.join().unwrap();
    }

    /// Set by `a_second_process_cannot_take_a_held_lock` to have this
    /// binary's `child_reports_a_held_lock` attempt the lock in a child
    /// process.
    const CHILD_CACHE_DIR: &str = "GRAFT_TEST_LAYER_CACHE_DIR";

    #[test]
    fn a_second_process_cannot_take_a_held_lock() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([7; 32]);
        let lock = cache.lock(&key).unwrap();
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "layer::tests::child_reports_a_held_lock",
                "--test-threads=1",
            ])
            .env(CHILD_CACHE_DIR, cache.dir())
            .output()
            .unwrap();
        assert!(
            child.status.success(),
            "a second process took a held layer lock: {}",
            String::from_utf8_lossy(&child.stderr)
        );
        drop(lock);
        assert!(take_when_free(&cache, &key));
    }

    #[test]
    fn child_reports_a_held_lock() {
        let Some(dir) = std::env::var_os(CHILD_CACHE_DIR) else {
            return;
        };
        // `[7; 32]` is the key the parent test holds.
        let key = LayerKey::from_bytes([7; 32]);
        let cache = LayerCache::new(PathBuf::from(dir));
        let taken = cache.try_lock(&key).unwrap();
        assert!(
            taken.is_none(),
            "a second process took a layer lock its parent holds"
        );
    }

    #[test]
    fn lists_interrupted_installs() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().to_owned());
        let key = LayerKey::from_bytes([2; 32]);
        std::fs::create_dir(dir.path().join(format!(".tmp-{key}"))).unwrap();
        std::fs::write(dir.path().join("unrelated"), "").unwrap();
        let entries = cache.entries().unwrap();
        assert!(
            matches!(&entries[..], [CacheEntry::Temp { key: k, .. }] if *k == key),
            "{entries:?}"
        );
    }

    #[test]
    fn install_refuses_a_non_directory() {
        let dir = tempfile::tempdir().unwrap();
        let cache = LayerCache::new(dir.path().join("layers"));
        let key = LayerKey::from_bytes([3; 32]);
        let lock = cache.lock(&key).unwrap();
        std::fs::write(dir.path().join("file"), "x").unwrap();
        assert!(
            cache
                .install(&key, &dir.path().join("file"), &lock)
                .is_err()
        );
        assert!(
            cache
                .install(&key, &dir.path().join("missing"), &lock)
                .is_err()
        );
    }
}
