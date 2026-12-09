use super::setup;
use crate::{project::ImportKind, settings::Settings, status::ProblemOrigin};
use gpui_kit::{
    App, AppContext as _, ExternalPaths, FileDropEvent, Keystroke, ParentElement as _, Pixels,
    PlatformInput, Point, TestAppContext, Window, component::WindowExt, test::TestWindowExt,
};
use std::{path::PathBuf, time::Duration};

fn drop_files(
    window: &mut Window,
    position: Point<Pixels>,
    paths: impl IntoIterator<Item = PathBuf>,
    cx: &mut App,
) {
    window.dispatch_event(
        PlatformInput::FileDrop(FileDropEvent::Entered {
            position,
            paths: ExternalPaths(paths.into_iter().collect()),
        }),
        cx,
    );
    window.render_frame(cx);
    window.dispatch_event(
        PlatformInput::FileDrop(FileDropEvent::Submit { position }),
        cx,
    );
}

#[gpui_kit::test]
fn file_drop_opens_and_imports_a_mixed_batch_in_order(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let directory = harness._config_dir.path();
    let project = directory.join("角色.ZIPZI");
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::save_fixture(&mut session, &project).unwrap();
    let broken = directory.join("broken.psd");
    std::fs::write(&broken, b"bad").unwrap();
    let source =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../zipzi-psd/tests/fixtures/layered.psd");
    cx.update_window(harness.window, |_, window, cx| {
        let position = window.find("canvas-body").bounds().center();
        window.dispatch_keystroke(Keystroke::parse("f24").unwrap(), cx);
        assert!(window.last_input_was_keyboard());
        drop_files(
            window,
            position,
            [
                project.clone(),
                broken.clone(),
                directory.join("notes.json"),
                source,
            ],
            cx,
        );
    })
    .unwrap();
    for _ in 0..3 {
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(Duration::from_millis(100));
    }
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_paths());
    harness.view.read_with(cx, |view, cx| {
        let documents = view.editor.documents();
        assert_eq!(documents.len(), 3);
        assert_eq!(documents[1].path, Some(project.canonicalize().unwrap()));
        assert_eq!(view.editor.active_id(), Some(documents[2].id));
        assert_eq!(documents[2].title.as_deref(), Some("layered"));
        assert!(documents[2].path.is_none() && documents[2].modified);
        assert_eq!(cx.global::<Settings>().recent_files.paths.len(), 1);
        let problems = view.feedback.bar.read(cx).problems.read(cx);
        let failed_sources: Vec<_> = problems
            .reports()
            .iter()
            .filter_map(|report| match &report.origin {
                ProblemOrigin::Load {
                    document: None,
                    source,
                } => Some(source),
                _ => None,
            })
            .collect();
        assert_eq!(failed_sources, [&broken]);
        assert!(!view.has_queued_files());
    });
}

#[gpui_kit::test]
fn file_drop_on_welcome_resolves_a_moc3_when_welcome_is_frontmost(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/external_v50");
    let directory = harness._config_dir.path();
    let source = directory.join("model.MOC3");
    std::fs::copy(fixture.join("model.moc3"), &source).unwrap();
    std::fs::copy(
        fixture.join("texture_00.png"),
        directory.join("texture_00.png"),
    )
    .unwrap();
    let entry = std::fs::read_to_string(fixture.join("model.model3.json")).unwrap();
    std::fs::write(
        directory.join("model.model3.JSON"),
        entry.replace("model.moc3", "model.MOC3"),
    )
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.replace_editor(zipzi_editor_core::Editor::empty(), cx);
            view.show_welcome(window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let position = window.find("welcome-panel").bounds().center();
        window.open_dialog(cx, |dialog, _, _| dialog.child("Blocking dialog"));
        window.render_frame(cx);
        drop_files(window, position, [source.clone()], cx);
        assert!(harness.view.read(cx).welcome.is_some());
        assert!(!harness.view.read(cx).has_queued_files());
        assert_eq!(harness.view.read(cx).editor.pending_io_count(), 0);
        window.close_dialog(cx);
        window.render_frame(cx);
        drop_files(window, position, [directory.join("notes.json")], cx);
        assert!(window.has_active_dialog(cx));
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        assert!(window.has_active_dialog(cx));
        let position = window.find("welcome-panel").bounds().center();
        drop_files(window, position, [source], cx);
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document_count(), 1);
        assert_eq!(view.editor.document().unwrap().import_name(), Some("model"));
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
}

