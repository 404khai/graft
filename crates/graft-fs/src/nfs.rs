//! The NFS adapter for [`GraftView`] and the mount lifecycle (macOS,
//! ADR 0009).
//!
//! Each mounted graft gets its own NFS version 3 server on `127.0.0.1` (from
//! `nfsserve`), mounted with the system's `mount_nfs`. Every NFS procedure
//! becomes a [`GraftView`] call. NFS version 3 has no open or close, so the first
//! write to a file opens a view handle for it, and the handle is released
//! (journaling the file) once the file has been idle for [`IDLE`], or when
//! [`Mounted::sync`] is called. A SETATTR that changes the size uses the
//! same handle, so a truncate and the writes after it are journaled once
//! (ADR 0023). `GRAFT_LOG=graft::nfs=debug` logs the time graftd spends in
//! each procedure (`scripts/profile-nfs-ops.sh`).

// The mount lifecycle below is compiled only on macOS; on Linux this
// module exists for its tests, which drive the procedure handlers.
#![cfg_attr(not(target_os = "macos"), allow(dead_code))]

use std::ffi::OsStr;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use nfsserve::nfs::{
    fattr3, fileid3, filename3, ftype3, nfspath3, nfsstat3, nfsstring, nfstime3, sattr3, set_gid3,
    set_mode3, set_mtime, set_size3, set_uid3, specdata3,
};
use nfsserve::tcp::{NFSTcp, NFSTcpListener};
use nfsserve::vfs::{DirEntry as NfsDirEntry, NFSFileSystem, ReadDirResult, VFSCapabilities};

use crate::nfs_handles::NfsHandles;
use crate::stats::{self, FsOp};
use crate::view::{Attr, Errno, GraftView, Ino, NodeKind, ROOT_INO};
use crate::virtual_backend::Unmounted;
use crate::write::{OpenMode, SetAttr};

/// How long a file must go without writes before it is journaled.
pub(crate) const IDLE: Duration = Duration::from_millis(500);

/// NFS client timeout, in tenths of a second, and retries: a dead server
/// turns into an error after about `timeo * (retrans + 1)`.
const TIMEO: u32 = 50;
const RETRANS: u32 = 3;

fn runtime() -> io::Result<&'static tokio::runtime::Runtime> {
    static RT: OnceLock<Result<tokio::runtime::Runtime, String>> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_name("graft-nfs")
            .enable_all()
            .build()
            .map_err(|e| e.to_string())
    })
    .as_ref()
    .map_err(|e| io::Error::other(e.clone()))
}

fn status(e: Errno) -> nfsstat3 {
    match e.0 {
        libc::EPERM => nfsstat3::NFS3ERR_PERM,
        libc::ENOENT => nfsstat3::NFS3ERR_NOENT,
        libc::EACCES => nfsstat3::NFS3ERR_ACCES,
        libc::EEXIST => nfsstat3::NFS3ERR_EXIST,
        libc::EXDEV => nfsstat3::NFS3ERR_XDEV,
        libc::ENOTDIR => nfsstat3::NFS3ERR_NOTDIR,
        libc::EISDIR => nfsstat3::NFS3ERR_ISDIR,
        libc::EINVAL => nfsstat3::NFS3ERR_INVAL,
        libc::EFBIG => nfsstat3::NFS3ERR_FBIG,
        libc::ENOSPC => nfsstat3::NFS3ERR_NOSPC,
        libc::EROFS => nfsstat3::NFS3ERR_ROFS,
        libc::ENAMETOOLONG => nfsstat3::NFS3ERR_NAMETOOLONG,
        libc::ENOTEMPTY => nfsstat3::NFS3ERR_NOTEMPTY,
        libc::ENOTSUP => nfsstat3::NFS3ERR_NOTSUPP,
        libc::EBADF => nfsstat3::NFS3ERR_BADHANDLE,
        // "Try again later": the client retries without timing out.
        libc::EAGAIN => nfsstat3::NFS3ERR_JUKEBOX,
        _ => nfsstat3::NFS3ERR_IO,
    }
}

