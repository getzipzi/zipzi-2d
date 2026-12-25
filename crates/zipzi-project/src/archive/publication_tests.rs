use super::tests::{fixture, io, native_bytes};
use super::*;
use std::{
    io::{self, SeekFrom},
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Create,
    Write,
    Finalize,
    Sync,
    Publish,
    Directory,
    Race,
    ExternalChange,
    CancelAfterPublish,
}
struct Injected {
    fault: Fault,
    target: PathBuf,
    cancelled: Arc<AtomicBool>,
}
struct Stream<'a> {
    file: &'a mut File,
    fault: Fault,
}
impl Write for Stream<'_> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.fault == Fault::Write
            || (self.fault == Fault::Finalize && b.starts_with(b"PK\x01\x02"))
        {
            return Err(io::Error::other("injected stream failure"));
        }
        self.file.write(b)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
impl Seek for Stream<'_> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.file.seek(p)
    }
}
impl ArchiveFileSystem for Injected {
    fn create_staging(&self, parent: &Path) -> io::Result<ArchiveStaging> {
        if self.fault == Fault::Create {
            return Err(io::Error::other("injected create failure"));
        }
        NativeArchiveFileSystem.create_staging(parent)
    }
    fn staging_stream<'a>(&self, file: &'a mut File) -> Box<dyn ArchiveStream + 'a> {
        Box::new(Stream {
            file,
            fault: self.fault,
        })
    }
    fn sync_file(&self, file: &File) -> io::Result<()> {
        if self.fault == Fault::Sync {
            return Err(io::Error::other("injected sync failure"));
        }
        if self.fault == Fault::ExternalChange {
            fs::write(&self.target, b"changed by another writer")?;
        }
        NativeArchiveFileSystem.sync_file(file)
    }
    fn publish_no_replace(&self, stage: &Path, target: &Path) -> io::Result<()> {
        if self.fault == Fault::Race {
            fs::write(target, b"racing creator")?;
        }
        if self.fault == Fault::Publish {
            return Err(io::Error::other("injected publish failure"));
        }
        NativeArchiveFileSystem.publish_no_replace(stage, target)?;
        if self.fault == Fault::CancelAfterPublish {
            self.cancelled.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
    fn publish_replace(&self, stage: &Path, target: &Path) -> io::Result<()> {
        if self.fault == Fault::Publish {
            return Err(io::Error::other("injected publish failure"));
        }
        NativeArchiveFileSystem.publish_replace(stage, target)?;
        if self.fault == Fault::CancelAfterPublish {
            self.cancelled.store(true, Ordering::SeqCst);
        }
        Ok(())
    }
    fn sync_directory(&self, parent: &Path) -> io::Result<()> {
        if self.fault == Fault::Directory {
            return Err(io::Error::other("injected directory sync failure"));
        }
        NativeArchiveFileSystem.sync_directory(parent)
    }
    fn acquire_lock(&self, target: &Path) -> io::Result<ArchiveLock> {
        NativeArchiveFileSystem.acquire_lock(target)
    }
}
fn stage_count(root: &Path) -> usize {
    fs::read_dir(root)
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with(".zipzi-stage-"))
        .count()
}

#[test]
fn abandoned_archive_child() {
    let Some(root) = std::env::var_os("ZIPZI_ARCHIVE_MAINTENANCE_FIXTURE") else {
        return;
    };
    let root = PathBuf::from(root);
    let resources = ProjectArchiveStore::new(root.join("private"))
        .new_resources()
        .unwrap();
    fs::write(resources.path().join("input.zip"), b"abandoned input copy").unwrap();
    let stage = NativeArchiveFileSystem.create_staging(&root).unwrap();
    fs::write(
        root.join("abandoned.json"),
        serde_json::to_vec(&serde_json::json!({
            "working_set": resources.path(), "stage": stage.path,
        }))
        .unwrap(),
    )
    .unwrap();
    // Abrupt process exit releases OS locks but never runs TempDir/TempPath drops.
    std::process::exit(0);
}

