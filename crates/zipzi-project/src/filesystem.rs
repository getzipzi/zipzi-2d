//! Publication primitives shared by project saves and package exports.
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use zipzi_core::Status;

/// Injectable commit operations. A successful write_new must include file synchronization.
/// Implementations must not report a rename failure after publishing the destination.
pub trait FileSystem: Send + Sync {
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()>;
    fn sync_directory(&self, path: &Path) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
}

#[derive(Default)]
pub struct NativeFileSystem;

impl FileSystem for NativeFileSystem {
    fn write_new(&self, path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
        file.write_all(bytes)?;
        file.sync_all()
    }

    fn sync_directory(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        {
            File::open(path)?.sync_all()
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }

    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        fs::rename(from, to)
    }
}

/// Identify disposable file-browser metadata in a managed output directory.
pub fn is_os_metadata_file(entry: &fs::DirEntry) -> io::Result<bool> {
    use io::Read;
    let name = entry.file_name();
    let name = name.as_encoded_bytes();
    if !entry.file_type()?.is_file() {
        return Ok(false);
    }
    if name.eq_ignore_ascii_case(b".DS_Store")
        || name.eq_ignore_ascii_case(b"Thumbs.db")
        || name.eq_ignore_ascii_case(b"desktop.ini")
    {
        return Ok(true);
    }
    if !name.starts_with(b"._") || name.len() == 2 {
        return Ok(false);
    }
    // AppleDouble has a fixed header followed by 12-byte entry descriptors.
    let mut file = File::open(entry.path())?;
    let mut header = [0; 26];
    if let Err(error) = file.read_exact(&mut header) {
        return if error.kind() == io::ErrorKind::UnexpectedEof {
            Ok(false)
        } else {
            Err(error)
        };
    }
    let count = u16::from_be_bytes([header[24], header[25]]);
    if header[..4] != [0, 5, 0x16, 7] || !matches!(&header[4..8], [0, 1 | 2, 0, 0]) || count == 0 {
        return Ok(false);
    }
    let length = file.metadata()?.len();
    let data_start = 26 + 12 * u64::from(count);
    if data_start > length {
        return Ok(false);
    }
    let mut reader = io::BufReader::new(file);
    for _ in 0..count {
        let mut descriptor = [0; 12];
        reader.read_exact(&mut descriptor)?;
        let word = |i: usize| u32::from_be_bytes(descriptor[i..i + 4].try_into().unwrap());
        let (id, offset, size) = (word(0), u64::from(word(4)), u64::from(word(8)));
        if id == 0 || offset + size > length || (size != 0 && offset < data_start) {
            return Ok(false);
        }
    }
    Ok(true)
}

/// Publish encoded bytes by staging and atomically replacing the destination.
pub fn publish_export_bytes(bytes: &[u8], destination: &Path) -> Result<Publication, Status> {
    reject_symlink(destination)?;
    let destination = local_path(destination)?;
    let parent = destination
        .parent()
        .filter(|_| destination.file_name().is_some())
        .ok_or_else(|| {
            Status::error("INVALID_DESTINATION", "Output cannot be a filesystem root")
        })?;
    let stage = Stage::new(parent)?;
    let staged = stage.0.join("export");
    NativeFileSystem
        .write_new(&staged, bytes)
        .map_err(io_error)?;
    NativeFileSystem
        .rename(&staged, &destination)
        .map_err(io_error)?;
    Ok(Publication::finish(&NativeFileSystem, parent))
}

pub(crate) fn io_error(error: io::Error) -> Status {
    Status::error("PROJECT_IO", error.to_string())
}

pub(crate) fn reject_symlink(path: &Path) -> Result<(), Status> {
    match fs::symlink_metadata(path) {
        Ok(info) if info.file_type().is_symlink() => Err(Status::error(
            "INVALID_PATH",
            format!("Symlink is not allowed: {}", path.display()),
        )),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(e)),
    }
}