fn time(t: SystemTime) -> nfstime3 {
    let d = t.duration_since(UNIX_EPOCH).unwrap_or_default();
    nfstime3 {
        seconds: u32::try_from(d.as_secs()).unwrap_or(u32::MAX),
        nseconds: d.subsec_nanos(),
    }
}

fn from_time(t: nfstime3) -> SystemTime {
    UNIX_EPOCH + Duration::new(u64::from(t.seconds), t.nseconds)
}

fn fattr(a: &Attr) -> fattr3 {
    fattr3 {
        ftype: match a.kind {
            NodeKind::Directory => ftype3::NF3DIR,
            NodeKind::File => ftype3::NF3REG,
            NodeKind::Symlink => ftype3::NF3LNK,
        },
        mode: u32::from(a.perm),
        nlink: a.nlink,
        uid: a.uid,
        gid: a.gid,
        size: a.size,
        used: a.blocks() * 512,
        rdev: specdata3::default(),
        fsid: 0,
        fileid: a.ino,
        atime: time(a.mtime),
        mtime: time(a.mtime),
        ctime: time(a.mtime),
    }
}

fn is_appledouble(n: &filename3) -> bool {
    n.0.starts_with(b"._")
}

fn name(n: &filename3) -> &OsStr {
    OsStr::from_bytes(&n.0)
}

/// Runs a blocking view call from the NFS handler for procedure `op`,
/// logging how long it took on the `graft::nfs` target at debug level
/// (`GRAFT_LOG=graft::nfs=debug` for graftd).
fn blocking<T>(op: &'static str, f: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let out = tokio::task::block_in_place(f);
    let us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    tracing::debug!(target: "graft::nfs", op, us, "timing");
    out
}

/// The NFS file system of one graft.
pub(crate) struct NfsFs {
    view: Arc<GraftView>,
    /// Files with an open write handle, one per inode (ADR 0061).
    writers: Mutex<NfsHandles>,
}

/// A write handle a procedure is using (ADR 0067). While it is held the
/// idle sweeper cannot take the handle, so the write it is landing is never
/// closed out from under it.
struct Writer<'a> {
    fs: &'a NfsFs,
    ino: Ino,
    fh: u64,
}

impl Writer<'_> {
    fn fh(&self) -> u64 {
        self.fh
    }
}

impl Drop for Writer<'_> {
    fn drop(&mut self) {
        self.fs
            .writers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .end(self.ino);
    }
}

impl NfsFs {
    /// The open write handle of `ino`, opening one if needed, held in use
    /// until the guard drops: a journal sync in between must not release it
    /// (ADR 0067). `truncate` opens a file that has none already empty,
    /// without copying its contents up first (they are about to be
    /// discarded).
    fn writer(&self, ino: Ino, truncate: bool) -> Result<Writer<'_>, Errno> {
        let mut writers = self.writers.lock().unwrap_or_else(PoisonError::into_inner);
        let fh = if let Some(fh) = writers.begin(ino) {
            fh
        } else {
            let fh = self.view.open(
                ino,
                OpenMode {
                    write: true,
                    truncate,
                },
            )?;
            // The lock is held across the open, so the table cannot have
            // gained a handle for `ino` meanwhile, and there is none to hand
            // back.
            debug_assert!(writers.track(ino, fh).is_none());
            debug_assert_eq!(writers.begin(ino), Some(fh));
            fh
        };
        drop(writers);
        Ok(Writer { fs: self, ino, fh })
    }

    /// Keeps the handle `fh` opened by CREATE as the inode's write handle,
    /// unless a write opened one first, in which case that one is kept and
    /// `fh` is closed: a handle dropped from the table would never be
    /// released, so the file would never reach its last close (ADR 0061).
    fn track(&self, ino: Ino, fh: u64) {
        let extra = self
            .writers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .track(ino, fh);
        if let Some(fh) = extra
            && let Err(e) = self.view.release(fh)
        {
            tracing::warn!(errno = e.0, "closing an unneeded write handle");
        }
    }

    /// Releases (journals) write handles idle for at least `idle`. Returns
    /// the first error; every handle is released regardless.
    pub(crate) fn release_idle(&self, idle: Duration) -> Result<(), Errno> {
        let due = self
            .writers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take_idle(idle);
        let mut result = Ok(());
        for fh in due {
            let start = Instant::now();
            let released = self.view.release(fh);
            let us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
            tracing::debug!(target: "graft::nfs", op = "journal", us, "timing");
            if let Err(e) = released {
                tracing::warn!(errno = e.0, "journaling a file written over NFS");
                result = result.and(Err(e));
            }
        }
        result
    }

    fn entry_attr(&self, ino: Ino) -> Result<fattr3, nfsstat3> {
        self.view.getattr(ino).map(|a| fattr(&a)).map_err(status)
    }
}

