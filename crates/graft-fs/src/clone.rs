//! Cloning files with reflinks, falling back to copies.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use graft_root::graft::{Cloned, FileCloner};

use crate::sys;

/// What a [`ReflinkCloner`] did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CloneReport {
    /// Files created as reflinks (sharing data blocks).
    pub reflinked: u64,
    /// Files created as full copies.
    pub copied: u64,
    /// Bytes of the files cloned, as the plan that walked them sized them.
    pub bytes: u64,
    /// Why copies were used instead of reflinks, if they were.
    pub fallback: Option<String>,
}

/// What a [`ReflinkCloner`] is about to copy instead of reflinking, told
/// as soon as it knows (see [`ReflinkCloner::notify`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CopyNotice<'a> {
    /// Why it copies.
    pub reason: &'a str,
    /// Files it was asked to clone.
    pub files: u64,
    /// Their total size in bytes (approximate for a graft's checkout).
    pub bytes: u64,
}

/// A callback for [`CopyNotice`]s, shared by every cloner it is given to.
#[derive(Clone)]
pub struct CopyNotifier(std::sync::Arc<dyn Fn(&CopyNotice<'_>) + Send + Sync>);

impl CopyNotifier {
    /// A notifier calling `f`.
    pub fn new(f: impl Fn(&CopyNotice<'_>) + Send + Sync + 'static) -> Self {
        Self(std::sync::Arc::new(f))
    }
}

impl std::fmt::Debug for CopyNotifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CopyNotifier")
    }
}

/// Creates files as reflinks of their source. If the filesystem cannot
/// reflink, it switches to plain copies for the rest of its life and
/// records why, so callers can warn once.
#[derive(Debug, Default)]
pub struct ReflinkCloner {
    copy_only: AtomicBool,
    reflinked: AtomicU64,
    copied: AtomicU64,
    fallback: Mutex<Option<String>>,
    /// Files and bytes from [`FileCloner::will_clone`].
    planned: Mutex<Option<(u64, u64)>>,
    notify: Option<CopyNotifier>,
    notified: AtomicBool,
}

impl ReflinkCloner {
    /// A cloner that tries reflinks first.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// A cloner that only copies, because reflinks are known to be
    /// impossible for `reason`.
    #[must_use]
    pub fn copy_only(reason: impl Into<String>) -> Self {
        let cloner = Self::default();
        cloner.fall_back(reason.into());
        cloner
    }

    /// Tells `notifier` once, as soon as this cloner knows it will copy
    /// and how much (when [`FileCloner::will_clone`] has been called and
    /// reflinks failed or were never possible), before the copying starts.
    #[must_use]
    pub fn notify(mut self, notifier: CopyNotifier) -> Self {
        self.notify = Some(notifier);
        self
    }

    fn fall_back(&self, reason: String) {
        self.copy_only.store(true, Ordering::Relaxed);
        self.fallback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get_or_insert(reason);
        self.tell();
    }

    /// Calls the [`ReflinkCloner::notify`] callback the first time both
    /// the fallback reason and the planned work are known.
    fn tell(&self) {
        let Some(notify) = &self.notify else {
            return;
        };
        let planned = *self
            .planned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some((files, bytes)) = planned else {
            return;
        };
        let fallback = self
            .fallback
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        if let Some(reason) = fallback
            && !self.notified.swap(true, Ordering::Relaxed)
        {
            (notify.0)(&CopyNotice {
                reason: &reason,
                files,
                bytes,
            });
        }
    }

    /// What has been done so far.
    #[must_use]
    pub fn report(&self) -> CloneReport {
        CloneReport {
            reflinked: self.reflinked.load(Ordering::Relaxed),
            copied: self.copied.load(Ordering::Relaxed),
            bytes: self
                .planned
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .map_or(0, |(_, bytes)| bytes),
            fallback: self
                .fallback
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone(),
        }
    }
}

/// Opens `src` for reading without following a symlink at its path.
fn open_source(src: &Path) -> io::Result<std::fs::File> {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, libc::O_NOFOLLOW);
    opts.open(src)
}

