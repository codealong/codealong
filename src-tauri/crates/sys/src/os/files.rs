//! What the OS keeps on a file beyond its bytes: its mode, which only POSIX has (on Windows a file
//! in your profile is yours alone already, and runs by its extension), links, which file it is,
//! and whether its volume can be written. And the Finder's aliases.

use std::fs::{DirBuilder, Metadata, OpenOptions};
use std::path::Path;

/// Whether a file is a Finder alias, which `open` follows to what it points at as it does a link,
/// though it's a plain file with any name: the alias flag (`kIsAlias`, 0x8000) in the Finder
/// flags of its `com.apple.FinderInfo`, bytes 8 and 9 (one to an app is type `fapa`, creator
/// `MACS`, as Foundation's bookmark files are written on macOS 26).
#[cfg(target_os = "macos")]
pub fn finder_alias(path: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
    let mut info = [0u8; 32];
    let n = unsafe { libc::getxattr(c.as_ptr(), c"com.apple.FinderInfo".as_ptr(), info.as_mut_ptr().cast(), info.len(), 0, 0) };
    n >= 10 && u16::from_be_bytes([info[8], info[9]]) & 0x8000 != 0
}

/// Linux and Windows have no Finder aliases.
#[cfg(not(target_os = "macos"))]
pub fn finder_alias(_path: &Path) -> bool {
    false
}

/// Makes a file the options create have `mode` (0o600: only you may read it).
pub fn create_mode(opts: &mut OpenOptions, mode: u32) -> &mut OpenOptions {
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(opts, mode);
    #[cfg(windows)]
    let _ = mode;
    opts
}

/// Makes the folders a builder creates have `mode` (0o700: only you may look in them).
pub fn dir_mode(builder: &mut DirBuilder, mode: u32) -> &mut DirBuilder {
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(builder, mode);
    #[cfg(windows)]
    let _ = mode;
    builder
}

/// Gives the file at `path` the mode `mode`. On Windows only the owner's write bit counts: without
/// it the file is read-only.
pub fn set_mode(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    return std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(mode));
    #[cfg(windows)]
    {
        let mut p = std::fs::metadata(path)?.permissions();
        p.set_readonly(mode & 0o200 == 0);
        std::fs::set_permissions(path, p)
    }
}

/// A file's mode, its permission bits. On Windows, what POSIX would say of it: a folder may be
/// looked in and a file read, by anyone, and written unless it's read-only; none is run by its
/// mode.
pub fn mode_of(meta: &Metadata) -> u32 {
    #[cfg(unix)]
    return std::os::unix::fs::PermissionsExt::mode(&meta.permissions()) & 0o7777;
    #[cfg(windows)]
    {
        let write = if meta.permissions().readonly() { 0 } else { 0o200 };
        if meta.is_dir() { 0o555 | write } else { 0o444 | write }
    }
}

/// Whether a file is a program you can run: by its mode where there are modes, by its extension
/// on Windows.
pub fn runs(path: &Path, meta: &Metadata) -> bool {
    if !meta.is_file() {
        return false;
    }
    #[cfg(unix)]
    return {
        let _ = path;
        mode_of(meta) & 0o111 != 0
    };
    #[cfg(windows)]
    {
        let ext = path.extension().and_then(|e| e.to_str()).map(|e| format!(".{}", e.to_ascii_uppercase()));
        let runnable = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        ext.is_some_and(|e| runnable.split(';').any(|r| r.eq_ignore_ascii_case(&e)))
    }
}

/// A link at `link` to `target`, which a relative target names from the link's folder. On
/// Windows a link to a folder is another kind than a link to a file, picked by what's there;
/// making one takes Developer Mode or an administrator; and a link's target is followed only
/// with Windows' own separators, so a `/` in it is turned around.
pub fn symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> std::io::Result<()> {
    let (target, link) = (target.as_ref(), link.as_ref());
    #[cfg(unix)]
    return std::os::unix::fs::symlink(target, link);
    #[cfg(windows)]
    {
        let target = std::path::PathBuf::from(target.to_string_lossy().replace('/', "\\"));
        let target = target.as_path();
        let resolved = link.parent().map_or_else(|| target.to_path_buf(), |dir| dir.join(target));
        if resolved.is_dir() {
            std::os::windows::fs::symlink_dir(target, link)
        } else {
            std::os::windows::fs::symlink_file(target, link)
        }
    }
}