#[test]
fn normal_open_and_save_reclaim_crashed_owner_but_preserve_live_and_foreign_files() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("private");
    let store = io(&cache);
    let live = ProjectResourceLease::create(&cache, ProjectDiskBudget::default()).unwrap();
    let live_stage = NativeArchiveFileSystem.create_staging(root.path()).unwrap();
    let foreign = cache.join("zipzi-working-foreign");
    fs::create_dir(&foreign).unwrap();
    let foreign_stage = root.path().join(".zipzi-stage-foreign.zipzi");
    fs::write(&foreign_stage, b"foreign").unwrap();
    let lock = root.path().join(".source.zipzi.lock");
    fs::write(&lock, b"persistent lock").unwrap();
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "archive::publication_tests::abandoned_archive_child",
            "--nocapture",
        ])
        .env("ZIPZI_ARCHIVE_MAINTENANCE_FIXTURE", root.path())
        .output()
        .unwrap();
    assert!(
        child.status.success(),
        "{}",
        String::from_utf8_lossy(&child.stderr)
    );
    let abandoned: serde_json::Value =
        serde_json::from_slice(&fs::read(root.path().join("abandoned.json")).unwrap()).unwrap();
    let old_resources = Path::new(abandoned["working_set"].as_str().unwrap());
    let old_stage = Path::new(abandoned["stage"].as_str().unwrap());
    let old_owner = PathBuf::from(format!("{}.owner.json", old_stage.display()));
    assert!(old_resources.exists() && old_stage.exists() && old_owner.exists());
    let doc = fixture(root.path());
    let input = root.path().join("source.zipzi");
    fs::write(&input, native_bytes(&doc, root.path())).unwrap();
    let original = fs::read(&input).unwrap();
    // No explicit maintenance call: the same production path serves Editor and SDK.
    let opened = store.clone().load(&input, || true).unwrap();
    assert!(!old_resources.exists());
    assert!(live.path().exists() && foreign.exists());
    assert!(
        old_stage.exists(),
        "source directories are only scanned when saving there"
    );
    let receipt = store
        .save(
            &opened.document,
            &opened.resources,
            &root.path().join("saved.zipzi"),
            None,
            || true,
        )
        .unwrap();
    assert!(receipt.published);
    assert_eq!(receipt.durable, cfg!(unix));
    assert!(!old_stage.exists() && !old_owner.exists());
    assert!(live_stage.path.exists() && foreign_stage.exists());
    assert!(live.path().exists() && foreign.exists() && !opened.resources.is_empty());
    assert_eq!(fs::read(&lock).unwrap(), b"persistent lock");
    assert_eq!(fs::read(&input).unwrap(), original);
}

#[test]
fn first_draft_save_reclaims_working_sets_before_creating_resources() {
    let root = tempfile::tempdir().unwrap();
    let cache = root.path().join("private");
    let child = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "archive::publication_tests::abandoned_archive_child",
            "--nocapture",
        ])
        .env("ZIPZI_ARCHIVE_MAINTENANCE_FIXTURE", root.path())
        .output()
        .unwrap();
    assert!(child.status.success());
    let abandoned: serde_json::Value =
        serde_json::from_slice(&fs::read(root.path().join("abandoned.json")).unwrap()).unwrap();
    let path = Path::new(abandoned["working_set"].as_str().unwrap());
    assert!(path.exists());
    let doc = fixture(root.path());
    let store = io(&cache);
    let result = store
        .save(
            &doc.document,
            &doc.resources,
            &root.path().join("draft.zipzi"),
            None,
            || true,
        )
        .unwrap();
    assert!(result.published);
    assert!(!path.exists());
}

#[test]
fn failures_before_publication_preserve_old_target_and_remove_staging() {
    let root = tempfile::tempdir().unwrap();
    let doc = fixture(root.path());
    let input = root.path().join("input.zipzi");
    fs::write(&input, native_bytes(&doc, root.path())).unwrap();
    let opened = io(root.path()).load(&input, || true).unwrap();
    let target = root.path().join("目标 with spaces.zipzi");
    for existing in [false, true] {
        for fault in [
            Fault::Create,
            Fault::Write,
            Fault::Finalize,
            Fault::Sync,
            Fault::Publish,
        ] {
            let baseline = if existing {
                fs::write(&target, b"old complete archive").unwrap();
                Some(io(root.path()).fingerprint(&target, || true).unwrap())
            } else {
                let _ = fs::remove_file(&target);
                None
            };
            let injected = Injected {
                fault,
                target: target.clone(),
                cancelled: Arc::new(AtomicBool::new(false)),
            };
            let store = io(root.path()).with_filesystem(Arc::new(injected));
            assert!(store
                .save(
                    &opened.document,
                    &opened.resources,
                    &target,
                    baseline.as_ref(),
                    || true
                )
                .is_err());
            if existing {
                assert_eq!(fs::read(&target).unwrap(), b"old complete archive");
            } else {
                assert!(!target.exists());
            }
            assert_eq!(stage_count(root.path()), 0);
        }
    }
}