#[gpui_kit::test]
fn file_drop_distinguishes_spine_and_cubism_json(cx: &mut TestAppContext) {
    use std::fs;
    let harness = setup(cx);
    let dir = harness._config_dir.path();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let cubism = fixtures.join("external_v50");
    for name in ["model.moc3", "texture_00.png"] {
        fs::copy(cubism.join(name), dir.join(name)).unwrap();
    }
    for name in ["actor.model3.JSON", "renamed.json"] {
        fs::copy(cubism.join("model.model3.json"), dir.join(name)).unwrap();
    }
    let spine = fixtures.join("spine_compat");
    let mut source = vec![0xef, 0xbb, 0xbf];
    source.extend(fs::read(spine.join("source-3.7.json")).unwrap());
    fs::write(dir.join("skeleton.JSON"), source).unwrap();
    fs::copy(spine.join("reach-4.2.skel"), dir.join("binary.skel")).unwrap();
    fs::copy(
        fixtures.join("external_v50/texture_00.png"),
        dir.join("page.png"),
    )
    .unwrap();
    for stem in ["binary", "skeleton"] {
        fs::write(
            dir.join(format!("{stem}.atlas")),
            "page.png\nsize: 16,16\ntile\nbounds: 0,0,16,16",
        )
        .unwrap();
    }
    let loose = dir.join("unpacked");
    let images = loose.join("images/hand");
    fs::create_dir_all(&images).unwrap();
    fs::copy(dir.join("page.png"), images.join("tile.png")).unwrap();
    let mut json: serde_json::Value =
        serde_json::from_slice(&fs::read(spine.join("source-3.7.json")).unwrap()).unwrap();
    json["skeleton"]["images"] = "./images/".into();
    json["skins"]["default"]["hand"]["tile"]["path"] = "hand/tile".into();
    fs::write(loose.join("loose.json"), json.to_string()).unwrap();
    for (name, text) in [
        ("other.json", r#"{"skeleton":{},"bones":[]}"#),
        (
            "ambiguous.json",
            r#"{"skeleton":{"spine":"4.3"},"bones":[],"FileReferences":{"Moc":"model.moc3"}}"#,
        ),
        (
            "wave.motion3.json",
            r#"{"Version":3,"Meta":{},"Curves":[]}"#,
        ),
        ("broken.json", "{"),
    ] {
        fs::write(dir.join(name), text).unwrap();
    }
    cx.update_window(harness.window, |_, window, cx| {
        let position = window.find("canvas-body").bounds().center();
        drop_files(
            window,
            position,
            [
                "actor.model3.JSON",
                "other.json",
                "skeleton.JSON",
                "ambiguous.json",
                "wave.motion3.json",
                "broken.json",
                "renamed.json",
                "binary.skel",
                "unpacked/loose.json",
            ]
            .map(|name| dir.join(name)),
            cx,
        );
    })
    .unwrap();
    for _ in 0..12 {
        cx.run_until_parked();
        cx.background_executor
            .advance_clock(Duration::from_millis(100));
    }
    cx.run_until_parked();
    harness.view.read_with(cx, |view, cx| {
        let docs = view.editor.documents();
        let titles: Vec<_> = docs
            .iter()
            .skip(1)
            .map(|d| d.title.as_deref().unwrap())
            .collect();
        assert_eq!(titles, ["actor", "skeleton", "renamed", "binary", "loose"]);
        let reports = view.feedback.bar.read(cx).problems.read(cx).reports();
        assert!(
            !reports
                .iter()
                .any(|r| matches!(r.origin, ProblemOrigin::Load { document: None, .. })),
            "{reports:?}"
        );
        assert!(!view.has_queued_files());
    });
}

#[gpui_kit::test]
fn psd_picker_opens_an_unsaved_document_and_save_asks_for_a_path(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../crates/zipzi-psd/tests/fixtures/layered.psd");
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.import(ImportKind::Psd, window, cx));
    })
    .unwrap();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![source])
    });
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path());
    let imported = harness.view.read_with(cx, |view, cx| {
        assert!(!view.modal);
        assert!(view.feedback.bar.read(cx).task_phases().is_empty());
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        assert_eq!(view.editor.documents().len(), 2);
        let document = view.editor.document().unwrap();
        assert!(document.path().is_none());
        assert!(document.modified());
        assert_eq!(document.import_name(), Some("layered"));
        assert_eq!(document.layers().len(), 1);
        assert!(cx.global::<Settings>().recent_files.is_empty());
        view.editor.active_id()
    });
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.save(false, window, cx));
    })
    .unwrap();
    assert!(cx.did_prompt_for_new_path());
    let destination = harness._config_dir.path().join("layers.zipzi");
    cx.simulate_new_path_selection(|_| Some(destination.clone()));
    cx.run_until_parked();
    harness.view.read_with(cx, |view, cx| {
        assert_eq!(view.editor.active_id(), imported);
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        assert!(!view.editor.document().unwrap().modified());
        assert_eq!(
            cx.global::<Settings>().recent_files.paths,
            vec![destination.clone()]
        );
    });
    assert!(destination.exists());
}