/// A path a program wrote as bytes (git's `gitdir:` line): any bytes on POSIX, whose paths are
/// bytes; UTF-8 on Windows, as git writes them there.
pub fn path_from_bytes(bytes: &[u8]) -> Option<std::path::PathBuf> {
    #[cfg(unix)]
    return Some(std::path::PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes)));
    #[cfg(windows)]
    return std::str::from_utf8(bytes).ok().map(std::path::PathBuf::from);
}

/// Which file an open file is, by its device and inode on POSIX and its volume and file index
/// on Windows: another file at its path (a log started again) has another.
pub fn id(file: &std::fs::File) -> Option<(u64, u64)> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata().ok()?;
        Some((m.dev(), m.ino()))
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{GetFileInformationByHandle, BY_HANDLE_FILE_INFORMATION};
        // SAFETY: the handle is the open file's; the call fills the struct it's given.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        (unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } != 0).then(|| (info.dwVolumeSerialNumber as u64, ((info.nFileIndexHigh as u64) << 32) | info.nFileIndexLow as u64))
    }
}

/// Which file is at `path` now (`id`).
pub fn id_at(path: &Path) -> Option<(u64, u64)> {
    id(&std::fs::File::open(path).ok()?)
}

/// On-disk identity and modification metadata used to cache parsed files across polling ticks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: Option<std::time::SystemTime>,
    pub id: Option<(u64, u64)>,
}

/// Reads a file's `FileStamp` from an open handle.
pub fn stamp_file(file: &std::fs::File) -> Option<FileStamp> {
    let m = file.metadata().ok()?;
    Some(FileStamp { len: m.len(), modified: m.modified().ok(), id: id(file) })
}

/// Reads a file's `FileStamp` from `path` (one `stat` on POSIX).
pub fn stamp(path: &Path) -> Option<FileStamp> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = std::fs::metadata(path).ok()?;
        Some(FileStamp { len: m.len(), modified: m.modified().ok(), id: Some((m.dev(), m.ino())) })
    }
    #[cfg(windows)]
    {
        let f = std::fs::File::open(path).ok()?;
        stamp_file(&f)
    }
}

/// Opens a file to read, refusing a link, which could lead anywhere: POSIX refuses it as it
/// opens (`O_NOFOLLOW`); Windows has no such open for a plain file, so a link is looked for
/// first.
pub fn open_no_follow(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    return std::os::unix::fs::OpenOptionsExt::custom_flags(OpenOptions::new().read(true), libc::O_NOFOLLOW).open(path);
    #[cfg(windows)]
    {
        if std::fs::symlink_metadata(path)?.file_type().is_symlink() {
            return Err(std::io::Error::other("it's a link"));
        }
        std::fs::File::open(path)
    }
}

/// Sets when the file or folder at `path` last changed, for a test that ages one. Windows opens a
/// folder only with `FILE_FLAG_BACKUP_SEMANTICS`, and changes its times only for a handle with
/// `FILE_WRITE_ATTRIBUTES`, which reading doesn't ask for.
#[cfg(any(test, feature = "in-tests"))]
pub fn set_modified(path: &Path, when: std::time::SystemTime) -> std::io::Result<()> {
    #[cfg(unix)]
    return std::fs::File::open(path)?.set_modified(when);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        OpenOptions::new().access_mode(0x100).custom_flags(0x0200_0000).open(path)?.set_modified(when)
    }
}

/// Whether the volume `path` is on can't be written: a disk image the app runs from, say.
pub fn read_only_volume(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else { return false };
        // SAFETY: statvfs reads the NUL-ended path and fills the struct it's given.
        let mut fs: libc::statvfs = unsafe { std::mem::zeroed() };
        unsafe { libc::statvfs(c.as_ptr(), &mut fs) == 0 && fs.f_flag & libc::ST_RDONLY != 0 }
    }
    #[cfg(windows)]
    {
        let _ = path;
        false
    }
}