#[async_trait]
impl NFSFileSystem for NfsFs {
    fn capabilities(&self) -> VFSCapabilities {
        if self.view.is_writable() {
            VFSCapabilities::ReadWrite
        } else {
            VFSCapabilities::ReadOnly
        }
    }

    fn root_dir(&self) -> fileid3 {
        ROOT_INO
    }

    async fn lookup(&self, dirid: fileid3, filename: &filename3) -> Result<fileid3, nfsstat3> {
        blocking("lookup", || match filename.0.as_slice() {
            b"." => Ok(dirid),
            b".." => self.view.parent(dirid),
            _ => self.view.lookup(dirid, name(filename)).map(|a| a.ino),
        })
        .map_err(status)
    }

    async fn getattr(&self, id: fileid3) -> Result<fattr3, nfsstat3> {
        blocking("getattr", || self.entry_attr(id))
    }

    async fn setattr(&self, id: fileid3, setattr: sattr3) -> Result<fattr3, nfsstat3> {
        let set = SetAttr {
            mode: match setattr.mode {
                set_mode3::mode(m) => Some(m),
                set_mode3::Void => None,
            },
            uid: match setattr.uid {
                set_uid3::uid(u) => Some(u),
                set_uid3::Void => None,
            },
            gid: match setattr.gid {
                set_gid3::gid(g) => Some(g),
                set_gid3::Void => None,
            },
            size: match setattr.size {
                set_size3::size(s) => Some(s),
                set_size3::Void => None,
            },
            mtime: match setattr.mtime {
                set_mtime::DONT_CHANGE => None,
                set_mtime::SET_TO_SERVER_TIME => Some(SystemTime::now()),
                set_mtime::SET_TO_CLIENT_TIME(t) => Some(from_time(t)),
            },
        };
        blocking("setattr", || {
            // A size change goes through the file's write handle, as a
            // write does: a truncate and the writes after it (how clients
            // overwrite a file) are journaled once, when the file goes
            // idle, like open(O_TRUNC), write and close on FUSE.
            let _writer = if set.size.is_some() && self.view.getattr(id)?.kind == NodeKind::File {
                Some(self.writer(id, set.size == Some(0))?)
            } else {
                None
            };
            self.view.setattr(id, set).map(|a| fattr(&a))
        })
        .map_err(status)
    }

    async fn read(
        &self,
        id: fileid3,
        offset: u64,
        count: u32,
    ) -> Result<(Vec<u8>, bool), nfsstat3> {
        blocking("read", || {
            let data = self.view.read(id, offset, count)?;
            let size = self.view.getattr(id)?.size;
            let eof = offset + data.len() as u64 >= size;
            Ok((data, eof))
        })
        .map_err(status)
    }

    async fn write(&self, id: fileid3, offset: u64, data: &[u8]) -> Result<fattr3, nfsstat3> {
        blocking("write", || {
            let writer = self.writer(id, false)?;
            self.view.write(writer.fh(), offset, data)?;
            self.view.getattr(id).map(|a| fattr(&a))
        })
        .map_err(status)
    }

    async fn create(
        &self,
        dirid: fileid3,
        filename: &filename3,
        attr: sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        // macOS stores extended attributes in AppleDouble `._name` files on
        // servers without xattrs. Grafts do not support xattrs (as on FUSE),
        // so these are refused rather than journaled as changes (ADR 0009),
        // as "not supported": with `NFS3ERR_ACCES` the client retried once
        // for every new file it gave its provenance xattr (ADR 0024).
        if is_appledouble(filename) {
            return Err(nfsstat3::NFS3ERR_NOTSUPP);
        }
        let mode = match attr.mode {
            set_mode3::mode(m) => m,
            set_mode3::Void => 0o644,
        };
        blocking("create", || {
            let (a, fh) = self.view.create(dirid, name(filename), mode, 0)?;
            self.track(a.ino, fh);
            Ok((a.ino, fattr(&a)))
        })
        .map_err(status)
    }

