//! Thin, platform-specific FFI wrappers. All `unsafe` in the crate lives here.

use std::io;
use std::path::Path;

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn c_path(path: &Path) -> io::Result<std::ffi::CString> {
    use std::os::unix::ffi::OsStrExt;
    Ok(std::ffi::CString::new(path.as_os_str().as_bytes())?)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn statfs(path: &Path) -> io::Result<libc::statfs> {
    let c = c_path(path)?;
    let mut buf = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: `c` is a valid NUL-terminated string that outlives the call,
    // and `buf` is valid for writes of one `libc::statfs`.
    let rc = unsafe { libc::statfs(c.as_ptr(), buf.as_mut_ptr()) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: statfs returned 0, which guarantees it filled `buf`.
    Ok(unsafe { buf.assume_init() })
}

/// Bytes available to unprivileged users on the filesystem containing
/// `path` (`f_bavail * f_bsize`).
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) fn available_bytes(path: &Path) -> io::Result<u64> {
    let st = statfs(path)?;
    // Field types differ per target (u32/u64/c_long); all are non-negative.
    #[allow(
        clippy::cast_sign_loss,
        clippy::unnecessary_cast,
        clippy::cast_lossless
    )]
    Ok((st.f_bavail as u64).saturating_mul(st.f_bsize as u64))
}

/// Writes back every dirty buffer the machine holds (ADR 0068), the only
/// barrier macOS offers for pages an NFS client has not sent yet.
///
/// macOS only: `sync(2)` there covers every mounted filesystem, which is
/// what an NFS client's dirty pages need, and it returns once they are
/// written.
#[cfg(target_os = "macos")]
pub(crate) fn sync_filesystems() {
    // SAFETY: sync(2) takes no arguments, reads and writes no memory of
    // ours, and is safe to call from any thread.
    unsafe { libc::sync() };
}

/// Free space is not implemented on other platforms.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn available_bytes(_path: &Path) -> io::Result<u64> {
    Err(io::ErrorKind::Unsupported.into())
}

/// The Linux `statfs` magic number for the filesystem containing `path`.
#[cfg(target_os = "linux")]
pub(crate) fn fs_magic(path: &Path) -> io::Result<u32> {
    let st = statfs(path)?;
    // `f_type` is `c_long`, `c_uint` or `__fsword_t` depending on the target.
    // Every magic number is defined as 32 bits, so keeping the low 32 bits
    // is exact and also undoes sign extension on targets where it is signed.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(st.f_type as u32)
}

