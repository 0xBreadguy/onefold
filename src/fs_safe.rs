use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fd_lock::RwLock;
use tempfile::NamedTempFile;

use crate::error::{OnefoldError, Result};

/// Maximum size for onefold config, core, module, receipt, and T3 settings files (4 MiB).
pub const MAX_CONFIG_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum size for live runtime instruction files read during install/doctor/uninstall (16 MiB).
pub const MAX_TARGET_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// Read a file up to `max_bytes`, checking metadata first and bounding the read stream.
pub fn read_bounded_bytes(path: &Path, max_bytes: u64) -> Result<Vec<u8>> {
    let meta = fs::metadata(path).map_err(|e| OnefoldError::io(path, e))?;
    if meta.len() > max_bytes {
        return Err(OnefoldError::Config(format!(
            "file {} is {} bytes, exceeding maximum allowed size of {} bytes",
            path.display(),
            meta.len(),
            max_bytes
        )));
    }
    let file = File::open(path).map_err(|e| OnefoldError::io(path, e))?;
    let mut buf = Vec::with_capacity(meta.len().min(max_bytes) as usize);
    file.take(max_bytes.saturating_add(1))
        .read_to_end(&mut buf)
        .map_err(|e| OnefoldError::io(path, e))?;
    if buf.len() as u64 > max_bytes {
        return Err(OnefoldError::Config(format!(
            "file {} grew past maximum allowed size of {} bytes while reading",
            path.display(),
            max_bytes
        )));
    }
    Ok(buf)
}

/// Read a UTF-8 text file up to `max_bytes`.
pub fn read_bounded_string(path: &Path, max_bytes: u64) -> Result<String> {
    let bytes = read_bounded_bytes(path, max_bytes)?;
    String::from_utf8(bytes)
        .map_err(|_| OnefoldError::Config(format!("file {} is not valid UTF-8", path.display())))
}

/// Run `f` while holding an exclusive, non-blocking OS file lock at `lock_path`.
pub fn with_writer_lock<T>(
    lock_path: &Path,
    allowed_root: &Path,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    assert_safe_target(lock_path, allowed_root)?;
    if let Some(parent) = lock_path.parent() {
        create_private_dir_all(parent)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|e| OnefoldError::io(lock_path, e))?;
    set_file_mode(&file, lock_path, 0o600)?;

    let mut lock = RwLock::new(file);
    let _guard = match lock.try_write() {
        Ok(g) => g,
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
            return Err(OnefoldError::LockHeld(lock_path.to_path_buf()));
        }
        Err(e) => return Err(OnefoldError::io(lock_path, e)),
    };
    f()
}

/// Run `f` while holding a shared, non-blocking OS reader lock at `lock_path` when it exists.
///
/// If the lock file does not yet exist (e.g. `onefold doctor` before first install), `f` runs
/// directly without creating any files under `allowed_root`.
pub fn with_reader_lock<T>(
    lock_path: &Path,
    allowed_root: &Path,
    f: impl FnOnce() -> Result<T>,
) -> Result<T> {
    assert_safe_target(lock_path, allowed_root)?;
    let file = match OpenOptions::new().read(true).open(lock_path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return f(),
        Err(e) => return Err(OnefoldError::io(lock_path, e)),
    };
    let lock = RwLock::new(file);
    let _guard = match lock.try_read() {
        Ok(g) => g,
        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
            return Err(OnefoldError::LockHeld(lock_path.to_path_buf()));
        }
        Err(e) => return Err(OnefoldError::io(lock_path, e)),
    };
    f()
}

/// Verify that `target` stays inside `root`, contains no `..`, and has no symlink
/// at `target` or any ancestor between `root` and `target`.
pub fn assert_safe_target(target: &Path, root: &Path) -> Result<()> {
    if !target.is_absolute() || !root.is_absolute() {
        return Err(OnefoldError::UnsafePath(format!(
            "target ({}) and root ({}) must both be absolute paths",
            target.display(),
            root.display()
        )));
    }
    if target
        .components()
        .any(|c| matches!(c, Component::ParentDir))
    {
        return Err(OnefoldError::UnsafePath(format!(
            "refusing path containing '..': {}",
            target.display()
        )));
    }

    if let Ok(meta) = fs::symlink_metadata(root)
        && meta.file_type().is_symlink()
    {
        return Err(OnefoldError::UnsafePath(format!(
            "refusing symlink allowed root: {}",
            root.display()
        )));
    }

    let root_canon = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
    let rel = target
        .strip_prefix(root)
        .or_else(|_| target.strip_prefix(&root_canon))
        .map_err(|_| {
            OnefoldError::UnsafePath(format!(
                "destination {} escapes allowed root {}",
                target.display(),
                root.display()
            ))
        })?;

    let mut cursor = root.to_path_buf();
    for comp in rel.components() {
        cursor.push(comp);
        match fs::symlink_metadata(&cursor) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    return Err(OnefoldError::UnsafePath(format!(
                        "refusing symlink in destination path: {}",
                        cursor.display()
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // Remaining non-existent components will be created cleanly as regular dirs/files.
                break;
            }
            Err(e) => return Err(OnefoldError::io(&cursor, e)),
        }
    }
    Ok(())
}

/// Read an existing regular file under `root`, refusing symlinks, non-regular files, and oversized files.
pub fn read_regular_optional(path: &Path, root: &Path) -> Result<Option<Vec<u8>>> {
    read_regular_optional_bounded(path, root, MAX_TARGET_FILE_BYTES)
}

/// Read an existing regular file under `root` up to `max_bytes`, refusing symlinks and non-regular files.
pub fn read_regular_optional_bounded(
    path: &Path,
    root: &Path,
    max_bytes: u64,
) -> Result<Option<Vec<u8>>> {
    assert_safe_target(path, root)?;
    match fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(OnefoldError::io(path, e)),
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(OnefoldError::UnsafePath(format!(
                    "refusing symlink destination: {}",
                    path.display()
                )));
            }
            if !meta.is_file() {
                return Err(OnefoldError::UnsafePath(format!(
                    "destination is not a regular file: {}",
                    path.display()
                )));
            }
            let bytes = read_bounded_bytes(path, max_bytes)?;
            Ok(Some(bytes))
        }
    }
}

