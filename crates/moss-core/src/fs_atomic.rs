//! Symlink-safe, private (`0o600` / `0o700`), flock-serialized atomic filesystem
//! primitives shared by per-slot inboxes, daemon state files, and proposals.

use std::fs::{self, File, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

/// Ensure `dir` exists as a real directory (refusing symlinks at the target path)
/// with private `0o700` permissions.
pub fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("refusing to use symlink as directory: {}", dir.display()),
                ));
            }
            if !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    format!("path exists and is not a directory: {}", dir.display()),
                ));
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            let mut builder = fs::DirBuilder::new();
            builder.recursive(true).mode(0o700);
            builder.create(dir)?;
        }
        Err(e) => return Err(e),
    }

    // Re-check after creation in case of concurrent swap, then enforce 0o700.
    let meta = fs::symlink_metadata(dir)?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("target is not a real directory: {}", dir.display()),
        ));
    }
    fs::set_permissions(dir, Permissions::from_mode(0o700))?;
    Ok(())
}

/// Atomically write `bytes` to `path` with `0o600` permissions, `O_NOFOLLOW`,
/// temp-file-in-same-directory, `fsync`, and atomic `rename`.
///
/// Refuses if `path` already exists as a symlink or if its parent is a symlink.
pub fn write_atomic_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("path has no parent directory: {}", path.display()),
        )
    })?;
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|n| !n.is_empty())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("path has no valid file name: {}", path.display()),
            )
        })?;

    ensure_private_dir(parent)?;

    // Reject an existing symlink at the destination path.
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("refusing to write through symlink: {}", path.display()),
            ));
        }
        Ok(meta) if meta.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::IsADirectory,
                format!("destination is a directory: {}", path.display()),
            ));
        }
        Ok(_) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }

    let tmp_name = format!(
        ".{file_name}.{}.{}.tmp",
        std::process::id(),
        ulid::Ulid::generate()
    );
    let tmp_path: PathBuf = parent.join(tmp_name);

    let write_res = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(&tmp_path)?;
        // Enforce exact 0o600 regardless of process umask.
        file.set_permissions(Permissions::from_mode(0o600))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    })();

    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }

    // Best-effort parent directory fsync for rename durability.
    if let Ok(dir_file) = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(parent)
    {
        let _ = dir_file.sync_all();
    }

    Ok(())
}

/// RAII guard releasing an advisory `flock` lock on drop.
struct FlockGuard {
    file: File,
}

impl Drop for FlockGuard {
    fn drop(&mut self) {
        // SAFETY: `self.file` holds an open file descriptor owned by this guard.
        unsafe {
            libc::flock(self.file.as_raw_fd(), libc::LOCK_UN);
        }
    }
}

/// Execute `f` while holding an exclusive advisory `flock` on `lock_path`.
///
/// Creates `lock_path` (and its parent directory with `0o700`) if missing, with
/// `0o600` permissions and `O_NOFOLLOW` to refuse symlinks.
pub fn with_exclusive_lock<T>(
    lock_path: &Path,
    f: impl FnOnce() -> anyhow::Result<T>,
) -> anyhow::Result<T> {
    if let Some(parent) = lock_path.parent() {
        if !parent.as_os_str().is_empty() {
            ensure_private_dir(parent)?;
        }
    }

    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(lock_path)?;
    file.set_permissions(Permissions::from_mode(0o600))?;

    let fd = file.as_raw_fd();
    loop {
        // SAFETY: `fd` is a valid open file descriptor for the duration of this call.
        let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
        if rc == 0 {
            break;
        }
        let err = io::Error::last_os_error();
        if err.kind() == io::ErrorKind::Interrupted {
            continue;
        }
        return Err(err.into());
    }

    let _guard = FlockGuard { file };
    f()
}

/// Read up to `max_bytes` from a regular file at `path` without following symlinks
/// (`O_NOFOLLOW`).
///
/// Returns an error if `path` is a symlink, not a regular file, or larger than
/// `max_bytes`.
pub fn read_no_follow(path: &Path, max_bytes: usize) -> io::Result<Vec<u8>> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("not a regular file: {}", path.display()),
        ));
    }

    let cap = (max_bytes as u64).saturating_add(1);
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes as u64) as usize);
    file.take(cap).read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "file {} exceeds maximum allowed size ({max_bytes} bytes)",
                path.display()
            ),
        ));
    }
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn ensure_private_dir_creates_0700_and_refuses_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("nested").join("private");
        ensure_private_dir(&target).unwrap();

        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);

        let link = tmp.path().join("link-dir");
        symlink(&target, &link).unwrap();
        let err = ensure_private_dir(&link).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidInput);
    }

    #[test]
    fn write_atomic_private_sets_0600_replaces_atomically_and_refuses_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("sub").join("state.json");

        write_atomic_private(&path, b"first").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(read_no_follow(&path, 64).unwrap(), b"first");

        // Atomic replace leaves no stray tmp files.
        write_atomic_private(&path, b"second-payload").unwrap();
        assert_eq!(read_no_follow(&path, 64).unwrap(), b"second-payload");
        let entries: Vec<_> = fs::read_dir(path.parent().unwrap())
            .unwrap()
            .filter_map(|e| e.ok())
            .collect();
        assert_eq!(entries.len(), 1);

        // Symlink refusal on write and read.
        let link = tmp.path().join("sub").join("sym.json");
        symlink(&path, &link).unwrap();
        assert!(write_atomic_private(&link, b"evil").is_err());
        assert!(read_no_follow(&link, 64).is_err());
        // Original content untouched.
        assert_eq!(read_no_follow(&path, 64).unwrap(), b"second-payload");
    }

    #[test]
    fn read_no_follow_enforces_max_bytes() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("big.bin");
        write_atomic_private(&path, &[b'x'; 128]).unwrap();

        assert_eq!(read_no_follow(&path, 128).unwrap().len(), 128);
        let err = read_no_follow(&path, 64).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn with_exclusive_lock_refuses_symlink_and_serializes_access() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real.lock");
        write_atomic_private(&real, b"").unwrap();
        let link = tmp.path().join("sym.lock");
        symlink(&real, &link).unwrap();
        assert!(with_exclusive_lock(&link, || Ok(())).is_err());

        let lock_path = tmp.path().join("serial.lock");
        let active = Arc::new(AtomicUsize::new(0));
        let max_concurrent = Arc::new(AtomicUsize::new(0));

        let mut handles = Vec::new();
        for _ in 0..4 {
            let lp = lock_path.clone();
            let active = Arc::clone(&active);
            let max_concurrent = Arc::clone(&max_concurrent);
            handles.push(std::thread::spawn(move || {
                with_exclusive_lock(&lp, || {
                    let cur = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_concurrent.fetch_max(cur, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(15));
                    active.fetch_sub(1, Ordering::SeqCst);
                    Ok(())
                })
                .unwrap();
            }));
        }
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(max_concurrent.load(Ordering::SeqCst), 1);
    }
}