#[gpui_kit::test]
fn failed_or_cancelled_psd_picker_preserves_the_active_document(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let original = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id());
    for source in [None, Some(harness._config_dir.path().join("bad.psd"))] {
        if let Some(path) = &source {
            std::fs::write(path, b"bad").unwrap();
        }
        cx.update_window(harness.window, |_, window, cx| {
            harness
                .view
                .update(cx, |view, cx| view.import(ImportKind::Psd, window, cx));
        })
        .unwrap();
        cx.simulate_path_prompt_response(|_| source.clone().map(|path| vec![path]));
        cx.run_until_parked();
        assert!(!cx.did_prompt_for_new_path());
        harness.view.read_with(cx, |view, cx| {
            assert!(!view.modal);
            assert!(view.feedback.bar.read(cx).task_phases().is_empty());
            assert_eq!(view.editor.active_id(), original);
            assert_eq!(view.editor.documents().len(), 1);
            assert_eq!(view.feedback.error.is_some(), source.is_some());
        });
    }
}

#[gpui_kit::test]
fn load_status_tracks_concurrent_jobs_and_status_priority_without_blocking_editor(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::LoadRequest;

    let harness = setup(cx);
    let first_path = harness._config_dir.path().join("first.zipzi");
    let second_path = harness._config_dir.path().join("second.psd");
    let (bar, first, second, first_task, second_task) = cx
        .update_window(harness.window, |_, window, cx| {
            let result = harness.view.update(cx, |view, cx| {
                // This test advances status lifetimes without a GPU worker.
                view.presentation._frames = None;
                view.presentation.requests = Some(crate::preview::RequestSender::deferred());
                view.reset_viewport_images();
                view.clear_edit_error(cx);
                let first_task = view
                    .editor
                    .prepare_load(LoadRequest::Open(first_path.clone()))
                    .unwrap()
                    .unwrap();
                let second_task = view
                    .editor
                    .prepare_load(LoadRequest::Psd(second_path.clone()))
                    .unwrap()
                    .unwrap();
                let bar = view.feedback.bar.clone();
                let first =
                    view.begin_load_status(first_path.clone(), false, first_task.progress(), cx);
                let second =
                    view.begin_load_status(second_path.clone(), true, second_task.progress(), cx);
                assert!(!view.modal);
                assert_eq!(view.editor.document_count(), 1);
                (bar, first, second, first_task, second_task)
            });
            window.render_frame(cx);
            result
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.set_status_message("Saved another document", cx);
        });
        assert_eq!(
            bar.read(cx).displayed_message(),
            Some(("Saved another document", false))
        );
        assert_eq!(
            harness.view.read(cx).feedback.message,
            "Saved another document"
        );
        window.render_frame(cx);
        assert!(window.try_find("app-status-tasks").is_some());
        assert!(window.try_find("app-status-message").is_some());
        assert!(window.try_find("app-status-task-count").is_some());
        assert!(window.try_find("app-status-task-queued").is_some());
        assert!(window.try_find("app-status-task-running").is_none());
    })
    .unwrap();
    cx.background_executor
        .advance_clock(Duration::from_secs(65));
    cx.run_until_parked();
    bar.read_with(cx, |bar, _| {
        assert_eq!(
            bar.task_phases(),
            vec![
                (first_path, Some("project.load_queued")),
                (second_path.clone(), Some("project.load_queued")),
            ]
        );
        assert_eq!(bar.displayed_message(), None);
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let activity = window.find("app-status-tasks").bounds();
        let status = window.find("app-status-bar").bounds();
        assert!(activity.left() > status.center().x);
        assert!(activity.left() >= status.left() && activity.right() <= status.right());
        assert!(activity.top() >= status.top() && activity.bottom() <= status.bottom());
        harness
            .view
            .update(cx, |view, cx| view.set_edit_error("Example failure", cx));
        window.render_frame(cx);
        assert!(window.try_find("app-status-tasks").is_some());
        harness.view.update(cx, |view, cx| {
            view.finish_task_status(first, crate::status::TaskOutcome::Failed, cx)
        });
    })
    .unwrap();
    assert_eq!(bar.read_with(cx, |bar, _| bar.task_phases()).len(), 1);
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-status-tasks").is_some());
        harness.view.update(cx, |view, cx| {
            view.set_status_message("Still visible after the job finishes", cx);
        });
    })
    .unwrap();
    let first_completion = first_task.run();
    let second_completion = second_task.run();
    cx.background_executor
        .advance_clock(Duration::from_millis(250));
    cx.run_until_parked();
    bar.read_with(cx, |bar, _| {
        assert_eq!(bar.task_phases()[0].1, Some("project.load_importing"))
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-status-task-running").is_some());
        assert!(window.try_find("app-status-task-queued").is_none());
        harness.view.update(cx, |view, cx| {
            assert!(view.editor.finish_load(first_completion).is_err());
            assert!(view.editor.finish_load(second_completion).is_err());
            view.finish_task_status(second, crate::status::TaskOutcome::Failed, cx);
        });
        window.render_frame(cx);
        assert!(window.try_find("app-status-tasks").is_some());
        assert!(window.try_find("app-status-task-running").is_none());
        assert_eq!(
            bar.read(cx).displayed_message(),
            Some(("Still visible after the job finishes", false))
        );
    })
    .unwrap();
    cx.background_executor.advance_clock(Duration::from_secs(5));
    cx.run_until_parked();
    assert!(bar.read_with(cx, |bar, _| bar.task_phases()).is_empty());
}