/// The macOS filesystem type name (`f_fstypename`) for `path`, e.g. `apfs`.
#[cfg(target_os = "macos")]
pub(crate) fn fs_type_name(path: &Path) -> io::Result<String> {
    let st = statfs(path)?;
    // `c_char` is `i8` here; reinterpret each byte rather than value-convert.
    #[allow(clippy::cast_sign_loss)]
    let bytes: Vec<u8> = st
        .f_fstypename
        .iter()
        .take_while(|&&c| c != 0)
        .map(|&c| c as u8)
        .collect();
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Clones `src` to the new file `dst`, sharing data blocks, and returns
/// `dst` open. `src_file` must be `src` opened without following symlinks;
/// `mode` is the mode to create `dst` with (the umask still applies).
///
/// macOS copies the mode itself, so `mode` is only used on Linux.
#[cfg(target_os = "macos")]
pub(crate) fn reflink(
    src: &Path,
    _src_file: &std::fs::File,
    dst: &Path,
    _mode: u32,
) -> io::Result<std::fs::File> {
    let s = c_path(src)?;
    let d = c_path(dst)?;
    // SAFETY: both pointers are valid NUL-terminated strings for the whole
    // call, and clonefile does not retain them.
    let rc = unsafe { libc::clonefile(s.as_ptr(), d.as_ptr(), 0) };
    if rc != 0 {
        return Err(io::Error::last_os_error());
    }
    std::fs::File::open(dst)
}

/// Clones `src` to the new file `dst`, sharing data blocks, and returns
/// `dst` open. `src_file` must be `src` opened without following symlinks;
/// `mode` is the mode to create `dst` with (the umask still applies).
#[cfg(target_os = "linux")]
pub(crate) fn reflink(
    _src: &Path,
    src_file: &std::fs::File,
    dst: &Path,
    mode: u32,
) -> io::Result<std::fs::File> {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::OpenOptionsExt as _;

    let dst_file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(dst)?;
    // SAFETY: both descriptors are open for the duration of the call (the
    // `File`s outlive it), and FICLONE takes the source descriptor as its
    // integer argument without retaining it.
    let rc = unsafe { libc::ioctl(dst_file.as_raw_fd(), libc::FICLONE, src_file.as_raw_fd()) };
    if rc != 0 {
        let err = io::Error::last_os_error();
        drop(dst_file);
        // Best effort: leave no empty destination behind.
        let _ = std::fs::remove_file(dst);
        return Err(err);
    }
    Ok(dst_file)
}

/// Reflinks are not implemented on other platforms.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn reflink(
    _src: &Path,
    _src_file: &std::fs::File,
    _dst: &Path,
    _mode: u32,
) -> io::Result<std::fs::File> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Reflinks are not implemented on other platforms.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn reflink(_src: &Path, _dst: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

/// Whether `err` means "this filesystem cannot reflink", as opposed to a
/// real failure such as a permissions problem.
pub(crate) fn is_unsupported(err: &io::Error) -> bool {
    if err.kind() == io::ErrorKind::Unsupported {
        return true;
    }
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    {
        // EOPNOTSUPP/ENOTSUP: filesystem lacks the feature (ext4, HFS+).
        // EINVAL/ENOTTY: filesystem does not implement the ioctl at all.
        // EXDEV: source and destination on different filesystems.
        // ENOSYS: kernel lacks the call.
        // (EOPNOTSUPP and ENOTSUP are the same value on Linux, not on macOS.)
        const UNSUPPORTED: [i32; 6] = [
            libc::EOPNOTSUPP,
            libc::ENOTSUP,
            libc::EINVAL,
            libc::ENOTTY,
            libc::EXDEV,
            libc::ENOSYS,
        ];
        err.raw_os_error()
            .is_some_and(|code| UNSUPPORTED.contains(&code))
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    false
}

/// Copies exactly `len` bytes from `from` to `to`, both at their current
/// offsets, and returns how many were copied (less if `from` shrank).
///
/// Uses `copy_file_range`, which stays in the kernel instead of bouncing
/// the data through a userspace buffer like `read`/`write` do, and calls it
/// once for a file of known length instead of reading until EOF.
#[cfg(target_os = "linux")]
pub(crate) fn copy_range(from: &std::fs::File, to: &std::fs::File, len: u64) -> io::Result<u64> {
    use std::os::fd::AsRawFd;

    let mut copied: u64 = 0;
    while copied < len {
        // SAFETY: both descriptors belong to `File`s the caller keeps alive
        // for the whole call; the kernel copies between them and retains
        // neither. Null offsets mean "use and advance the file's offset".
        let n = unsafe {
            libc::copy_file_range(
                from.as_raw_fd(),
                std::ptr::null_mut(),
                to.as_raw_fd(),
                std::ptr::null_mut(),
                usize::try_from(len - copied).unwrap_or(usize::MAX),
                0,
            )
        };
        if n < 0 {
            let err = io::Error::last_os_error();
            // Some filesystems and some kernels cannot copy ranges at all.
            if copied == 0 && is_unsupported_copy(&err) {
                return copy_bytes(from, to, len);
            }
            return Err(err);
        }
        if n == 0 {
            break;
        }
        #[allow(clippy::cast_sign_loss)] // n > 0 here
        let n = n as u64;
        copied += n;
    }
    Ok(copied)
}

/// Copies exactly `len` bytes from `from` to `to` with `read`/`write`.
#[cfg(target_os = "linux")]
fn copy_bytes(from: &std::fs::File, to: &std::fs::File, len: u64) -> io::Result<u64> {
    use std::io::Read as _;
    let mut reader = from.take(len);
    let mut writer = to;
    io::copy(&mut reader, &mut writer)
}

/// Whether `err` means "this kernel or filesystem cannot copy ranges".
#[cfg(target_os = "linux")]
fn is_unsupported_copy(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(libc::EXDEV | libc::EINVAL | libc::ENOSYS | libc::EOPNOTSUPP)
    )
}

/// Copying a range is `io::copy` elsewhere.
#[cfg(not(target_os = "linux"))]
pub(crate) fn copy_range(from: &std::fs::File, to: &std::fs::File, len: u64) -> io::Result<u64> {
    use std::io::Read as _;
    let mut reader = from.take(len);
    let mut writer = to;
    io::copy(&mut reader, &mut writer)
}

/// Bytes of `path`'s data that no other file shares, or `None` if this
/// filesystem cannot tell (the caller falls back to allocated size).
///
/// Uses `FIEMAP`: every extent not flagged `FIEMAP_EXTENT_SHARED` counts. A
/// file with no shared extent is wholly private and reports `allocated`:
/// extent lengths leave out the slack of the last block, which would
/// otherwise read as space a file does not use.
#[cfg(target_os = "linux")]
pub(crate) fn unshared_data_bytes(path: &Path, allocated: u64) -> io::Result<Option<u64>> {
    use std::os::fd::AsRawFd;

    const FIEMAP_FLAG_SYNC: u32 = 0x1;
    const FIEMAP_EXTENT_LAST: u32 = 0x1;
    const FIEMAP_EXTENT_SHARED: u32 = 0x2000;
    const EXTENTS: usize = 128;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Extent {
        logical: u64,
        physical: u64,
        length: u64,
        reserved64: [u64; 2],
        flags: u32,
        reserved: [u32; 3],
    }
    #[repr(C)]
    struct Header {
        start: u64,
        length: u64,
        flags: u32,
        mapped_extents: u32,
        extent_count: u32,
        reserved: u32,
    }
    #[repr(C)]
    struct Request {
        header: Header,
        extents: [Extent; EXTENTS],
    }
    // The request code encodes the size of the header only (struct fiemap).
    const FS_IOC_FIEMAP: libc::Ioctl = libc::_IOWR::<Header>(b'f' as u32, 11);

    let file = std::fs::File::open(path)?;
    let zero = Extent {
        logical: 0,
        physical: 0,
        length: 0,
        reserved64: [0; 2],
        flags: 0,
        reserved: [0; 3],
    };
    let mut request = Request {
        header: Header {
            start: 0,
            length: u64::MAX,
            flags: FIEMAP_FLAG_SYNC,
            mapped_extents: 0,
            extent_count: 0,
            reserved: 0,
        },
        extents: [zero; EXTENTS],
    };
    let mut unshared = 0u64;
    let mut shared = false;
    let mut start = 0u64;
    loop {
        request.header.start = start;
        request.header.length = u64::MAX - start;
        request.header.mapped_extents = 0;
        #[allow(clippy::cast_possible_truncation)] // EXTENTS is 128
        {
            request.header.extent_count = EXTENTS as u32;
        }
        // SAFETY: `request` is a properly laid out `struct fiemap` followed
        // by room for `extent_count` extents, valid for reads and writes for
        // the duration of the call; the descriptor is open.
        let rc = unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FIEMAP, &raw mut request) };
        if rc != 0 {
            let err = io::Error::last_os_error();
            return match err.raw_os_error() {
                Some(libc::EOPNOTSUPP | libc::ENOTTY | libc::EINVAL) => Ok(None),
                _ => Err(err),
            };
        }
        let mapped = (request.header.mapped_extents as usize).min(EXTENTS);
        if mapped == 0 {
            return Ok(Some(if shared {
                unshared.min(allocated)
            } else {
                allocated
            }));
        }
        for extent in &request.extents[..mapped] {
            if extent.flags & FIEMAP_EXTENT_SHARED == 0 {
                unshared = unshared.saturating_add(extent.length);
            } else {
                shared = true;
            }
            if extent.flags & FIEMAP_EXTENT_LAST != 0 {
                return Ok(Some(if shared {
                    unshared.min(allocated)
                } else {
                    allocated
                }));
            }
        }
        let last = request.extents[mapped - 1];
        start = last.logical.saturating_add(last.length);
    }
}