/// Resolve existing ancestors, including aliases, without requiring the final path to exist.
pub(crate) fn local_path(path: &Path) -> Result<PathBuf, Status> {
    if !path.is_absolute()
        || path.to_string_lossy().contains("://")
        || path.to_string_lossy().contains('\0')
    {
        return Err(Status::error(
            "INVALID_PATH",
            "A native absolute path is required",
        ));
    }
    let mut result = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => (),
            // A Windows prefix such as `\\?\C:` is not a path to inspect by
            // itself. Wait for RootDir before accessing the filesystem.
            Component::Prefix(prefix) => result.push(prefix.as_os_str()),
            Component::ParentDir => {
                result.pop();
            }
            other => {
                result.push(other.as_os_str());
                match fs::symlink_metadata(&result) {
                    Ok(_) => {
                        result = fs::canonicalize(&result).map_err(|error| {
                            Status::error(
                                "PROJECT_IO",
                                format!("Cannot resolve {}: {error}", result.display()),
                            )
                        })?;
                    }
                    Err(e) if e.kind() == io::ErrorKind::NotFound => (),
                    Err(e) => {
                        return Err(Status::error(
                            "PROJECT_IO",
                            format!("Cannot inspect {}: {e}", result.display()),
                        ));
                    }
                }
            }
        }
    }
    Ok(result)
}

const DIRECTORY_LOCK: &str = ".zipzi.lock";

pub(crate) fn lock(directory: &Path) -> Result<File, Status> {
    try_directory_lock(directory)?.ok_or_else(|| {
        Status::error(
            "PROJECT_BUSY",
            format!("Publication lock is held in {}", directory.display()),
        )
    })
}

fn try_directory_lock(directory: &Path) -> Result<Option<File>, Status> {
    let path = directory.join(DIRECTORY_LOCK);
    #[cfg(not(windows))]
    reject_symlink(&path)?;
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    // Match the existing C++ lock protocol: flock on Unix, exclusive handle on Windows.
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Inspect the entry on the acquired handle. A separate metadata open
        // could itself hit the sharing violation while another publisher owns it.
        options
            .share_mode(0)
            .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT);
    }
    let file = match options.open(&path) {
        Ok(file) => file,
        #[cfg(windows)]
        Err(e)
            if e.raw_os_error()
                == Some(windows_sys::Win32::Foundation::ERROR_SHARING_VIOLATION as i32) =>
        {
            return Ok(None)
        }
        Err(e) => return Err(Status::error("PROJECT_BUSY", e.to_string())),
    };
    #[cfg(windows)]
    if file.metadata().map_err(io_error)?.is_symlink() {
        return Err(Status::error(
            "INVALID_PATH",
            format!("Symlink is not allowed: {}", path.display()),
        ));
    }
    #[cfg(not(windows))]
    match file.try_lock() {
        Ok(()) => (),
        Err(std::fs::TryLockError::WouldBlock) => return Ok(None),
        Err(std::fs::TryLockError::Error(e)) => {
            return Err(Status::error("PROJECT_BUSY", e.to_string()))
        }
    }
    // Never unlink: all writers must continue locking the same inode.
    Ok(Some(file))
}