    async fn create_exclusive(
        &self,
        dirid: fileid3,
        filename: &filename3,
    ) -> Result<fileid3, nfsstat3> {
        self.create(dirid, filename, sattr3::default())
            .await
            .map(|(id, _)| id)
    }

    async fn mkdir(
        &self,
        dirid: fileid3,
        dirname: &filename3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        // nfsserve drops MKDIR's attributes (ADR 0009).
        blocking("mkdir", || self.view.mkdir(dirid, name(dirname), 0o755, 0))
            .map(|a| (a.ino, fattr(&a)))
            .map_err(status)
    }

    async fn remove(&self, dirid: fileid3, filename: &filename3) -> Result<(), nfsstat3> {
        // nfsserve sends REMOVE and RMDIR here alike.
        blocking("remove", || {
            let a = self.view.lookup(dirid, name(filename))?;
            if a.kind == NodeKind::Directory {
                self.view.rmdir(dirid, name(filename))
            } else {
                self.view.unlink(dirid, name(filename))
            }
        })
        .map_err(status)
    }

    async fn rename(
        &self,
        from_dirid: fileid3,
        from_filename: &filename3,
        to_dirid: fileid3,
        to_filename: &filename3,
    ) -> Result<(), nfsstat3> {
        blocking("rename", || {
            self.view.rename(
                from_dirid,
                name(from_filename),
                to_dirid,
                name(to_filename),
                false,
            )
        })
        .map_err(status)
    }

    async fn readdir(
        &self,
        dirid: fileid3,
        start_after: fileid3,
        max_entries: usize,
    ) -> Result<ReadDirResult, nfsstat3> {
        blocking("readdir", || {
            // The cookie is the last file id returned. Entries are paged in
            // file-id order, so the next page starts after the cookie even
            // when that entry has since been removed: `rm -rf` deletes each
            // page before asking for the next, and resuming by position
            // would answer `NFS3ERR_BAD_COOKIE` and leave the directory half-emptied.
            let mut all = self.view.readdir(dirid).map_err(status)?;
            all.sort_unstable_by_key(|e| e.ino);
            let start = all.partition_point(|e| e.ino <= start_after);
            let mut entries = Vec::new();
            for e in all.iter().skip(start).take(max_entries) {
                // An entry removed meanwhile is skipped, not an error.
                if let Ok(attr) = self.entry_attr(e.ino) {
                    entries.push(NfsDirEntry {
                        fileid: e.ino,
                        name: nfsstring(e.name.as_bytes().to_vec()),
                        attr,
                    });
                }
            }
            Ok(ReadDirResult {
                end: start + max_entries >= all.len(),
                entries,
            })
        })
    }

    async fn symlink(
        &self,
        dirid: fileid3,
        linkname: &filename3,
        symlink: &nfspath3,
        _attr: &sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        blocking("symlink", || {
            self.view.symlink(
                dirid,
                name(linkname),
                Path::new(OsStr::from_bytes(&symlink.0)),
            )
        })
        .map(|a| (a.ino, fattr(&a)))
        .map_err(status)
    }

    async fn readlink(&self, id: fileid3) -> Result<nfspath3, nfsstat3> {
        blocking("readlink", || self.view.readlink(id))
            .map(nfsstring)
            .map_err(status)
    }
}

/// `path` with its parent resolved to a real path, without touching `path`
/// itself (which could hang on a dead server).
fn real_path(path: &Path) -> PathBuf {
    match (
        path.parent().and_then(|p| p.canonicalize().ok()),
        path.file_name(),
    ) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => path.to_owned(),
    }
}