#[test]
fn cancellation_directory_failure_and_no_replace_race_obey_commit_boundary() {
    let root = tempfile::tempdir().unwrap();
    let doc = fixture(root.path());
    let input = root.path().join("input.zipzi");
    fs::write(&input, native_bytes(&doc, root.path())).unwrap();
    let opened = io(root.path()).load(&input, || true).unwrap();
    for fault in [
        Fault::None,
        Fault::Directory,
        Fault::Race,
        Fault::CancelAfterPublish,
    ] {
        let target = root.path().join("save.zipzi");
        let _ = fs::remove_file(&target);
        let cancelled = Arc::new(AtomicBool::new(false));
        let store = io(root.path()).with_filesystem(Arc::new(Injected {
            fault,
            target: target.clone(),
            cancelled: cancelled.clone(),
        }));
        let result = store.save(&opened.document, &opened.resources, &target, None, || {
            !cancelled.load(Ordering::SeqCst)
        });
        if fault == Fault::Race {
            assert!(result.is_err());
            assert_eq!(fs::read(&target).unwrap(), b"racing creator");
        } else {
            let receipt = result.unwrap();
            assert!(receipt.published);
            assert_eq!(receipt.durable, cfg!(unix) && fault != Fault::Directory);
            assert_eq!(
                receipt.fingerprint,
                store.fingerprint(&target, || true).unwrap()
            );
        }
        assert_eq!(stage_count(root.path()), 0);
    }
    let target = root.path().join("cancelled.zipzi");
    let mut count = 0;
    assert!(io(root.path())
        .save(&opened.document, &opened.resources, &target, None, || {
            count += 1;
            count < 8
        })
        .is_err());
    assert!(!target.exists());
    assert_eq!(stage_count(root.path()), 0);
}

#[test]
fn full_fingerprint_is_rechecked_after_sync_and_deleted_baselines_conflict() {
    let root = tempfile::tempdir().unwrap();
    let doc = fixture(root.path());
    let target = root.path().join("input.zipzi");
    fs::write(&target, native_bytes(&doc, root.path())).unwrap();
    let store = io(root.path());
    let opened = store.load(&target, || true).unwrap();
    let store = store.with_filesystem(Arc::new(Injected {
        fault: Fault::ExternalChange,
        target: target.clone(),
        cancelled: Arc::new(AtomicBool::new(false)),
    }));
    assert!(
        matches!(store.save(&opened.document, &opened.resources, &target, Some(&opened.metadata.fingerprint), || true), Err(ArchiveError::Document {code, ..}) if code == "PROJECT_CONFLICT")
    );
    assert_eq!(fs::read(&target).unwrap(), b"changed by another writer");
    fs::remove_file(&target).unwrap();
    assert!(
        matches!(store.save(&opened.document, &opened.resources, &target, Some(&opened.metadata.fingerprint), || true), Err(ArchiveError::Document {code, ..}) if code == "PROJECT_CONFLICT")
    );
    assert!(!target.exists());
}

#[test]
fn directory_symlink_and_hardlink_targets_are_never_replaced() {
    let root = tempfile::tempdir().unwrap();
    let doc = fixture(root.path());
    let target = root.path().join("directory.zipzi");
    fs::create_dir(&target).unwrap();
    let store = io(root.path());
    assert!(store
        .save(&doc.document, &doc.resources, &target, None, || true)
        .is_err());
    assert!(target.is_dir());
    #[cfg(unix)]
    {
        let file = root.path().join("original");
        fs::write(&file, b"original").unwrap();
        let symlink = root.path().join("symlink");
        std::os::unix::fs::symlink(&file, &symlink).unwrap();
        let hardlink = root.path().join("hardlink");
        fs::hard_link(&file, &hardlink).unwrap();
        for path in [&symlink, &hardlink] {
            assert!(store
                .save(&doc.document, &doc.resources, path, None, || true)
                .is_err());
        }
        assert_eq!(fs::read(file).unwrap(), b"original");
    }
}

#[test]
fn archive_lock_child_probe() {
    let Some(path) = std::env::var_os("ZIPZI_TEST_ARCHIVE_LOCK") else {
        return;
    };
    assert_eq!(
        NativeArchiveFileSystem
            .acquire_lock(Path::new(&path))
            .is_ok(),
        std::env::var_os("ZIPZI_TEST_EXPECT_LOCK").is_some()
    );
}
#[test]
fn archive_lock_has_stable_identity_across_processes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("中文 with spaces.zipzi");
    let run = |success| {
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "archive::publication_tests::archive_lock_child_probe",
            ])
            .env("ZIPZI_TEST_ARCHIVE_LOCK", &path)
            .env_remove("ZIPZI_TEST_EXPECT_LOCK");
        if success {
            command.env("ZIPZI_TEST_EXPECT_LOCK", "1");
        }
        let out = command.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
    };
    let held = NativeArchiveFileSystem.acquire_lock(&path).unwrap();
    run(false);
    drop(held);
    run(true);
    assert!(root.path().join(".中文 with spaces.zipzi.lock").is_file());
}