fn wait_for_export_lock(
    parent: &Path,
    mut check_cancel: impl FnMut() -> Result<(), Status>,
) -> Result<File, Status> {
    loop {
        check_cancel()?;
        if let Some(lock) = try_directory_lock(parent)? {
            return Ok(lock);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

pub(crate) fn unique_name() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    format!(
        "{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

pub(crate) struct Stage(pub PathBuf);
impl Stage {
    pub fn preserve(mut self) -> PathBuf {
        std::mem::take(&mut self.0)
    }
    pub fn new(parent: &Path) -> Result<Self, Status> {
        let path = parent.join(format!(".zipzi-stage-{}", unique_name()));
        fs::create_dir(&path).map_err(io_error)?;
        Ok(Self(path))
    }
}
impl Drop for Stage {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Same-volume staging for streaming exports. Dropping an unpublished export
/// discards only its private payload.
pub struct StagedExport {
    _owner: File,
    stage: tempfile::TempDir,
    destination: PathBuf,
}

const RENDER_OWNER: &str = "owner";

impl StagedExport {
    pub fn new(
        destination: &Path,
        check_cancel: impl FnMut() -> Result<(), Status>,
    ) -> Result<Self, Status> {
        reject_symlink(destination)?;
        let destination = local_path(destination)?;
        if destination
            .file_name()
            .is_some_and(|name| name.to_string_lossy().eq_ignore_ascii_case(DIRECTORY_LOCK))
        {
            return Err(Status::error(
                "INVALID_DESTINATION",
                "The directory publication lock is reserved",
            ));
        }
        let parent = destination
            .parent()
            .filter(|_| destination.file_name().is_some())
            .ok_or_else(|| Status::error("INVALID_DESTINATION", "Expected an output name"))?;
        let _lock = wait_for_export_lock(parent, check_cancel)?;
        let identity = destination.as_os_str().as_encoded_bytes();
        let prefix = format!(
            ".zipzi-render-v1-{}-",
            crate::resources::content_sha256(identity)
        );
        clean_render_stages(parent, &prefix, identity);
        let stage = tempfile::Builder::new()
            .prefix(&prefix)
            .tempdir_in(parent)
            .map_err(io_error)?;
        let mut owner = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(stage.path().join(RENDER_OWNER))
            .map_err(io_error)?;
        owner
            .try_lock()
            .map_err(|error| Status::error("PROJECT_BUSY", error.to_string()))?;
        owner.write_all(identity).map_err(io_error)?;
        owner.sync_all().map_err(io_error)?;
        Ok(Self {
            _owner: owner,
            stage,
            destination,
        })
    }

    pub fn payload(&self) -> PathBuf {
        self.stage.path().join("payload")
    }

    /// The caller checks ownership of any previous output while the publication
    /// lock is held. Check cancellation while waiting and after validation,
    /// immediately before the first publishing rename.
    pub fn publish(
        self,
        overwrite: bool,
        check_previous: impl FnOnce(&Path, &fs::Metadata) -> Result<(), Status>,
        mut check_cancel: impl FnMut() -> Result<(), Status>,
    ) -> Result<Publication, Status> {
        let payload = self.payload();
        let files = NativeFileSystem;
        let parent = self.destination.parent().expect("staging has a parent");
        let _lock = wait_for_export_lock(parent, &mut check_cancel)?;
        let previous = match fs::symlink_metadata(&self.destination) {
            Ok(metadata) => {
                if !overwrite {
                    return Err(Status::error("DESTINATION_EXISTS", "Output already exists"));
                }
                if metadata.file_type().is_symlink() {
                    return Err(Status::error("INVALID_DESTINATION", "Output is a symlink"));
                }
                check_previous(&self.destination, &metadata)?;
                Some(metadata)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(io_error(error)),
        };
        check_cancel()?;
        if let Some(metadata) = previous {
            if metadata.is_dir() {
                replace_directory(&self.stage, &payload, &self.destination)?;
            } else {
                files
                    .rename(&payload, &self.destination)
                    .map_err(io_error)?;
            }
        } else {
            rename_new(&payload, &self.destination).map_err(|error| {
                if error.kind() == io::ErrorKind::AlreadyExists {
                    Status::error("DESTINATION_EXISTS", "Output already exists")
                } else {
                    io_error(error)
                }
            })?;
        }
        Ok(Publication::finish(&files, parent))
    }
}

/// Inspect only the stages for this exact destination. An incomplete marker
/// or an owner holding the lease is left intact.
fn clean_render_stages(parent: &Path, prefix: &str, identity: &[u8]) {
    use std::io::Read;
    let Ok(entries) = fs::read_dir(parent) else {
        return;
    };
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with(prefix))
            || !entry.file_type().is_ok_and(|kind| kind.is_dir())
        {
            continue;
        }
        let path = entry.path();
        let marker = path.join(RENDER_OWNER);
        if !fs::symlink_metadata(&marker)
            .is_ok_and(|info| info.is_file() && info.len() == identity.len() as u64)
        {
            continue;
        }
        let Ok(mut owner) = OpenOptions::new().read(true).write(true).open(&marker) else {
            continue;
        };
        if owner.try_lock().is_err() {
            continue;
        }
        let mut marker_bytes = vec![0; identity.len()];
        let matches = owner.read_exact(&mut marker_bytes).is_ok() && marker_bytes == identity;
        drop(owner);
        if matches {
            // Stage creation and reclamation share the parent lock.
            let _ = fs::remove_dir_all(path);
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn flagged_rename(from: &Path, to: &Path, mode: libc::c_uint) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // Both path arguments live through the syscall and are NUL terminated.
    #[cfg(target_os = "macos")]
    let result = unsafe { libc::renamex_np(from.as_ptr(), to.as_ptr(), mode) };
    #[cfg(target_os = "linux")]
    let result = unsafe {
        libc::renameat2(
            libc::AT_FDCWD,
            from.as_ptr(),
            libc::AT_FDCWD,
            to.as_ptr(),
            mode,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(target_os = "macos")]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    flagged_rename(from, to, libc::RENAME_EXCL)
}

#[cfg(target_os = "linux")]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    flagged_rename(from, to, libc::RENAME_NOREPLACE)
}

#[cfg(windows)]
fn rename_new(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::MoveFileExW;
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let (from, to) = (wide(from), wide(to));
    // Both strings live through the call and local_path has rejected interior NULs.
    let result = unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), 0) };
    if result != 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
fn rename_new(_from: &Path, _to: &Path) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "Atomic output publication is unavailable",
    ))
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn replace_directory(
    stage: &tempfile::TempDir,
    payload: &Path,
    destination: &Path,
) -> Result<(), Status> {
    #[cfg(target_os = "macos")]
    const MODE: libc::c_uint = libc::RENAME_SWAP;
    #[cfg(target_os = "linux")]
    const MODE: libc::c_uint = libc::RENAME_EXCHANGE;
    match flagged_rename(payload, destination, MODE) {
        Err(error)
            if error.kind() == io::ErrorKind::Unsupported
                || error.raw_os_error() == Some(libc::ENOTSUP) =>
        {
            replace_directory_with_backup(stage, payload, destination)
        }
        result => result.map_err(io_error),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn replace_directory(
    stage: &tempfile::TempDir,
    payload: &Path,
    destination: &Path,
) -> Result<(), Status> {
    replace_directory_with_backup(stage, payload, destination)
}

fn replace_directory_with_backup(
    stage: &tempfile::TempDir,
    payload: &Path,
    destination: &Path,
) -> Result<(), Status> {
    let backup = Stage::new(stage.path().parent().expect("staging has a parent"))?;
    let previous = backup.0.join("previous");
    rename_new(destination, &previous).map_err(io_error)?;
    if let Err(error) = rename_new(payload, destination) {
        if let Err(rollback) = rename_new(&previous, destination) {
            let recovery = backup.preserve().join("previous");
            return Err(Status::error(
                "ROLLBACK_FAILED",
                format!(
                    "Publication failed: {error}; rollback failed: {rollback}; recover from {}",
                    recovery.display()
                ),
            ));
        }
        return Err(io_error(error));
    }
    Ok(())
}

#[derive(Debug, Default)]
pub struct Publication {
    pub warnings: Vec<String>,
    /// Content conversion notes; these do not indicate a durability failure.
    pub notices: Vec<String>,
}
impl Publication {
    pub fn durable(&self) -> bool {
        self.warnings.is_empty()
    }

    pub(crate) fn finish(files: &dyn FileSystem, parent: &Path) -> Self {
        let mut result = Self::default();
        if let Err(e) = files.sync_directory(parent) {
            result.warnings.push(format!(
                "Published, but directory synchronization failed: {e}"
            ));
        }
        #[cfg(not(unix))]
        result
            .warnings
            .push("Published; directory synchronization is not available on this platform".into());
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_export_keeps_old_file_on_cancel_and_reaps_proven_residue() {
        let temp = tempfile::tempdir().unwrap();
        let destination = temp.path().canonicalize().unwrap().join("movie.mp4");
        fs::write(&destination, b"old").unwrap();
        let stage = StagedExport::new(&destination, || Ok(())).unwrap();
        let live = stage.stage.path().to_owned();
        let abandoned = StagedExport::new(&destination, || Ok(())).unwrap();
        let StagedExport {
            _owner,
            stage: abandoned,
            ..
        } = abandoned;
        let abandoned = abandoned.keep();
        drop(_owner);
        let unrelated = temp.path().join(".zipzi-render-v1-unrelated");
        fs::create_dir(&unrelated).unwrap();
        let retry = StagedExport::new(&destination, || Ok(())).unwrap();
        assert!(live.is_dir());
        assert!(!abandoned.exists());
        assert!(unrelated.is_dir());
        let payload = retry.payload();
        fs::write(&payload, b"new").unwrap();
        let validated = std::cell::Cell::new(false);
        let result = retry.publish(
            true,
            |_, _| {
                validated.set(true);
                Ok(())
            },
            || {
                if validated.get() {
                    Err(Status::error("CANCELLED", "cancelled before rename"))
                } else {
                    Ok(())
                }
            },
        );
        assert_eq!(result.unwrap_err().code, "CANCELLED");
        assert_eq!(fs::read(&destination).unwrap(), b"old");
        assert!(!payload.exists());
    }

    #[test]
    fn streaming_export_waits_for_the_publication_lock_and_can_cancel_while_waiting() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("frames");
        let stage = StagedExport::new(&path, || Ok(())).unwrap();
        fs::write(stage.payload(), b"finished render").unwrap();
        let mut other_publication = Some(lock(temp.path()).unwrap());

        let mut attempts = 0;
        let error = StagedExport::new(&temp.path().join("other"), || {
            attempts += 1;
            if attempts == 1 {
                Ok(())
            } else {
                Err(Status::error("CANCELLED", "cancelled while waiting"))
            }
        })
        .err()
        .expect("staging should stop on cancellation");
        assert_eq!(error.code, "CANCELLED");

        let mut attempts = 0;
        stage
            .publish(
                false,
                |_, _| unreachable!(),
                || {
                    attempts += 1;
                    if attempts == 2 {
                        drop(other_publication.take());
                    }
                    Ok(())
                },
            )
            .unwrap();
        assert!(other_publication.is_none());
        assert_eq!(fs::read(path).unwrap(), b"finished render");
    }

    #[test]
    fn streaming_export_restores_previous_directory_when_replacement_fails() {
        let temp = tempfile::tempdir().unwrap();
        let destination = temp.path().canonicalize().unwrap().join("frames");
        fs::create_dir(&destination).unwrap();
        fs::write(destination.join("frame.png"), b"previous").unwrap();

        let failed = StagedExport::new(&destination, || Ok(())).unwrap();
        let stage_path = failed.stage.path().to_owned();
        let error = replace_directory_with_backup(&failed.stage, &failed.payload(), &destination)
            .unwrap_err();
        assert_eq!(error.code, "PROJECT_IO");
        assert_eq!(
            fs::read(destination.join("frame.png")).unwrap(),
            b"previous"
        );
        drop(failed);
        assert!(!stage_path.exists());

        let retry = StagedExport::new(&destination, || Ok(())).unwrap();
        let payload = retry.payload();
        fs::create_dir(&payload).unwrap();
        fs::write(payload.join("frame.png"), b"updated").unwrap();
        retry.publish(true, |_, _| Ok(()), || Ok(())).unwrap();
        assert_eq!(fs::read(destination.join("frame.png")).unwrap(), b"updated");
    }

    #[cfg(windows)]
    #[test]
    fn existing_case_aliases_resolve_to_same_project_path() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join("MixedCase 中文 Project");
        fs::create_dir(&directory).unwrap();
        let alias = folder.path().join("mixedcase 中文 project");
        assert_eq!(local_path(&directory).unwrap(), local_path(&alias).unwrap());
        assert!(local_path(Path::new("C:relative.zipzi")).is_err());
        assert!(local_path(Path::new("relative.zipzi")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn occupied_destination_preserves_both_files_until_retry() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = tempfile::tempdir().unwrap();
        let old = folder.path().join("old 中文");
        let new = folder.path().join("new 中文");
        fs::write(&old, b"old").unwrap();
        NativeFileSystem.write_new(&new, b"new").unwrap();
        let occupied = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&old)
            .unwrap();
        assert!(NativeFileSystem.rename(&new, &old).is_err());
        assert_eq!(fs::read(&new).unwrap(), b"new");
        drop(occupied);
        assert_eq!(fs::read(&old).unwrap(), b"old");
        NativeFileSystem.rename(&new, &old).unwrap();
        assert_eq!(fs::read(&old).unwrap(), b"new");
        assert!(!new.exists());
        assert!(!Publication::finish(&NativeFileSystem, folder.path()).durable());
    }

    #[cfg(windows)]
    #[test]
    fn symlink_rejection_when_creation_is_permitted() {
        let folder = tempfile::tempdir().unwrap();
        let target = folder.path().join("target");
        let link = folder.path().join("link");
        fs::create_dir(&target).unwrap();
        match std::os::windows::fs::symlink_dir(&target, &link) {
            Ok(()) => {}
            Err(error) if error.raw_os_error() == Some(1314) => {
                eprintln!(
                    "MISSING COVERAGE: Windows symlink creation needs Developer Mode or privilege"
                );
                return;
            }
            Err(error) => panic!("create symlink: {error}"),
        }
        assert!(reject_symlink(&link).is_err());
        assert_eq!(local_path(&link).unwrap(), local_path(&target).unwrap());
    }

    #[test]
    #[cfg(windows)]
    fn local_path_resolves_windows_drive_and_verbatim_prefixes() {
        let directory = std::env::temp_dir();
        let canonical = fs::canonicalize(&directory).unwrap();
        let suffix = format!("zipzi-missing-{}", unique_name());
        for root in [directory, canonical.clone()] {
            assert_eq!(
                local_path(&root.join(&suffix).join("project.zipzi.json")).unwrap(),
                canonical.join(&suffix).join("project.zipzi.json"),
            );
        }
    }

    #[test]
    fn project_lock_child_probe() {
        let Some(path) = std::env::var_os("ZIPZI_TEST_PROJECT_LOCK") else {
            return;
        };
        let acquired = lock(Path::new(&path)).is_ok();
        assert_eq!(
            acquired,
            std::env::var_os("ZIPZI_TEST_EXPECT_LOCK").is_some()
        );
    }

    #[test]
    fn project_lock_excludes_another_process_then_releases() {
        let folder = tempfile::tempdir().unwrap();
        let directory = folder.path().join("中文 project");
        fs::create_dir(&directory).unwrap();
        let run = |expect_lock: bool| {
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "filesystem::tests::project_lock_child_probe"])
                .env("ZIPZI_TEST_PROJECT_LOCK", &directory)
                .env_remove("ZIPZI_TEST_EXPECT_LOCK");
            if expect_lock {
                command.env("ZIPZI_TEST_EXPECT_LOCK", "1");
            }
            let output = command.output().unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stdout)
            );
        };
        let held = lock(&directory).unwrap();
        run(false);
        drop(held);
        run(true);
        assert!(directory.join(".zipzi.lock").is_file());
    }

    #[test]
    fn os_metadata_matches_known_sidecars_only() {
        let directory = tempfile::tempdir().unwrap();
        let classify = |name: &str, bytes: &[u8]| {
            let path = directory.path().join(name);
            fs::write(&path, bytes).unwrap();
            let entry = fs::read_dir(directory.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap();
            let result = is_os_metadata_file(&entry).unwrap();
            fs::remove_file(path).unwrap();
            result
        };
        let apple_double = include_bytes!("../../../fixtures/appledouble-resource-fork.bin");
        for ignored in [
            ".DS_Store",
            ".ds_store",
            "Thumbs.db",
            "thumbs.db",
            "desktop.ini",
            "Desktop.ini",
            "._skeleton.json",
            "._images",
        ] {
            assert!(
                classify(ignored, apple_double),
                "{ignored} should be treated as OS metadata"
            );
        }
        for managed_or_user in [
            "skeleton.json",
            "notes.txt",
            ".gitignore",
            ".env",
            "._",
            "DS_Store",
            "my_Thumbs.db",
            "desktop.ini.bak",
        ] {
            assert!(
                !classify(managed_or_user, apple_double),
                "{managed_or_user} must not be treated as OS metadata"
            );
        }
        assert!(!classify("._editable", b"hand-authored contents"));
        assert!(!classify("._truncated", &apple_double[..26]));
        let mut invalid = *apple_double;
        invalid[37] = 1; // Resource fork extends past EOF.
        assert!(!classify("._invalid", &invalid));
    }
}