/// Bytes of `path`'s data that no other file shares, or `None` if this
/// filesystem cannot tell (the caller falls back to allocated size).
///
/// Uses APFS's `ATTR_CMNEXT_PRIVATESIZE` through `getattrlist(2)`, which is
/// already in allocated bytes and equals `allocated` for a file nothing else
/// shares.
#[cfg(target_os = "macos")]
pub(crate) fn unshared_data_bytes(path: &Path, allocated: u64) -> io::Result<Option<u64>> {
    #[repr(C, packed(4))]
    struct Reply {
        length: u32,
        returned: libc::attribute_set_t,
        private_size: libc::off_t,
    }
    let c = c_path(path)?;
    let mut request = libc::attrlist {
        bitmapcount: libc::ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: libc::ATTR_CMN_RETURNED_ATTRS,
        volattr: 0,
        dirattr: 0,
        fileattr: 0,
        forkattr: libc::ATTR_CMNEXT_PRIVATESIZE,
    };
    let mut reply = std::mem::MaybeUninit::<Reply>::zeroed();
    // SAFETY: `c` is NUL-terminated; `request` is a valid attrlist; `reply`
    // is writable for `size_of::<Reply>()` bytes, which is the size passed.
    let rc = unsafe {
        libc::getattrlist(
            c.as_ptr(),
            (&raw mut request).cast(),
            reply.as_mut_ptr().cast(),
            std::mem::size_of::<Reply>(),
            libc::FSOPT_ATTR_CMN_EXTENDED | libc::FSOPT_NOFOLLOW,
        )
    };
    if rc != 0 {
        let err = io::Error::last_os_error();
        return match err.raw_os_error() {
            Some(libc::ENOTSUP | libc::EINVAL) => Ok(None),
            _ => Err(err),
        };
    }
    // SAFETY: getattrlist succeeded, and the reply was zero-initialised, so
    // every field holds a valid value even if the kernel wrote fewer bytes.
    let reply = unsafe { reply.assume_init() };
    let returned = reply.returned.forkattr;
    if returned & libc::ATTR_CMNEXT_PRIVATESIZE == 0 {
        return Ok(None);
    }
    let size = reply.private_size;
    Ok(Some(u64::try_from(size).unwrap_or(0)))
}

