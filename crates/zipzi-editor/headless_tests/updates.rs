use super::setup;
use crate::updates::{self, Phase};
use gpui_kit::component::WindowExt;
use gpui_kit::{AppContext, TestAppContext, px, test::TestWindowExt};

#[gpui_kit::test]
fn updates_from_about_do_not_leave_a_dialog_blocking_restart(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update_window(harness.window, |_, window, cx| {
        crate::ui::about::show(window, cx);
        window.render_frame(cx);
        window.click("about-check-updates", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("updates-panel").is_some());
        // Restart dismisses Software Update before inspecting the window.
        window.close_dialog(cx);
        assert!(!window.has_active_dialog(cx));
    })
    .unwrap();
    cx.update(updates::prepare_restart).unwrap();
}

#[gpui_kit::test]
fn update_indicator_is_quiet_until_ready_and_keeps_more_menu_stationary(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let updater = cx.update(updates::init);
    let center = cx
        .update_window(harness.window, |_, window, _| {
            window.find("workspace-layout-menu").bounds().center().x
        })
        .unwrap();
    for phase in [
        Phase::Idle,
        Phase::Checking,
        Phase::Downloading(42),
        Phase::Failed,
        Phase::Ready,
    ] {
        let visible = phase == Phase::Ready;
        cx.update(|cx| {
            updater.update(cx, |updater, cx| {
                updater.phase = phase;
                cx.notify();
            });
            cx.refresh_windows();
        });
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.try_find("workspace-update-ready").is_some(), visible);
            let switcher = window.find("workspace-layout-menu").bounds();
            assert!((center - switcher.center().x).abs() <= px(0.5));
        })
        .unwrap();
    }
    cx.update_window(harness.window, |_, window, cx| {
        window.click("workspace-update-ready", cx)
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("updates-panel").is_some());
    })
    .unwrap();
}

#[gpui_kit::test]
fn restart_update_refuses_unsaved_projects_without_closing_them(cx: &mut TestAppContext) {
    let harness = setup(cx);
    harness.view.update(cx, |view, _| {
        view.editor
            .execute(zipzi_editor_core::EditorCommand::CreateParameter(
                zipzi_editor_core::NewParameter {
                    name: "Unsaved".into(),
                    ..Default::default()
                },
            ))
            .unwrap();
        assert!(view.editor.document().unwrap().modified());
    });
    let before = harness
        .view
        .read_with(cx, |view, _| view.editor.document_count());
    let error = cx.update(updates::prepare_restart).unwrap_err();
    assert!(error.contains("Save or close"), "{error}");
    assert_eq!(
        harness
            .view
            .read_with(cx, |view, _| view.editor.document_count()),
        before
    );
}

#[gpui_kit::test]
fn restart_update_refuses_a_loading_workspace(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let path = harness._config_dir.path().join("saved.zipzi");
    let other = harness._config_dir.path().join("opening.zipzi");
    let _load = harness.view.update(cx, |view, _| {
        let id = view.editor.active_id().unwrap();
        let save = view.editor.prepare_save(id, &path, false).unwrap();
        view.editor.finish_save(&mut save.run()).unwrap();
        std::fs::copy(&path, &other).unwrap();
        let load = view
            .editor
            .prepare_load(zipzi_editor_core::LoadRequest::Open(other))
            .unwrap()
            .unwrap();
        assert!(!view.editor.is_busy()); // Only the current document is checked here.
        assert_eq!(view.editor.pending_io_count(), 1);
        load
    });
    let error = cx.update(updates::prepare_restart).unwrap_err();
    assert!(error.contains("Finish"), "{error}");
}

#[gpui_kit::test]
fn checking_updates_from_menu_opens_the_shared_panel(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    cx.update_window(harness.window, |_, window, cx| {
        window.dispatch_action(Box::new(crate::actions::CheckUpdates), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("updates-panel").is_some());
        assert!(window.try_find("workspace-update-ready").is_none());
        window.click("updates-primary", cx);
    })
    .unwrap();
    assert_eq!(cx.opened_url().as_deref(), Some(updates::DOWNLOADS));
}