#[test]
fn save_progress_counts_payload_and_only_reports_published_after_commit() {
    let root = tempfile::tempdir().unwrap();
    let doc = fixture(root.path());
    let input = root.path().join("input.zipzi");
    fs::write(&input, native_bytes(&doc, root.path())).unwrap();
    let opened = io(root.path()).load(&input, || true).unwrap();
    for fault in [
        Fault::None,
        Fault::Finalize,
        Fault::Publish,
        Fault::Directory,
    ] {
        let progress = ProjectSaveProgress::default();
        let mut store = io(root.path()).with_filesystem(Arc::new(Injected {
            fault,
            target: root.path().join("unused"),
            cancelled: Arc::new(AtomicBool::new(false)),
        }));
        store.set_save_progress(Some(progress.clone()));
        let target = root
            .path()
            .join(format!("progress-{}.zipzi", uuid::Uuid::new_v4()));
        let mut saw_writing = false;
        let result = store.save(&opened.document, &opened.resources, &target, None, || {
            let state = progress.state();
            assert!(state.completed_bytes <= state.total_bytes);
            if state.stage == ProjectSaveStage::Writing {
                saw_writing = true;
            }
            true
        });
        assert!(saw_writing);
        let state = progress.state();
        assert_eq!(state.completed_bytes, state.total_bytes);
        assert!(state.total_bytes > 0);
        if matches!(fault, Fault::None | Fault::Directory) {
            let receipt = result.unwrap();
            assert_eq!(state.stage, ProjectSaveStage::Published);
            assert_eq!(
                state.total_bytes,
                receipt.asset_bytes
                    + receipt.document_bytes
                    + ZipArchive::new(File::open(target).unwrap())
                        .unwrap()
                        .by_name("format.json")
                        .unwrap()
                        .size()
            );
            assert_eq!(receipt.durable, fault != Fault::Directory && cfg!(unix));
        } else {
            assert!(result.is_err());
            assert_ne!(state.stage, ProjectSaveStage::Published);
            assert!(!target.exists());
        }
    }
}

#[test]
fn function_upgrade_preserves_the_old_archive_until_publication_and_can_retry() {
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("upgrade.zipzi");
    let original = include_bytes!("../../../../fixtures/function/legacy/blink-v48.zipzi");
    fs::write(&target, original).unwrap();
    let reader = io(dir.path());
    let opened = reader.load(&target, || true).unwrap();
    assert_eq!(opened.document_version, 48);
    let expected = Some(&opened.metadata.fingerprint);
    assert!(reader
        .save(
            &opened.document,
            &Default::default(),
            &target,
            expected,
            || true
        )
        .is_err());
    assert_eq!(fs::read(&target).unwrap(), original);
    for fault in [
        Fault::Create,
        Fault::Write,
        Fault::Finalize,
        Fault::Sync,
        Fault::Publish,
        Fault::Directory,
    ] {
        let injected = Injected {
            fault,
            target: target.clone(),
            cancelled: Arc::default(),
        };
        let io = reader.clone().with_filesystem(Arc::new(injected));
        let result = io.save(
            &opened.document,
            &opened.resources,
            &target,
            expected,
            || true,
        );
        assert_eq!(stage_count(dir.path()), 0);
        if fault == Fault::Directory {
            let receipt = result.unwrap();
            assert!(receipt.published);
            assert!(!receipt.durable);
            let loaded = reader.load(&target, || true).unwrap();
            assert_eq!(
                loaded.document_version,
                crate::codec::CURRENT_DOCUMENT_VERSION
            );
            assert_eq!(loaded.metadata.fingerprint, receipt.fingerprint);
            assert_eq!(
                loaded.document.function_data().unwrap(),
                opened.document.function_data().unwrap()
            );
        } else {
            assert!(result.is_err());
            assert_eq!(fs::read(&target).unwrap(), original);
            assert_eq!(
                reader.fingerprint(&target, || true).unwrap(),
                opened.metadata.fingerprint
            );
        }
    }
}