/// Whether `path` is currently a mount point, from the mount table (never
/// touching the path, which could hang on a dead server).
fn is_mounted(path: &Path) -> bool {
    let Ok(out) = Command::new("/sbin/mount").output() else {
        return false;
    };
    // The mount table shows real paths (/private/var, not /var).
    let needle = format!(" on {} (", real_path(path).display());
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .any(|l| l.contains(&needle))
}

/// Runs `umount [-f] path`; `Ok(false)` if it is busy.
fn umount(path: &Path, force: bool) -> io::Result<bool> {
    let mut cmd = Command::new("/sbin/umount");
    if force {
        cmd.arg("-f");
    }
    let out = cmd.arg(real_path(path)).output()?;
    if out.status.success() {
        return Ok(true);
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("busy") {
        return Ok(false);
    }
    Err(io::Error::other(format!(
        "umount {}: {}",
        path.display(),
        stderr.trim()
    )))
}

/// Forcibly detaches a mount at `path` left by a daemon that died.
pub(crate) fn detach_stale(path: &Path) -> io::Result<Option<Unmounted>> {
    if !is_mounted(path) {
        return Ok(None);
    }
    tracing::warn!(path = %path.display(), "detaching a stale mount");
    umount(path, true)?;
    Ok(Some(Unmounted::Lazy))
}

/// A mounted graft.
pub(crate) struct Mounted {
    path: PathBuf,
    view: Arc<GraftView>,
    fs: Arc<NfsFs>,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl std::fmt::Debug for Mounted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mounted")
            .field("path", &self.path)
            .finish_non_exhaustive()
    }
}

/// Serves `view` over NFS and mounts it at `path` (an existing, empty
/// directory).
pub(crate) fn mount(view: Arc<GraftView>, path: &Path) -> io::Result<Mounted> {
    detach_stale(path)?;
    let rt = runtime()?;
    let fs = Arc::new(NfsFs {
        view: Arc::clone(&view),
        writers: Mutex::new(NfsHandles::default()),
    });
    let listener = rt.block_on(NFSTcpListener::bind(
        "127.0.0.1:0",
        SharedFs(Arc::clone(&fs)),
    ))?;
    let port = listener.get_listen_port();
    let server = rt.spawn(async move {
        if let Err(e) = listener.handle_forever().await {
            tracing::warn!(error = %e, "NFS server stopped");
        }
    });
    let flush_fs = Arc::clone(&fs);
    let flusher = rt.spawn(async move {
        let mut tick = tokio::time::interval(IDLE / 2);
        loop {
            tick.tick().await;
            let fs = Arc::clone(&flush_fs);
            let _ = tokio::task::spawn_blocking(move || fs.release_idle(IDLE)).await;
        }
    });
    let options = format!(
        "vers=3,tcp,port={port},mountport={port},locallocks,soft,timeo={TIMEO},retrans={RETRANS},nobrowse"
    );
    let out = Command::new("/sbin/mount_nfs")
        .args(["-o", &options, "localhost:/"])
        .arg(path)
        .output();
    let failed = match out {
        Ok(o) if o.status.success() => None,
        Ok(o) => Some(io::Error::other(format!(
            "mount_nfs {}: {}",
            path.display(),
            String::from_utf8_lossy(&o.stderr).trim()
        ))),
        Err(e) => Some(e),
    };
    if let Some(e) = failed {
        server.abort();
        flusher.abort();
        return Err(e);
    }
    Ok(Mounted {
        path: path.to_owned(),
        view,
        fs,
        tasks: vec![server, flusher],
    })
}

/// `nfsserve` takes its file system by value; this shares ours.
struct SharedFs(Arc<NfsFs>);