#[gpui_kit::test]
fn release_notes_stay_visible_through_download_and_link_to_the_target(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update(|cx| cx.set_reduce_motion(true));
    let updater = cx.update(updates::init);
    let target = "0.8.0-alpha.1";
    cx.update(|cx| {
        updater.update(cx, |updater, cx| {
            updater.phase = Phase::Available;
            updater.release = Some(velopack::UpdateInfo {
                TargetFullRelease: velopack::VelopackAsset {
                    Version: target.into(),
                    NotesMarkdown: format!(
                        "## Highlights\n\n{}",
                        "- **Edit keys** from the timeline.\n".repeat(16)
                    ),
                    ..Default::default()
                },
                ..Default::default()
            });
            cx.notify();
        });
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.dispatch_action(Box::new(crate::actions::CheckUpdates), cx);
    })
    .unwrap();
    cx.run_until_parked();

    for phase in [Phase::Available, Phase::Downloading(42), Phase::Ready] {
        cx.update(|cx| {
            updater.update(cx, |updater, cx| {
                updater.phase = phase;
                cx.notify();
            });
        });
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let notes = window.find("updates-release-notes").bounds();
            let footer = window.find("updates-release-page").bounds();
            assert_eq!(notes.size.height, px(200.));
            assert!(notes.bottom() <= footer.top());
        })
        .unwrap();
    }

    cx.update(|cx| {
        updater.update(cx, |updater, cx| {
            updater
                .release
                .as_mut()
                .unwrap()
                .TargetFullRelease
                .NotesMarkdown = " ".into();
            cx.notify();
        });
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("updates-release-notes").is_none());
        window.click("updates-release-page", cx);
    })
    .unwrap();
    assert_eq!(
        cx.opened_url(),
        Some(format!("{}/tag/v{target}", updates::DOWNLOADS))
    );
}

fn hosted(cx: &mut TestAppContext) -> (super::Harness, crate::host::DesktopHost) {
    let harness = setup(cx);
    let host = cx.update(|cx| crate::host::DesktopHost::new(false, cx));
    drop(host.take_editor());
    harness.view.update(cx, |view, cx| {
        view.editor.rehost(host.runtime.clone()).unwrap();
        view.host = Some(host.clone());
        view.connect_runtime_events(cx);
    });
    cx.update(|cx| cx.set_global(host.clone()));
    (harness, host)
}

#[gpui_kit::test]
fn restart_update_refuses_connected_clients(cx: &mut TestAppContext) {
    let (_harness, host) = hosted(cx);
    host.protocol.borrow_mut().hello(
        &mut host.runtime.write(),
        serde_json::json!({"protocol": zipzi_runtime::protocol::CONTRACT}),
        std::time::Instant::now(),
    );
    let error = cx.update(updates::prepare_restart).unwrap_err();
    assert!(error.contains("Python clients"), "{error}");
}

#[gpui_kit::test]
fn restart_update_refuses_a_pending_runtime_job(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let session = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().runtime_session_id()
    });
    let client = host.runtime.client_id();
    {
        let mut runtime = host.runtime.write();
        let version = runtime.session_read(client, session).unwrap().version();
        let draft = runtime.begin_draft(client, version).unwrap();
        runtime
            .request_publish(client, draft, "Pending edit", Default::default())
            .unwrap();
    }
    let error = cx.update(updates::prepare_restart).unwrap_err();
    assert!(error.contains("Jobs are still running"), "{error}");
}

#[gpui_kit::test]
fn restart_update_refuses_unsaved_sessions_without_a_window(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    harness.view.update(cx, |view, _| {
        view.editor
            .execute(zipzi_editor_core::EditorCommand::CreateParameter(
                zipzi_editor_core::NewParameter {
                    name: "Hidden unsaved".into(),
                    ..Default::default()
                },
            ))
            .unwrap();
    });
    // Detaching the window parks its editor and leaves the dirty session resident.
    cx.update_window(harness.window, |_, window, _| window.remove_window())
        .unwrap();
    drop(harness);
    assert!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .iter()
            .any(|session| session.dirty)
    );
    let error = cx.update(updates::prepare_restart).unwrap_err();
    assert!(error.contains("Save or close"), "{error}");
}

#[gpui_kit::test]
fn restart_update_restores_saved_sessions_without_a_window(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let path = harness._config_dir.path().join("saved.zipzi");
    harness.view.update(cx, |view, _| {
        let id = view.editor.active_id().unwrap();
        let save = view.editor.prepare_save(id, &path, false).unwrap();
        view.editor.finish_save(&mut save.run()).unwrap();
        assert!(!view.editor.document().unwrap().modified());
    });
    let expected = path.canonicalize().unwrap().into_os_string();
    // A saved resident session survives closing its view and must survive update restart.
    cx.update_window(harness.window, |_, window, _| window.remove_window())
        .unwrap();
    drop(harness);
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        cx.update(updates::prepare_restart).unwrap(),
        vec![std::ffi::OsString::from("--"), expected],
    );
}