/// Makes a named pipe at `path` with `mode` (0o600: only you may open it), for feeding runs to a
/// persistent terminal runner (terminal_runner.rs).
pub fn mkfifo(path: &Path, mode: u32) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e))?;
        // SAFETY: mkfifo takes a NUL-ended path and a mode; it writes no memory.
        if unsafe { libc::mkfifo(c.as_ptr(), mode as libc::mode_t) } != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }
    #[cfg(windows)]
    {
        let _ = (path, mode);
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "named pipes aren't used for terminal runners on Windows"))
    }
}

/// Writes `data` to a named pipe without blocking: fails immediately with `ENXIO` if no reader has
/// the pipe open (the runner shell exited), so the caller never hangs waiting on a dead shell.
pub fn write_fifo(path: &Path, data: &[u8]) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::io::Write as _;
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW).open(path)?;
        f.write_all(data)
    }
    #[cfg(windows)]
    {
        let _ = (path, data);
        Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "named pipes aren't used for terminal runners on Windows"))
    }
}

/// Read-only probe for whether another process currently holds a POSIX write lock (or Windows
/// exclusive byte-range / share-mode lock, as Chromium's LevelDB `LOCK` files take) on `path`.
/// Returns `None` when `path` doesn't exist or cannot be probed; never leaves a lock held.
pub fn write_locked(path: &Path) -> Option<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::io::AsRawFd;
        let f = OpenOptions::new().read(true).open(path).ok()?;
        // SAFETY: `flock` is a plain C struct passed to `fcntl(F_GETLK)`, which only inspects
        // kernel lock state on `f`'s file descriptor without acquiring or modifying any lock.
        let mut fl: libc::flock = unsafe { std::mem::zeroed() };
        fl.l_type = libc::F_WRLCK as _;
        fl.l_whence = libc::SEEK_SET as _;
        fl.l_start = 0;
        fl.l_len = 0;
        let rc = unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETLK, &mut fl) };
        (rc == 0).then_some(i64::from(fl.l_type) != i64::from(libc::F_UNLCK))
    }
    #[cfg(windows)]
    {
        // Chromium's LevelDB `LockFileLocal` opens `LOCK` with read-sharing allowed and takes an
        // exclusive byte-range lock (`LockFileEx` with `LOCKFILE_EXCLUSIVE_LOCK`). A non-blocking
        // shared lock (`try_lock_shared` -> `LockFileEx` with `LOCKFILE_FAIL_IMMEDIATELY`) works
        // on a read-only handle and immediately returns `WouldBlock` when an exclusive lock is held.
        match OpenOptions::new().read(true).open(path) {
            Ok(f) => match f.try_lock_shared() {
                Ok(()) => {
                    let _ = f.unlock();
                    Some(false)
                }
                Err(std::fs::TryLockError::WouldBlock) => Some(true),
                Err(std::fs::TryLockError::Error(_)) => None,
            },
            Err(e) if e.raw_os_error() == Some(32) => Some(true), // ERROR_SHARING_VIOLATION
            Err(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_locked_distinguishes_missing_unlocked_and_held_locks() {
        let dir = std::env::temp_dir().join(format!("codealong-os-files-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let missing = dir.join("missing.lock");
        let _ = std::fs::remove_file(&missing);
        assert_eq!(write_locked(&missing), None);

        let unlocked = dir.join("unlocked.lock");
        std::fs::write(&unlocked, b"").unwrap();
        assert_eq!(write_locked(&unlocked), Some(false));

        // On Windows, byte-range locks are per-handle, so a second handle in this process models
        // Chromium's `LockFileLocal` holding an exclusive lock on `LOCK`.
        #[cfg(windows)]
        {
            let holder = OpenOptions::new().read(true).write(true).open(&unlocked).unwrap();
            holder.try_lock().unwrap();
            assert_eq!(write_locked(&unlocked), Some(true));
            let _ = holder.unlock();
            drop(holder);
            assert_eq!(write_locked(&unlocked), Some(false));
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