/// Unshared sizes are not implemented on other platforms.
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn unshared_data_bytes(_path: &Path, _allocated: u64) -> io::Result<Option<u64>> {
    Ok(None)
}

/// The process file-mode creation mask, read once and cached.
///
/// `umask(2)` can only be read by setting it, so the first call sets it to
/// its own value and back. That is racy only against another thread
/// creating a file at the same instant; on Linux `/proc/self/status` is
/// read first, which avoids touching the mask at all.
#[cfg(unix)]
pub(crate) fn process_umask() -> u32 {
    static UMASK: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *UMASK.get_or_init(|| {
        #[cfg(target_os = "linux")]
        if let Some(mask) = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find_map(|l| l.strip_prefix("Umask:"))
                    .and_then(|v| u32::from_str_radix(v.trim(), 8).ok())
            })
        {
            return mask;
        }
        // SAFETY: umask(2) cannot fail and has no memory-safety
        // preconditions; the second call restores the original mask.
        let mask = unsafe {
            let old = libc::umask(0o022);
            libc::umask(old);
            old
        };
        // `mode_t` is u16 on macOS and u32 on Linux.
        #[allow(clippy::useless_conversion)]
        u32::from(mask)
    })
}

/// Other platforms use git's default mask.
#[cfg(not(unix))]
pub(crate) fn process_umask() -> u32 {
    0o022
}