#[async_trait]
impl NFSFileSystem for SharedFs {
    fn capabilities(&self) -> VFSCapabilities {
        self.0.capabilities()
    }
    fn root_dir(&self) -> fileid3 {
        self.0.root_dir()
    }
    async fn lookup(&self, d: fileid3, f: &filename3) -> Result<fileid3, nfsstat3> {
        stats::timed_async(FsOp::Lookup, self.0.lookup(d, f)).await
    }
    async fn getattr(&self, id: fileid3) -> Result<fattr3, nfsstat3> {
        stats::timed_async(FsOp::Getattr, self.0.getattr(id)).await
    }
    async fn setattr(&self, id: fileid3, a: sattr3) -> Result<fattr3, nfsstat3> {
        stats::timed_async(FsOp::Setattr, self.0.setattr(id, a)).await
    }
    async fn read(&self, id: fileid3, o: u64, c: u32) -> Result<(Vec<u8>, bool), nfsstat3> {
        stats::timed_async(FsOp::Read, self.0.read(id, o, c)).await
    }
    async fn write(&self, id: fileid3, o: u64, d: &[u8]) -> Result<fattr3, nfsstat3> {
        stats::timed_async(FsOp::Write, self.0.write(id, o, d)).await
    }
    async fn create(
        &self,
        d: fileid3,
        f: &filename3,
        a: sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        stats::timed_async(FsOp::Create, self.0.create(d, f, a)).await
    }
    async fn create_exclusive(&self, d: fileid3, f: &filename3) -> Result<fileid3, nfsstat3> {
        stats::timed_async(FsOp::Create, self.0.create_exclusive(d, f)).await
    }
    async fn mkdir(&self, d: fileid3, f: &filename3) -> Result<(fileid3, fattr3), nfsstat3> {
        stats::timed_async(FsOp::Mkdir, self.0.mkdir(d, f)).await
    }
    async fn remove(&self, d: fileid3, f: &filename3) -> Result<(), nfsstat3> {
        stats::timed_async(FsOp::Unlink, self.0.remove(d, f)).await
    }
    async fn rename(
        &self,
        fd: fileid3,
        ff: &filename3,
        td: fileid3,
        tf: &filename3,
    ) -> Result<(), nfsstat3> {
        stats::timed_async(FsOp::Rename, self.0.rename(fd, ff, td, tf)).await
    }
    async fn readdir(
        &self,
        d: fileid3,
        after: fileid3,
        max: usize,
    ) -> Result<ReadDirResult, nfsstat3> {
        stats::timed_async(FsOp::Readdir, self.0.readdir(d, after, max)).await
    }
    async fn symlink(
        &self,
        d: fileid3,
        l: &filename3,
        t: &nfspath3,
        a: &sattr3,
    ) -> Result<(fileid3, fattr3), nfsstat3> {
        stats::timed_async(FsOp::Symlink, self.0.symlink(d, l, t, a)).await
    }
    async fn readlink(&self, id: fileid3) -> Result<nfspath3, nfsstat3> {
        stats::timed_async(FsOp::Readlink, self.0.readlink(id)).await
    }
}

impl Mounted {
    /// The view it serves.
    pub(crate) fn view(&self) -> &Arc<GraftView> {
        &self.view
    }

    /// The mount point.
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Journals every file written over NFS so far.
    pub(crate) fn sync(&self) -> Result<(), Errno> {
        self.fs.release_idle(Duration::ZERO)
    }

    /// Journals pending writes, unmounts (forcibly if busy) and stops the
    /// server.
    pub(crate) fn unmount(self) -> io::Result<Unmounted> {
        if let Err(e) = self.sync() {
            tracing::warn!(errno = e.0, "journaling before unmount");
        }
        let how = if umount(&self.path, false)? {
            Unmounted::Clean
        } else {
            tracing::warn!(path = %self.path.display(), "graft is busy; unmounting forcibly");
            if !umount(&self.path, true)? {
                return Err(io::Error::other(format!(
                    "{} is busy and could not be unmounted",
                    self.path.display()
                )));
            }
            Unmounted::Lazy
        };
        for t in &self.tasks {
            t.abort();
        }
        Ok(how)
    }
}

#[cfg(test)]
mod tests {
    //! The procedure handlers, driven without mounting anything (which
    //! only macOS can do), so the adapter's write path is tested on Linux
    //! CI as well (ADR 0061).
    #![allow(clippy::unwrap_used)]

    use std::path::Path;
    use std::process::Command;
    use std::sync::{Arc, Mutex};