#[gpui_kit::test]
fn save_as_replaces_existing_project_after_a_failed_save(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let destination = harness._config_dir.path().join("existing.zipzi");
    let mut existing = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::save_fixture(&mut existing, &destination).unwrap();
    let manifest = destination.clone();
    let before = std::fs::read(&manifest).unwrap();
    let document = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    // A save without a replacement confirmation must continue to reject it.
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.save_to(document, destination.clone(), false, window, cx);
        });
    })
    .unwrap();
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_some());
        assert!(!view.editor.is_busy());
    });
    assert_eq!(std::fs::read(&manifest).unwrap(), before);

    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.save(true, window, cx));
    })
    .unwrap();
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| Some(destination.clone()));
    cx.run_until_parked();
    harness.view.read_with(cx, |view, cx| {
        assert!(!view.modal);
        assert!(!view.editor.is_busy());
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        assert!(!view.editor.document().unwrap().modified());
        assert_eq!(view.editor.active_id(), Some(document));
        assert_eq!(
            cx.global::<Settings>().recent_files.paths,
            vec![destination]
        );
    });
    assert_ne!(std::fs::read(&manifest).unwrap(), before);
    let existing = crate::test_fixture::open_fixture(&manifest).unwrap();
    let model = existing.snapshot().document();
    assert!(model.asset_order().iter().all(|id| {
        !matches!(
            &model.asset(id).unwrap().content,
            zipzi_core::state::AssetContent::Unresolved { .. }
        )
    }));
    assert_eq!(existing.snapshot().document().mesh_order().len(), 2);
}