/// Creates `dst` as a copy of `src` (never following a symlink at `dst`)
/// and returns it open.
fn copy_new(src: &Path, dst: &Path) -> io::Result<Cloned> {
    let from = open_source(src)?;
    let meta = from.metadata()?;
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(&mut opts, libc::O_NOFOLLOW);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, mode_bits(&meta));
    let to = opts.open(dst)?;
    let copied = sys::copy_range(&from, &to, meta.len())?;
    if copied != meta.len() {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            format!("{} shrank while being copied", src.display()),
        ));
    }
    set_mode(&to, &meta)?;
    Ok(Cloned {
        dest: to,
        source: from,
    })
}

/// The permission bits to give a copy of a file with `meta`.
#[cfg(unix)]
fn mode_bits(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt as _;
    meta.permissions().mode() & 0o7777
}

/// Gives the new file `to` the permissions of `meta`'s file, unless the
/// umask already let every bit through when it was created.
fn set_mode(to: &std::fs::File, meta: &std::fs::Metadata) -> io::Result<()> {
    #[cfg(unix)]
    {
        let want = mode_bits(meta);
        if want & !sys::process_umask() != want {
            to.set_permissions(meta.permissions())?;
        }
    }
    #[cfg(not(unix))]
    let _ = (to, meta);
    Ok(())
}

impl FileCloner for ReflinkCloner {
    fn will_clone(&self, files: u64, bytes: u64) {
        *self
            .planned
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((files, bytes));
        self.tell();
    }

    fn clone_file(&self, src: &Path, dst: &Path) -> io::Result<Cloned> {
        if !self.copy_only.load(Ordering::Relaxed) {
            let source = open_source(src)?;
            let meta = source.metadata()?;
            match sys::reflink(src, &source, dst, mode_bits(&meta)) {
                Ok(created) => {
                    // FICLONE copies data only, clonefile copies the mode.
                    set_mode(&created, &meta)?;
                    self.reflinked.fetch_add(1, Ordering::Relaxed);
                    return Ok(Cloned {
                        dest: created,
                        source,
                    });
                }
                Err(e) if sys::is_unsupported(&e) => {
                    let fs = dst
                        .parent()
                        .and_then(|p| crate::filesystem_type(p).ok())
                        .map_or_else(|| "this filesystem".to_owned(), |f| f.name().to_owned());
                    self.fall_back(format!("{fs} does not support reflinks ({e})"));
                }
                Err(e) => return Err(e),
            }
        }
        let cloned = copy_new(src, dst)?;
        self.copied.fetch_add(1, Ordering::Relaxed);
        Ok(cloned)
    }
}

/// Recreates the tree at `src` as `dst` (which must not exist), creating
/// every regular file with `cloner` and copying symlinks as symlinks.
/// Directory permissions are applied after their contents exist, so
/// read-only directories (as some package managers create) work. Other file
/// types (sockets, FIFOs) are skipped.
///
/// Directories are created in one walk; files are then cloned on several
/// threads, because each reflink is a separate syscall that may also have to
/// write back the source's dirty data first (Phase 8 profile:
/// `bench/results/profiles/`).
///
/// # Errors
///
/// The first I/O error; `dst` may then be partially populated.
pub fn clone_tree(src: &Path, dst: &Path, cloner: &dyn FileCloner) -> io::Result<()> {
    let meta = std::fs::symlink_metadata(src)?;
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "{} is not a directory",
            src.display()
        )));
    }
    let mut plan = Plan::default();
    plan.dirs.push((dst.to_owned(), meta.permissions()));
    std::fs::create_dir(dst)?;
    walk(src, dst, &mut plan)?;
    cloner.will_clone(plan.files.len() as u64, plan.bytes);
    clone_files(&plan.files, cloner)?;
    // Deepest first, so a read-only parent is locked only after its
    // children are complete.
    for (dir, permissions) in plan.dirs.into_iter().rev() {
        std::fs::set_permissions(&dir, permissions)?;
    }
    Ok(())
}

#[derive(Default)]
struct Plan {
    /// Every directory created, parents before children, with the
    /// permissions to apply once it is populated.
    dirs: Vec<(PathBuf, std::fs::Permissions)>,
    /// Regular files to clone: (source, destination).
    files: Vec<(PathBuf, PathBuf)>,
    /// Total size of `files`.
    bytes: u64,
}