/// Atomically write `bytes` to `target` via same-directory temp file + `sync_all` + rename.
pub fn atomic_write(target: &Path, bytes: &[u8], unix_mode: u32) -> Result<()> {
    let parent = target.parent().ok_or_else(|| {
        OnefoldError::UnsafePath(format!(
            "target has no parent directory: {}",
            target.display()
        ))
    })?;
    fs::create_dir_all(parent).map_err(|e| OnefoldError::io(parent, e))?;

    let mut tmp = NamedTempFile::new_in(parent).map_err(|e| OnefoldError::io(parent, e))?;
    tmp.write_all(bytes)
        .map_err(|e| OnefoldError::io(tmp.path(), e))?;
    tmp.as_file()
        .sync_all()
        .map_err(|e| OnefoldError::io(tmp.path(), e))?;
    set_file_mode(tmp.as_file(), tmp.path(), unix_mode)?;

    persist_with_retry(tmp, target)?;
    sync_parent_dir(parent)?;
    Ok(())
}

/// Read Unix permission bits (`mode & 0o777`) of an existing regular file without following symlinks.
pub fn read_unix_mode(path: &Path) -> Result<Option<u32>> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(OnefoldError::io(path, e)),
            Ok(meta) => {
                if meta.is_file() {
                    Ok(Some(meta.permissions().mode() & 0o777))
                } else {
                    Ok(None)
                }
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(None)
    }
}

/// Save a first-touch backup of an existing file under `backups_dir` without clobbering existing backups.
pub fn save_first_touch_backup(
    backups_dir: &Path,
    runtime_slug: &str,
    filename: &str,
    original_bytes: &[u8],
) -> Result<PathBuf> {
    save_unique_backup(backups_dir, runtime_slug, filename, "bak", original_bytes)
}

/// Save an override backup before an `--adopt` or `--force` mutation replaces/deletes external edits.
pub fn save_override_backup(
    backups_dir: &Path,
    slug: &str,
    filename: &str,
    original_bytes: &[u8],
) -> Result<PathBuf> {
    save_unique_backup(backups_dir, slug, filename, "override.bak", original_bytes)
}

fn save_unique_backup(
    backups_dir: &Path,
    slug: &str,
    filename: &str,
    ext: &str,
    original_bytes: &[u8],
) -> Result<PathBuf> {
    create_private_dir_all(backups_dir)?;
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let safe_filename = filename.replace(['/', '\\'], "__");

    for attempt in 1u32..=10_000 {
        let backup_name = if attempt == 1 {
            format!("{ts}-{slug}-{safe_filename}.{ext}")
        } else {
            format!("{ts}-{slug}-{safe_filename}-{attempt}.{ext}")
        };
        let backup_path = backups_dir.join(backup_name);
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        match opts.open(&backup_path) {
            Ok(mut file) => {
                file.write_all(original_bytes)
                    .map_err(|e| OnefoldError::io(&backup_path, e))?;
                file.sync_all()
                    .map_err(|e| OnefoldError::io(&backup_path, e))?;
                set_file_mode(&file, &backup_path, 0o600)?;
                sync_parent_dir(backups_dir)?;
                return Ok(backup_path);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(OnefoldError::io(&backup_path, e)),
        }
    }

    Err(OnefoldError::Config(format!(
        "could not allocate a unique backup filename in {}",
        backups_dir.display()
    )))
}

pub fn create_private_dir_all(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|e| OnefoldError::io(path, e))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .map_err(|e| OnefoldError::io(path, e))?;
    }
    Ok(())
}

fn set_file_mode(file: &File, path: &Path, mode: u32) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(mode))
            .map_err(|e| OnefoldError::io(path, e))?;
    }
    #[cfg(not(unix))]
    {
        let _ = (file, path, mode);
    }
    Ok(())
}

fn persist_with_retry(mut tmp: NamedTempFile, target: &Path) -> Result<()> {
    let mut attempts = 0;
    loop {
        match tmp.persist(target) {
            Ok(_) => return Ok(()),
            Err(err) => {
                attempts += 1;
                if is_transient_windows_sharing_error(&err.error) && attempts < 6 {
                    tmp = err.file;
                    std::thread::sleep(Duration::from_millis(25 * attempts));
                    continue;
                }
                return Err(OnefoldError::io(target, err.error));
            }
        }
    }
}

fn is_transient_windows_sharing_error(err: &std::io::Error) -> bool {
    #[cfg(windows)]
    {
        // ERROR_SHARING_VIOLATION (32) or ERROR_ACCESS_DENIED (5) during antivirus scan.
        matches!(err.raw_os_error(), Some(5 | 32))
    }
    #[cfg(not(windows))]
    {
        let _ = err;
        false
    }
}

fn sync_parent_dir(dir: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        let f = File::open(dir).map_err(|e| OnefoldError::io(dir, e))?;
        // Some virtual filesystems return EINVAL/Unsupported on directory fsync.
        if let Err(e) = f.sync_all()
            && !matches!(
                e.kind(),
                std::io::ErrorKind::InvalidInput | std::io::ErrorKind::Unsupported
            )
        {
            return Err(OnefoldError::io(dir, e));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
    }
    Ok(())
}