#[gpui_kit::test]
fn open_picker_queues_multiple_files_and_keeps_valid_projects_after_failure(
    cx: &mut TestAppContext,
) {
    let harness = setup(cx);
    let first = harness._config_dir.path().join("角色 one.zipzi");
    let second = harness._config_dir.path().join("角色 two.ZIPZI");
    let bad = harness._config_dir.path().join("broken.zipzi");
    std::fs::write(&bad, b"not a project").unwrap();
    for path in [&first, &second] {
        let mut session = crate::test_fixture::fixture_session(
            &uuid::Uuid::new_v4().to_string(),
            zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
        )
        .unwrap();
        crate::test_fixture::save_fixture(&mut session, path).unwrap();
    }
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| view.open(window, cx))
    })
    .unwrap();
    cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && options.multiple);
        Some(vec![first.clone(), bad, second.clone(), first.clone()])
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, cx| {
        assert_eq!(view.editor.documents().len(), 3);
        assert_eq!(
            view.editor.document().unwrap().path(),
            Some(first.canonicalize().unwrap().as_path())
        );
        let titles: Vec<_> = view
            .editor
            .documents()
            .into_iter()
            .filter_map(|d| d.title)
            .collect();
        assert!(titles.iter().any(|name| name == "角色 one"));
        assert!(titles.iter().any(|name| name == "角色 two"));
        assert_eq!(cx.global::<Settings>().recent_files.paths.len(), 2);
        assert!(view.project_io.project_queue.lock().unwrap().is_empty());
    });
}

#[gpui_kit::test]
fn queued_project_resumes_on_dialog_close_without_polling(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let path = harness._config_dir.path().join("queued.zipzi");
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::save_fixture(&mut session, &path).unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.open_dialog(cx, |dialog, _, _| dialog.title("Block project open"));
        window.render_frame(cx);
        let queue = &harness.view.read(cx).project_io.project_queue;
        queue.lock().unwrap().enqueue(vec![path.clone()]).unwrap();
    })
    .unwrap();
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(view.has_queued_files());
        assert_eq!(view.editor.document_count(), 1);
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.close_dialog(cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(!view.has_queued_files());
        assert_eq!(view.editor.document_count(), 2);
        assert_eq!(
            view.editor.document().unwrap().path(),
            Some(path.canonicalize().unwrap().as_path())
        );
    });
}

#[gpui_kit::test]
fn dropping_a_native_modal_guard_unblocks_the_window(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let guard = cx
        .update_window(harness.window, |_, window, cx| {
            harness
                .view
                .update(cx, |view, cx| view.begin_native_modal(window, cx))
        })
        .unwrap();
    harness.view.read_with(cx, |view, _| assert!(view.modal));
    drop(guard);
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| assert!(!view.modal));
}