/// Creates `dst`'s subdirectories and symlinks from `src`, and lists its
/// files. Never follows a symlink.
fn walk(src: &Path, dst: &Path, plan: &mut Plan) -> io::Result<()> {
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let to = dst.join(entry.file_name());
        if kind.is_dir() {
            std::fs::create_dir(&to)?;
            plan.dirs.push((
                to.clone(),
                std::fs::symlink_metadata(entry.path())?.permissions(),
            ));
            walk(&entry.path(), &to, plan)?;
        } else if kind.is_file() {
            plan.bytes += entry.metadata()?.len();
            plan.files.push((entry.path(), to));
        } else if kind.is_symlink() {
            #[cfg(unix)]
            std::os::unix::fs::symlink(std::fs::read_link(entry.path())?, &to)?;
        } else {
            tracing::debug!(path = %entry.path().display(), "skipping special file in layer");
        }
    }
    Ok(())
}

/// Files per group ceiling, so one huge flat directory still spreads
/// across workers.
const FILES_PER_GROUP: usize = 256;

/// Splits `files` (in walk order, which keeps a directory's files
/// adjacent) into runs of at most [`FILES_PER_GROUP`] that stay inside one
/// destination directory.
///
/// Handing whole directories to a worker is what makes cloning fast on
/// filesystems that serialize dentry inserts per directory (ext4): threads
/// sharing a directory contend, and the copy loses most of the parallelism
/// it was given.
fn directory_groups(files: &[(PathBuf, PathBuf)]) -> Vec<std::ops::Range<usize>> {
    let parent = |i: usize| files[i].1.parent().map(Path::to_owned);
    let mut groups = Vec::new();
    let mut start = 0;
    for i in 1..=files.len() {
        if i == files.len() || i - start >= FILES_PER_GROUP || parent(i) != parent(start) {
            groups.push(start..i);
            start = i;
        }
    }
    groups
}