    use graft_core::{BackendKind, CommitId, GraftId, RootId, Timestamp};
    use graft_root::tree::ObjectStore;
    use graft_store::blobs::BlobStore;
    use graft_store::{RootRecord, Store};
    use nfsserve::nfs::{filename3, nfsstring, sattr3, set_mode3};
    use nfsserve::vfs::NFSFileSystem;

    use super::NfsFs;
    use crate::nfs_handles::NfsHandles;
    use crate::view::{GraftView, Journal, ROOT_INO};
    use crate::write::OpenMode;

    fn git(dir: &Path, args: &[&str]) {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "Graft Test")
            .env("GIT_AUTHOR_EMAIL", "test@graft.invalid")
            .env("GIT_COMMITTER_NAME", "Graft Test")
            .env("GIT_COMMITTER_EMAIL", "test@graft.invalid")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    /// A graft with its own view and an adapter over it.
    fn graft() -> (tempfile::TempDir, Arc<GraftView>, NfsFs) {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        std::fs::write(repo.join("README.md"), "hello\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "base"]);
        let rev = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&repo)
            .output()
            .unwrap();
        let base: CommitId = String::from_utf8(rev.stdout)
            .unwrap()
            .trim_end()
            .parse()
            .unwrap();
        let root_dir = tmp.path().join("root");
        std::fs::create_dir_all(&root_dir).unwrap();
        let (mut store, _) = Store::create(
            &root_dir,
            &RootRecord {
                id: RootId::from_bytes([9; 16]),
                path: repo.clone(),
                first_commit: base.clone(),
                registered_at: Timestamp::from_millis(0),
            },
        )
        .unwrap();
        let graft: GraftId = store
            .create_graft(&"n".parse().unwrap(), &base, BackendKind::Nfs)
            .unwrap()
            .id;
        let objects = ObjectStore::open(&graft_root::Repo::discover(&repo).unwrap());
        let view = GraftView::writable(
            objects,
            &base,
            Vec::new(),
            1000,
            1000,
            Journal {
                store: Store::open(&root_dir).unwrap(),
                blobs: BlobStore::new(root_dir.join("blobs")),
                graft,
                dir: root_dir.join("grafts").join(graft.to_string()),
                git_init: None,
                git_in_background: false,
                git_link: false,
                admission: None,
            },
        )
        .unwrap();
        let view = Arc::new(view);
        let fs = NfsFs {
            view: Arc::clone(&view),
            writers: Mutex::new(NfsHandles::default()),
        };
        (tmp, view, fs)
    }

    /// The delta's version of `path`, as a reader outside the mount sees it
    /// (`graft diff`, `graft status`, Integrate).
    fn journaled(view: &GraftView, path: &str) -> Option<Vec<u8>> {
        view.diffs()
            .unwrap()
            .into_iter()
            .find(|d| d.change.path.to_string_lossy() == path)
            .and_then(|d| d.new)
    }

    fn name(n: &'static str) -> filename3 {
        nfsstring(n.as_bytes().to_vec())
    }