#[gpui_kit::test]
fn window_save_delivers_recent_file_durability_warning_and_conflict_once(cx: &mut TestAppContext) {
    use crate::status::ProblemSeverity;
    use std::{cell::Cell, fs::File, io, path::Path, rc::Rc, sync::Arc};
    use zipzi_project::archive::{
        ArchiveFileSystem, ArchiveLock, ArchiveStaging, NativeArchiveFileSystem,
    };

    struct WarnOnDirectorySync;

    impl ArchiveFileSystem for WarnOnDirectorySync {
        fn create_staging(&self, parent: &Path) -> io::Result<ArchiveStaging> {
            NativeArchiveFileSystem.create_staging(parent)
        }
        fn sync_file(&self, file: &File) -> io::Result<()> {
            NativeArchiveFileSystem.sync_file(file)
        }
        fn publish_no_replace(&self, staging: &Path, target: &Path) -> io::Result<()> {
            NativeArchiveFileSystem.publish_no_replace(staging, target)
        }
        fn publish_replace(&self, staging: &Path, target: &Path) -> io::Result<()> {
            NativeArchiveFileSystem.publish_replace(staging, target)
        }
        fn sync_directory(&self, _: &Path) -> io::Result<()> {
            Err(io::Error::other("Injected directory sync failure"))
        }
        fn acquire_lock(&self, target: &Path) -> io::Result<ArchiveLock> {
            NativeArchiveFileSystem.acquire_lock(target)
        }
    }

    let harness = setup(cx);
    let path = harness._config_dir.path().join("io-result.zipzi");
    let recent_updates = Rc::new(Cell::new(0));
    let runtime = harness
        .view
        .read_with(cx, |view, _| view.editor.runtime_host());
    let io = runtime.read().project_io().clone();
    runtime
        .write()
        .configure_project_io(io.with_filesystem(Arc::new(WarnOnDirectorySync)));
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let count = recent_updates.clone();
            let target = path.clone();
            view.ui_subscriptions
                .push(cx.observe_global::<Settings>(move |_, cx| {
                    if cx.global::<Settings>().recent_files.paths.contains(&target) {
                        count.set(count.get() + 1);
                    }
                }));
            view.save_to(
                view.editor.active_id().unwrap(),
                path.clone(),
                false,
                window,
                cx,
            );
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(recent_updates.get(), 1);
    harness.view.read_with(cx, |view, cx| {
        assert_eq!(cx.global::<Settings>().recent_files.paths, [path.clone()]);
        let problems = view.feedback.bar.read(cx).problems.read(cx).reports();
        let mut warnings = problems.iter().filter(|report| {
            matches!(report.origin, ProblemOrigin::Operation(_))
                && report.severity == ProblemSeverity::Warning
        });
        let warning = warnings.next().expect("save warning");
        assert!(warnings.next().is_none());
        assert_eq!(warning.severity, ProblemSeverity::Warning);
        assert_eq!(warning.path.as_ref(), Some(&path));
        assert!(
            warning
                .messages
                .iter()
                .any(|msg| msg.contains("Injected directory sync failure"))
        );
    });

    std::fs::write(&path, b"externally modified project").unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(zipzi_editor_core::EditorCommand::PreviewName(
                    "Unsaved".into(),
                ))
                .unwrap();
            view.save_to(
                view.editor.active_id().unwrap(),
                path.clone(),
                false,
                window,
                cx,
            );
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!cx.has_pending_prompt());
    assert_eq!(recent_updates.get(), 1);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"externally modified project"
    );
    harness.view.read_with(cx, |view, cx| {
        assert!(view.editor.document().unwrap().modified());
        assert!(!view.modal);
        assert_eq!(view.editor.pending_io_count(), 0);
        assert!(view.feedback.bar.read(cx).task_phases().is_empty());
        let problems = view.feedback.bar.read(cx).problems.read(cx).reports();
        assert_eq!(
            problems
                .iter()
                .filter(
                    |report| matches!(report.origin, ProblemOrigin::Operation(_))
                        && report.severity == ProblemSeverity::Error
                )
                .count(),
            1
        );
    });
}

#[gpui_kit::test]
fn normalized_save_confirms_the_final_target_and_cancel_preserves_both_files(
    cx: &mut TestAppContext,
) {
    let harness = setup(cx);
    let before = harness.view.read_with(cx, |view, _| {
        (
            view.editor.active_id(),
            view.editor.document().unwrap().modified(),
            view.editor
                .document()
                .unwrap()
                .path()
                .map(std::path::Path::to_path_buf),
        )
    });
    let selected = harness._config_dir.path().join("角色");
    let actual = selected.with_extension("zipzi");
    std::fs::write(&actual, b"existing target").unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.save(true, window, cx))
    })
    .unwrap();
    cx.simulate_new_path_selection(|_| Some(selected.clone()));
    cx.run_until_parked();
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(!selected.exists());
    assert_eq!(std::fs::read(&actual).unwrap(), b"existing target");
    harness.view.read_with(cx, |view, _| {
        assert_eq!(
            (
                view.editor.active_id(),
                view.editor.document().unwrap().modified(),
                view.editor
                    .document()
                    .unwrap()
                    .path()
                    .map(std::path::Path::to_path_buf)
            ),
            before
        )
    });
}