/// Clones every `(source, destination)` with `cloner` on up to 8 threads,
/// stopping at the first error.
fn clone_files(files: &[(PathBuf, PathBuf)], cloner: &dyn FileCloner) -> io::Result<()> {
    let groups = directory_groups(files);
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZero::get)
        .min(8)
        .min(groups.len().max(1));
    if workers == 1 {
        return files
            .iter()
            .try_for_each(|(from, to)| cloner.clone_file(from, to).map(drop));
    }
    let next = AtomicUsize::new(0);
    let failed = AtomicBool::new(false);
    let first_error: Mutex<Option<io::Error>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            let (next, failed, first_error, groups) = (&next, &failed, &first_error, &groups);
            scope.spawn(move || {
                while !failed.load(Ordering::Relaxed) {
                    let Some(range) = groups.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        return;
                    };
                    let mut stop = false;
                    for (from, to) in &files[range.clone()] {
                        if let Err(e) = cloner.clone_file(from, to) {
                            fail(failed, first_error, e);
                            stop = true;
                            break;
                        }
                    }
                    if stop {
                        return;
                    }
                }
            });
        }
    });
    match first_error
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
    {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Records the first clone failure so every worker stops.
fn fail(failed: &AtomicBool, first_error: &Mutex<Option<io::Error>>, e: io::Error) {
    failed.store(true, Ordering::Relaxed);
    first_error
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get_or_insert(e);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clones_trees_with_symlinks_and_read_only_dirs() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::create_dir_all(src.join("a/b")).unwrap();
        std::fs::write(src.join("a/b/f.js"), "f").unwrap();
        std::fs::write(src.join("top"), "t").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::os::unix::fs::symlink("a/b/f.js", src.join("link")).unwrap();
            std::fs::set_permissions(src.join("a"), std::fs::Permissions::from_mode(0o555))
                .unwrap();
        }
        let dst = dir.path().join("dst");
        let cloner = ReflinkCloner::new();
        clone_tree(&src, &dst, &cloner).unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("a/b/f.js")).unwrap(), "f");
        assert_eq!(std::fs::read_to_string(dst.join("top")).unwrap(), "t");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                std::fs::read_link(dst.join("link")).unwrap(),
                Path::new("a/b/f.js")
            );
            let mode = std::fs::metadata(dst.join("a"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o555);
            for d in [&src, &dst] {
                std::fs::set_permissions(d.join("a"), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
        // Writes to the clone never reach the source.
        std::fs::write(dst.join("top"), "changed").unwrap();
        assert_eq!(std::fs::read_to_string(src.join("top")).unwrap(), "t");
        assert!(
            clone_tree(&src, &dst, &cloner).is_err(),
            "dst must not exist"
        );
    }

    #[test]
    fn clones_or_copies_with_identical_contents_and_mode() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::write(&src, b"data").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o750)).unwrap();
        }
        let cloner = ReflinkCloner::new();
        cloner.clone_file(&src, &dir.path().join("dst")).unwrap();
        assert_eq!(std::fs::read(dir.path().join("dst")).unwrap(), b"data");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("dst"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o750);
        }
        let report = cloner.report();
        assert_eq!(report.reflinked + report.copied, 1);
        assert_eq!(report.fallback.is_some(), report.copied == 1);
    }

    #[test]
    fn copy_only_never_reflinks_and_explains_why() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::write(&src, b"data").unwrap();
        let cloner = ReflinkCloner::copy_only("different filesystems");
        cloner.clone_file(&src, &dir.path().join("a")).unwrap();
        cloner.clone_file(&src, &dir.path().join("b")).unwrap();
        let report = cloner.report();
        assert_eq!((report.reflinked, report.copied), (0, 2));
        assert_eq!(report.fallback.as_deref(), Some("different filesystems"));
    }

    type Seen = std::sync::Arc<Mutex<Vec<(String, u64, u64)>>>;

    /// Records every notice a cloner gives.
    fn recording() -> (Seen, CopyNotifier) {
        let seen = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sink = std::sync::Arc::clone(&seen);
        let notifier = CopyNotifier::new(move |n: &CopyNotice<'_>| {
            sink.lock()
                .unwrap()
                .push((n.reason.to_owned(), n.files, n.bytes));
        });
        (seen, notifier)
    }

    #[test]
    fn copy_only_notifies_once_with_the_planned_cost_before_copying() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir_all(src.join("d")).unwrap();
        std::fs::write(src.join("a"), b"12345").unwrap();
        std::fs::write(src.join("d/b"), b"678").unwrap();
        let (seen, notify) = recording();
        let cloner = ReflinkCloner::copy_only("different filesystems").notify(notify);
        assert!(seen.lock().unwrap().is_empty(), "nothing is known yet");
        clone_tree(&src, &tmp.path().join("dst"), &cloner).unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![("different filesystems".to_owned(), 2, 8)]
        );
        cloner.will_clone(5, 50);
        assert_eq!(seen.lock().unwrap().len(), 1, "told only once");
    }

    #[test]
    fn a_fallback_found_while_cloning_notifies_with_the_planned_cost() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        std::fs::write(&src, b"data").unwrap();
        let (seen, notify) = recording();
        let cloner = ReflinkCloner::new().notify(notify);
        cloner.will_clone(3, 12);
        assert!(seen.lock().unwrap().is_empty(), "reflinks may still work");
        cloner.fall_back("ext4 does not support reflinks".to_owned());
        cloner.clone_file(&src, &tmp.path().join("a")).unwrap();
        assert_eq!(
            *seen.lock().unwrap(),
            vec![("ext4 does not support reflinks".to_owned(), 3, 12)]
        );
    }

    #[test]
    fn refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::write(&src, b"data").unwrap();
        std::fs::write(dir.path().join("dst"), b"keep").unwrap();
        for cloner in [ReflinkCloner::new(), ReflinkCloner::copy_only("test")] {
            let err = cloner
                .clone_file(&src, &dir.path().join("dst"))
                .unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::AlreadyExists);
            assert_eq!(std::fs::read(dir.path().join("dst")).unwrap(), b"keep");
        }
    }

    /// Every file in `dir`, relative, with its contents and mode.
    fn snapshot(dir: &Path) -> Vec<(PathBuf, Vec<u8>, u32)> {
        use std::os::unix::fs::PermissionsExt;
        let mut out = Vec::new();
        let mut stack = vec![dir.to_owned()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap() {
                let p = e.unwrap().path();
                let meta = std::fs::symlink_metadata(&p).unwrap();
                let rel = p.strip_prefix(dir).unwrap().to_owned();
                let mode = meta.permissions().mode();
                if meta.is_dir() {
                    out.push((rel, Vec::new(), mode));
                    stack.push(p);
                } else if meta.is_symlink() {
                    let target = std::fs::read_link(&p).unwrap();
                    out.push((rel, target.into_os_string().into_encoded_bytes(), mode));
                } else {
                    out.push((rel, std::fs::read(&p).unwrap(), mode));
                }
            }
        }
        out.sort();
        out
    }

    #[cfg(unix)]
    #[test]
    fn clones_many_files_in_parallel_exactly() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        for d in 0..40 {
            let dir = src.join(format!("pkg{d}/lib"));
            std::fs::create_dir_all(&dir).unwrap();
            for f in 0..50 {
                std::fs::write(dir.join(format!("{f}.js")), format!("{d}/{f}")).unwrap();
            }
            std::os::unix::fs::symlink("lib/0.js", src.join(format!("pkg{d}/main.js"))).unwrap();
        }
        let exe = src.join("pkg1/lib/1.js");
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        // A read-only directory inside a read-only directory.
        for dir in ["pkg2/lib", "pkg2"] {
            std::fs::set_permissions(src.join(dir), std::fs::Permissions::from_mode(0o555))
                .unwrap();
        }
        let dst = tmp.path().join("dst");
        let cloner = ReflinkCloner::new();
        clone_tree(&src, &dst, &cloner).unwrap();
        assert_eq!(snapshot(&src), snapshot(&dst));
        let r = cloner.report();
        assert_eq!(r.reflinked + r.copied, 2000);
        for dir in [&src, &dst] {
            for d in ["pkg2", "pkg2/lib"] {
                std::fs::set_permissions(dir.join(d), std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
    }

    #[test]
    fn a_clone_reports_the_stat_of_the_file_it_created() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::write(&src, b"contents").unwrap();
        let dst = dir.path().join("dst");
        let cloner = ReflinkCloner::copy_only("test");
        let made = cloner.clone_file(&src, &dst).unwrap();
        let made_dest = made.dest.metadata().unwrap();
        assert_eq!(
            made_dest.len(),
            8,
            "the reported descriptor is the new file"
        );
        assert_eq!(
            made_dest.ino(),
            std::fs::metadata(&dst).unwrap().ino(),
            "and it is the file at the destination path"
        );
        assert_eq!(
            made.source.metadata().unwrap().ino(),
            std::fs::metadata(&src).unwrap().ino(),
            "the source descriptor is the file that was cloned"
        );
    }

    #[test]
    fn a_copy_keeps_a_permission_the_umask_would_have_cleared() {
        use std::os::unix::fs::PermissionsExt as _;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        std::fs::write(&src, b"secret").unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o600)).unwrap();
        let dst = dir.path().join("dst");
        let cloner = ReflinkCloner::copy_only("test");
        cloner.clone_file(&src, &dst).unwrap();
        let mode = std::fs::metadata(&dst).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "the copy is as private as its source");
    }

    #[test]
    fn groups_stay_inside_one_directory() {
        let files: Vec<(PathBuf, PathBuf)> = ["a/1", "a/2", "b/3", "c/d/4", "top"]
            .iter()
            .map(|p| (PathBuf::from(p), PathBuf::from(p)))
            .collect();
        let groups = directory_groups(&files);
        assert_eq!(
            groups.iter().map(std::ops::Range::len).sum::<usize>(),
            files.len()
        );
        for group in &groups {
            let first = files[group.start].1.parent();
            assert!(group.clone().all(|i| files[i].1.parent() == first));
        }
    }

    /// Fails on one file; every worker stops and the error is returned.
    struct FailsOn(PathBuf, AtomicU64);

    impl FileCloner for FailsOn {
        fn clone_file(&self, src: &Path, dst: &Path) -> io::Result<Cloned> {
            self.1.fetch_add(1, Ordering::Relaxed);
            if src == self.0 {
                return Err(io::Error::other("injected"));
            }
            copy_new(src, dst)
        }
    }

    #[test]
    fn stops_at_the_first_error_while_cloning_in_parallel() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir(&src).unwrap();
        for f in 0..5000 {
            std::fs::write(src.join(format!("{f}")), b"x").unwrap();
        }
        let first = std::fs::read_dir(&src)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let cloner = FailsOn(first, AtomicU64::new(0));
        let err = clone_tree(&src, &tmp.path().join("dst"), &cloner).unwrap_err();
        assert_eq!(err.to_string(), "injected");
        assert!(
            cloner.1.load(Ordering::Relaxed) < 5000,
            "workers did not stop"
        );
    }
}