    fn create_attrs() -> sattr3 {
        sattr3 {
            mode: set_mode3::mode(0o644),
            ..sattr3::default()
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn create_then_write_then_idle_journals_the_file() {
        let (_tmp, view, fs) = graft();
        let (ino, _) = fs
            .create(ROOT_INO, &name("f.txt"), create_attrs())
            .await
            .unwrap();
        fs.write(ino, 0, b"payload").await.unwrap();
        fs.release_idle(std::time::Duration::ZERO).unwrap();
        assert_eq!(journaled(&view, "f.txt").as_deref(), Some(&b"payload"[..]));
    }

    /// The failure `conformance::concurrent_writers` reported on macOS:
    /// 400 change rows against 401, because a file left with an untracked
    /// second handle — two CREATEs used to do that, ADR 0061 — was never
    /// journaled. Journaling on every close, not only the last, keeps the
    /// bytes in the delta.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_modified_file_is_journaled_with_another_handle_open() {
        let (_tmp, view, fs) = graft();
        let ino = fs.lookup(ROOT_INO, &name("README.md")).await.unwrap();
        fs.write(ino, 0, b"payload").await.unwrap();
        let extra = view
            .open(
                ino,
                OpenMode {
                    write: true,
                    truncate: false,
                },
            )
            .unwrap();
        fs.release_idle(std::time::Duration::ZERO).unwrap();
        assert_eq!(
            journaled(&view, "README.md").as_deref(),
            Some(&b"payload"[..]),
            "the file's change must be in the delta"
        );
        view.release(extra).unwrap();
    }

    /// ADR 0067: a journal sync — what `graft diff`, `graft status` and
    /// Integrate run — releases every idle write handle. It used to take one
    /// a write procedure had just picked up, so the write failed with
    /// `EBADF` and the file never reached the delta at all: the
    /// 400-against-401 of the NFS conformance suite. A handle a procedure is
    /// using is out of the sweeper's reach.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_journal_sync_does_not_take_a_write_that_is_landing() {
        let (_tmp, view, fs) = graft();
        let ino = fs.lookup(ROOT_INO, &name("README.md")).await.unwrap();
        // The write procedure picks its handle up, a sync runs, and only
        // then do the bytes land.
        let writer = fs.writer(ino, false).unwrap();
        fs.release_idle(std::time::Duration::ZERO).unwrap();
        view.write(writer.fh(), 0, b"payload")
            .expect("a sync closed the handle the write is using");
        drop(writer);
        fs.release_idle(std::time::Duration::ZERO).unwrap();
        assert_eq!(
            journaled(&view, "README.md").as_deref(),
            Some(&b"payload"[..]),
            "the write must be in the delta"
        );
    }

    /// The same guarantee under real concurrency: writers rewriting one file
    /// while a sync loop journals whatever it can find. Every write must
    /// return without error and the delta must hold whole payloads, never a
    /// torn or empty file (ADR 0067).
    #[test]
    fn writes_survive_a_journal_sync_loop() {
        const WRITERS: usize = 4;
        const WRITES: usize = 50;
        let (_tmp, view, fs) = graft();
        let fs = std::sync::Arc::new(fs);
        let rushing = {
            let fs = std::sync::Arc::clone(&fs);
            std::thread::spawn(move || {
                for _ in 0..(WRITERS * WRITES) {
                    fs.release_idle(std::time::Duration::ZERO)
                        .expect("journaling while writers run");
                }
            })
        };
        std::thread::scope(|scope| {
            for t in 0..WRITERS {
                let fs = std::sync::Arc::clone(&fs);
                let view = std::sync::Arc::clone(&view);
                scope.spawn(move || {
                    let ino = view
                        .lookup(ROOT_INO, std::ffi::OsStr::new("README.md"))
                        .unwrap()
                        .ino;
                    for i in 0..WRITES {
                        let payload = format!("{t}:{i}\n");
                        let writer = fs.writer(ino, true).expect("a handle to write through");
                        view.write(writer.fh(), 0, payload.as_bytes())
                            .expect("a write the sync took the handle from");
                    }
                });
            }
        });
        rushing.join().unwrap();
        fs.release_idle(std::time::Duration::ZERO).unwrap();
        let got = journaled(&view, "README.md").expect("README.md is in the delta");
        let text = String::from_utf8(got).unwrap();
        assert!(
            (0..WRITERS).any(|t| (0..WRITES).any(|i| text == format!("{t}:{i}\n"))),
            "the delta holds a torn write: {text:?}"
        );
    }

    /// Two handles for one inode are never tracked: the second is closed
    /// and the first journals the file when it goes idle.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_created_file_keeps_one_write_handle() {
        let (_tmp, view, fs) = graft();
        let (ino, first) = fs
            .create(ROOT_INO, &name("f.txt"), create_attrs())
            .await
            .unwrap();
        // A write opened a handle of its own before CREATE was tracked.
        let raced = view
            .open(
                ino,
                OpenMode {
                    write: true,
                    truncate: false,
                },
            )
            .unwrap();
        fs.track(ino, raced);
        assert_eq!(fs.writers.lock().unwrap().len(), 1);
        fs.write(ino, 0, b"payload").await.unwrap();
        fs.release_idle(std::time::Duration::ZERO).unwrap();
        assert_eq!(journaled(&view, "f.txt").as_deref(), Some(&b"payload"[..]));
        let _ = first;
    }
}
