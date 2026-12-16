//! Window-independent host completion and native attach/detach regressions.
use super::{Harness, setup};
use crate::host::{BackgroundStatus, DesktopHost};
use gpui_kit::{AppContext as _, TestAppContext, test::TestWindowExt};

#[gpui_kit::test]
fn ipc_burst_yields_without_timers_and_runs_ui_work(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};

    let start = cx.background_executor.now();
    let processed = Rc::new(Cell::new(0));
    let progress = processed.clone();
    cx.foreground_executor
        .spawn(async move {
            for _ in 0..128 {
                progress.set(progress.get() + 1);
                crate::ipc::yield_between_requests().await;
            }
        })
        .detach();
    let ui_progress = Rc::new(Cell::new(None));
    let ui = ui_progress.clone();
    let progress = processed.clone();
    cx.foreground_executor
        .spawn(async move { ui.set(Some(progress.get())) })
        .detach();
    cx.run_until_parked();
    assert_eq!(processed.get(), 128);
    assert!(ui_progress.get().is_some_and(|count| count < 128));
    assert_eq!(cx.background_executor.now(), start);
}

#[gpui_kit::test]
fn runtime_activity_tracks_clients_and_jobs_but_not_idle_residency(cx: &mut TestAppContext) {
    cx.update(|cx| {
        let host = DesktopHost::new(true, cx);
        host.sync_runtime_activity(cx);
        assert_eq!(*cx.global::<BackgroundStatus>(), BackgroundStatus::Resident);
        assert!(!host.has_runtime_activity(), "idle resident hosts may nap");
        let (first, first_connection) = connect_peer(&host);
        let (second, second_connection) = connect_peer(&host);
        host.sync_runtime_activity(cx);
        assert!(host.has_runtime_activity());
        assert_eq!(
            *cx.global::<BackgroundStatus>(),
            BackgroundStatus::Connected
        );
        host.protocol
            .borrow_mut()
            .disconnect(first, first_connection, std::time::Instant::now());
        host.sync_runtime_activity(cx);
        assert!(
            host.has_runtime_activity(),
            "second client is still connected"
        );

        let client = host.runtime.client_id();
        let session = host
            .runtime
            .write()
            .create_session(
                client,
                &uuid::Uuid::new_v4().to_string(),
                Default::default(),
            )
            .unwrap();
        let version = host
            .runtime
            .read()
            .session_read(client, session)
            .unwrap()
            .version();
        let job = host
            .runtime
            .write()
            .request_read(
                client,
                zipzi_sdk::QuerySource::Published(version),
                Default::default(),
                |_, _| Ok(Vec::new()),
            )
            .unwrap();
        host.protocol
            .borrow_mut()
            .disconnect(second, second_connection, std::time::Instant::now());
        host.sync_runtime_activity(cx);
        assert!(
            host.has_runtime_activity(),
            "admitted jobs outlive client connections"
        );
        assert_eq!(*cx.global::<BackgroundStatus>(), BackgroundStatus::Working);
        let work = host.runtime.write().take_work(job).unwrap();
        host.runtime.write().complete(work.run()).unwrap();
        host.sync_runtime_activity(cx);
        assert_eq!(*cx.global::<BackgroundStatus>(), BackgroundStatus::Resident);
        assert!(
            !host.has_runtime_activity(),
            "last task completed and both clients disconnected"
        );
    });
}

fn request_save(
    host: &DesktopHost,
    client: zipzi_runtime::ClientId,
    session: zipzi_sdk::SessionKey,
    path: &std::path::Path,
) -> zipzi_runtime::JobId {
    let io = zipzi_project::ProjectIo::new(
        path.parent().unwrap().join("project-cache"),
        Default::default(),
    );
    let mut runtime = host.runtime.write();
    runtime.attach(client, session).unwrap();
    let version = runtime.session_read(client, session).unwrap().version();
    runtime
        .request_save_as(client, version, &io, path, None, Default::default())
        .unwrap()
}

fn external_feedback_hosted(cx: &mut TestAppContext) -> (Harness, DesktopHost) {
    let (h, host) = hosted(cx);
    h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.reset_viewport_images();
        view.clear_edit_error(cx);
        view.feedback
            .bar
            .read(cx)
            .problems
            .clone()
            .update(cx, |problems, cx| problems.dismiss_all(cx));
        view.set_status_message("Ready", cx);
    });
    (h, host)
}

fn external_feedback(h: &Harness, cx: &TestAppContext) -> Option<(String, bool)> {
    h.view.read_with(cx, |view, cx| {
        view.feedback
            .bar
            .read(cx)
            .displayed_message()
            .map(|(message, error)| (message.to_owned(), error))
    })
}

#[gpui_kit::test]
fn external_status_connections_and_disconnects_stay_quiet(cx: &mut TestAppContext) {
    let (h, host) = external_feedback_hosted(cx);
    let (client, connection) = connect_peer(&host);
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), Some(("Ready".into(), false)));
    host.protocol
        .borrow_mut()
        .disconnect(client, connection, std::time::Instant::now());
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), Some(("Ready".into(), false)));
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-external-status").is_none());
    })
    .unwrap();
}

fn external_status_rename(
    host: &DesktopHost,
    session: zipzi_sdk::SessionKey,
    client: zipzi_runtime::ClientId,
    mesh: &str,
    name: &str,
) {
    crate::test_fixture::publish_host(&host.runtime, client, session, "Rename", |edit| {
        edit.rename(zipzi_sdk::NameTarget::Mesh(mesh), (name).into())
    })
    .unwrap();
}

#[gpui_kit::test]
fn external_mesh_name_and_motion_key_publish_and_share_undo(cx: &mut TestAppContext) {
    use zipzi_editor_core::{CommandId, PanelKind};

    let (document, assets) = super::document_fixture::animation_document().unwrap();
    let mesh = document.layers()[0].id.clone();
    let original_name = document.layers()[0].name.clone();
    let motion = document.motion_resources()[0].selection.clone();
    let clip = document.motion_definition(&motion.clip_id).unwrap();
    let track = clip.tracks[0].id.clone();
    let endpoint = clip.tracks[0].segments[0].end();
    let key = endpoint.id.clone();
    let original_value = endpoint.value;
    let revised_value = if (original_value - 0.37).abs() > 0.001 {
        0.37
    } else {
        0.63
    };
    let h = super::setup_with_document(cx, document, assets);
    let (runtime, session) = h.view.read_with(cx, |v, _| {
        (
            v.editor.runtime_host(),
            v.editor.document().unwrap().runtime_session_id(),
        )
    });
    let client = runtime.write().register_client().unwrap();
    runtime.write().attach(client, session).unwrap();
    let row = format!("parts-item-Mesh:{mesh}");
    cx.update_window(h.window, |_, window, cx| {
        crate::workspace::choose_layout(window, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .select_motion(v.editor.active_id().unwrap(), motion.clone())
                .unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::PartsTree, None, window, cx);
            v.redraw(cx);
        });
    })
    .unwrap();
    let verify = |cx: &mut TestAppContext, expected_name: &str, expected_value: f32| {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert_eq!(window.find(row.clone()).label(), Some(expected_name));
            let projection = h.view.read(cx).editor.timeline_projection().unwrap();
            let point = projection.tracks[&track]
                .visible_keys(f64::NEG_INFINITY, f64::INFINITY)
                .iter()
                .find(|point| point.reference.key_id == key)
                .unwrap();
            assert_eq!(point.value, expected_value);
        })
        .unwrap();
    };
    verify(cx, &original_name, original_value);
    crate::test_fixture::publish_host(&runtime, client, session, "Rename and key", |edit| {
        edit.rename(zipzi_sdk::NameTarget::Mesh(&mesh), "Agent mesh".into())?;
        let mut clip = edit
            .read_document()?
            .motion(&motion.clip_id)
            .unwrap()
            .clone();
        std::sync::Arc::make_mut(&mut clip.tracks[0].segments)[0]
            .end_mut()
            .value = revised_value;
        edit.replace_motion(clip)
    })
    .unwrap();
    cx.run_until_parked();
    verify(cx, "Agent mesh", revised_value);
    for (command, name, value) in [
        (CommandId::Undo, original_name.as_str(), original_value),
        (CommandId::Redo, "Agent mesh", revised_value),
    ] {
        cx.update_window(h.window, |_, window, cx| {
            h.view
                .update(cx, |v, cx| v.run_command(command, window, cx));
        })
        .unwrap();
        verify(cx, name, value);
    }
    crate::test_fixture::publish_host(&runtime, client, session, "Rename only", |edit| {
        edit.rename(zipzi_sdk::NameTarget::Mesh(&mesh), "Final mesh name".into())
    })
    .unwrap();
    cx.run_until_parked();
    verify(cx, "Final mesh name", revised_value);
}

#[gpui_kit::test]
fn external_status_only_reports_changed_foreign_publications_as_ordinary_feedback(
    cx: &mut TestAppContext,
) {
    use std::time::Duration;
    let (h, host) = external_feedback_hosted(cx);
    let (client, connection) = connect_peer(&host);
    let (session, mesh) = h.view.read_with(cx, |view, _| {
        (
            view.editor.document().unwrap().runtime_session_id(),
            view.editor.layers()[0].id.clone(),
        )
    });
    external_status_rename(
        &host,
        session,
        host.runtime.client_id(),
        &mesh,
        "Human edit",
    );
    external_status_rename(&host, session, client, &mesh, "Human edit");
    {
        let mut runtime = host.runtime.write();
        let version = runtime.session_read(client, session).unwrap().version();
        let draft = runtime.begin_draft(client, version).unwrap();
        let (draft, ()) = runtime
            .batch(client, draft, |edit| {
                edit.rename(zipzi_sdk::NameTarget::Mesh(&mesh), "Discard me".into())
            })
            .unwrap();
        runtime.cancel_draft(client, draft.draft).unwrap();
    }
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), Some(("Ready".into(), false)));
    external_status_rename(&host, session, client, &mesh, "Script edit");
    cx.run_until_parked();
    assert_eq!(
        external_feedback(&h, cx),
        Some(("External changes applied".into(), false))
    );
    cx.background_executor.advance_clock(Duration::from_secs(2));
    external_status_rename(&host, session, client, &mesh, "Another script edit");
    cx.run_until_parked();
    cx.background_executor.advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(
        external_feedback(&h, cx),
        Some(("External changes applied".into(), false))
    );
    cx.background_executor.advance_clock(Duration::from_secs(2));
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), None);
    external_status_rename(&host, session, client, &mesh, "Final script edit");
    cx.run_until_parked();
    host.protocol
        .borrow_mut()
        .disconnect(client, connection, std::time::Instant::now());
    cx.run_until_parked();
    assert_eq!(
        external_feedback(&h, cx),
        Some(("External changes applied".into(), false))
    );
    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), None);
}

#[gpui_kit::test]
fn external_status_uses_normal_feedback_without_disrupting_tasks_or_retained_problems(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{px, size};
    let (h, host) = external_feedback_hosted(cx);
    let (client, _) = connect_peer(&host);
    let (session, mesh) = h.view.read_with(cx, |view, _| {
        (
            view.editor.document().unwrap().runtime_session_id(),
            view.editor.layers()[0].id.clone(),
        )
    });
    let task = h.view.update(cx, |view, cx| {
        view.set_edit_error("Keep this problem available", cx);
        view.begin_operation_status(
            "Importing".into(),
            Some(h._config_dir.path().join("character.psd")),
            cx,
        )
    });
    external_status_rename(&host, session, client, &mesh, "Background update");
    cx.run_until_parked();
    assert_eq!(
        external_feedback(&h, cx),
        Some(("External changes applied".into(), false))
    );
    assert_eq!(
        h.view
            .read_with(cx, |view, _| view.feedback.message.clone()),
        "External changes applied"
    );
    let problems = h
        .view
        .read_with(cx, |view, cx| view.feedback.bar.read(cx).problems.clone());
    assert_eq!(problems.read_with(cx, |p, _| p.counts()), (1, 0));
    for width in [800., 1100.] {
        cx.simulate_window_resize(h.window, size(px(width), px(740.)));
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("app-status-message").is_some());
            let task = window.find("app-status-tasks").bounds();
            let problems = window.find("app-status-problems").bounds();
            let center = window.find("app-status-center").bounds();
            let bar = window.find("app-status-bar").bounds();
            assert!((center.center().x - bar.center().x).abs() <= px(0.5));
            assert!(task.left() > center.right());
            assert!(task.right() <= problems.left());
            assert!(window.try_find("app-external-status").is_none());
        })
        .unwrap();
    }
    h.view
        .update(cx, |view, cx| view.set_status_message("Saved", cx));
    assert_eq!(external_feedback(&h, cx), Some(("Saved".into(), false)));
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), None);
    assert_eq!(problems.read_with(cx, |p, _| p.counts()), (1, 0));
    h.view.update(cx, |view, cx| {
        view.finish_task_status(task, crate::status::TaskOutcome::Completed, cx)
    });
    assert_eq!(external_feedback(&h, cx), None);
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();
    assert_eq!(external_feedback(&h, cx), None);
}

#[gpui_kit::test]
fn external_status_identifies_background_projects_at_the_time_of_publication(
    cx: &mut TestAppContext,
) {
    let (h, host) = external_feedback_hosted(cx);
    let (client, _) = connect_peer(&host);
    let (original, session, mesh) = h.view.read_with(cx, |view, _| {
        (
            view.editor.active_id().unwrap(),
            view.editor.document().unwrap().runtime_session_id(),
            view.editor.layers()[0].id.clone(),
        )
    });
    let project_path = h._config_dir.path().join("Background-rig");
    let job = request_save(&host, client, session, &project_path);
    let work = host.runtime.write().take_work(job).unwrap();
    host.runtime.write().complete(work.run()).unwrap();
    host.runtime.write().release_job(client, job).unwrap();
    let current = h.view.update(cx, |view, cx| {
        let id = view.editor.new_document().unwrap();
        view.redraw(cx);
        id
    });
    cx.run_until_parked();
    external_status_rename(&host, session, client, &mesh, "Changed in background");
    cx.run_until_parked();
    assert_eq!(
        external_feedback(&h, cx),
        Some(("Background-rig · External changes applied".into(), false))
    );
    assert_eq!(
        h.view.read_with(cx, |view, _| view.editor.active_id()),
        Some(current)
    );
    cx.update_window(h.window, |_, window, cx| {
        h.view
            .update(cx, |view, cx| view.activate_document(original, window, cx));
        window.render_frame(cx);
    })
    .unwrap();
    // An ordinary message records what happened; changing tabs does not rewrite it.
    assert_eq!(
        external_feedback(&h, cx),
        Some(("Background-rig · External changes applied".into(), false))
    );
    external_status_rename(&host, session, client, &mesh, "Changed in active project");
    cx.run_until_parked();
    assert_eq!(
        external_feedback(&h, cx),
        Some(("External changes applied".into(), false))
    );
}

fn hosted(cx: &mut TestAppContext) -> (Harness, DesktopHost) {
    hosted_with_residency(cx, false)
}

fn hosted_with_residency(cx: &mut TestAppContext, resident: bool) -> (Harness, DesktopHost) {
    let harness = setup(cx);
    let host = cx.update(|cx| DesktopHost::new(resident, cx));
    drop(host.take_editor());
    harness.view.update(cx, |view, cx| {
        view.editor.rehost(host.runtime.clone()).unwrap();
        view.host = Some(host.clone());
        view.connect_runtime_events(cx);
    });
    cx.update(|cx| cx.set_global(host.clone()));
    (harness, host)
}

fn connect_peer(host: &DesktopHost) -> (zipzi_runtime::ClientId, u64) {
    let hello = host.protocol.borrow_mut().hello(
        &mut host.runtime.write(),
        serde_json::json!({"protocol": zipzi_runtime::protocol::CONTRACT}),
        std::time::Instant::now(),
    );
    (
        serde_json::from_value(hello["ok"]["client"].clone()).unwrap(),
        hello["ok"]["connection"].as_u64().unwrap(),
    )
}

fn modify(harness: &Harness, cx: &mut TestAppContext) {
    harness.view.update(cx, |view, cx| {
        view.editor
            .enter_setup(view.editor.active_id().unwrap())
            .unwrap();
        view.editor
            .execute(zipzi_editor_core::EditorCommand::CreateParameter(
                zipzi_editor_core::NewParameter {
                    name: "Unsaved".into(),
                    ..Default::default()
                },
            ))
            .unwrap();
        view.redraw(cx);
        assert!(view.editor.document().unwrap().modified());
    });
}

#[gpui_kit::test]
fn parts_header_renders_external_save_without_workspace_sync(cx: &mut TestAppContext) {
    use crate::docking::header::PanelHeader;
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};

    let (harness, host) = hosted(cx);
    harness.view.update(cx, |view, _| {
        let mesh = view.editor.layers()[0].id.clone();
        view.editor
            .execute(EditorCommand::SelectObjects(vec![ObjectRef::new(
                ObjectKind::Mesh,
                mesh,
            )]))
            .unwrap();
    });
    cx.run_until_parked();
    let (session, panel) = harness.view.read_with(cx, |view, _| {
        (
            view.editor.document().unwrap().runtime_session_id(),
            view.dock.as_ref().unwrap().part_tree.clone(),
        )
    });
    let agent = host.runtime.write().register_client().unwrap();
    let target = harness._config_dir.path().join("header-external-save");
    cx.update_window(harness.window, |_, window, cx| {
        let job = request_save(&host, agent, session, &target);
        // The retained header can render independently of EditorView::render.
        // Do not let its root sync_runtime or the notification task run first.
        assert!(harness.view.read(cx).editor.document().is_some());
        panel.update(cx, |panel, cx| drop(panel.render_header(window, cx)));
        assert!(harness.view.read(cx).editor.document().is_some());
        let work = host.runtime.write().take_work(job).unwrap();
        host.runtime.write().complete(work.run()).unwrap();
        host.runtime.write().release_job(agent, job).unwrap();
        panel.update(cx, |panel, cx| drop(panel.render_header(window, cx)));
        harness.view.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        assert_ne!(window.find("parts-tree-create").disabled(), Some(true));
    })
    .unwrap();
    assert!(target.is_file());
}

#[gpui_kit::test]
fn rendering_external_busy_job_before_notification_freezes_and_restores_the_view(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{CommandDisabledReason, CommandId};

    let (harness, host) = hosted(cx);
    cx.run_until_parked();
    let agent = host.runtime.write().register_client().unwrap();
    let target = harness._config_dir.path().join("external-save");
    cx.update_window(harness.window, |_, window, cx| {
        let (job, menu_index) = harness.view.update(cx, |view, cx| {
            let session = view.editor.document().unwrap().runtime_session_id();
            let command = view.editor.command(CommandId::CreateParameter);
            let menu_index = zipzi_editor_core::COMMANDS
                .iter()
                .position(|spec| spec.id == CommandId::CreateParameter)
                .unwrap();
            assert!(view.editor.command_state(command).enabled);
            let job = request_save(&host, agent, session, &target);
            cx.notify();
            (job, menu_index)
        });
        // Draw in this same App update, before the notification task can run,
        // and hold the queued Job until all Busy assertions complete.
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert!(view.editor.is_busy());
            assert!(view.editor.document().is_none());
            let state = &view.menus.state.commands[menu_index];
            assert!(!state.enabled);
            assert_eq!(state.disabled_reason, Some(CommandDisabledReason::Busy));
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        });
        let work = host.runtime.write().take_work(job).unwrap();
        host.runtime.write().complete(work.run()).unwrap();
        host.runtime.write().release_job(agent, job).unwrap();
        // Ready also has to be visible without waiting for that task.
        harness.view.update(cx, |_, cx| cx.notify());
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert!(!view.editor.is_busy());
            assert!(view.editor.document().is_some());
            assert!(view.menus.state.commands[menu_index].enabled);
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        });
    })
    .unwrap();
    assert!(target.is_file());
}

#[gpui_kit::test]
fn last_idle_window_enters_quit_instead_of_parking_sessions(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    // Exercise the native red-button callback. Quit owns the window lifetime;
    // the test platform's quit itself is a no-op.
    let mut visual = gpui_kit::VisualTestContext::from_window(harness.window, cx);
    assert!(!visual.simulate_close());
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.exiting());
        assert_eq!(view.editor.document_count(), 0);
        assert!(!view.modal);
    });
    assert!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
fn closing_dirty_last_window_supports_cancel_and_discard(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    modify(&harness, cx);
    for discard in [false, true] {
        cx.update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.close_window(window, cx);
                assert!(view.modal);
                assert!(view.editor.exiting());
            });
        })
        .unwrap();
        cx.simulate_prompt_answer(if discard {
            "Discard and Close"
        } else {
            "Cancel"
        });
        cx.run_until_parked();
        harness.view.read_with(cx, |view, _| {
            assert!(!view.modal);
            assert_eq!(view.editor.exiting(), discard);
            assert_eq!(view.editor.document_count(), usize::from(!discard));
            if !discard {
                assert!(view.editor.document().unwrap().modified());
            }
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        });
    }
    assert!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
fn closing_last_window_saves_before_quitting(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    harness
        .view
        .update(cx, |view, _| view.editor.new_document().unwrap());
    modify(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    cx.simulate_prompt_answer("Save");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
    let target = harness._config_dir.path().join("saved-on-close.zipzi");
    cx.simulate_new_path_selection(|_| Some(target.clone()));
    cx.run_until_parked();
    assert!(target.is_file());
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.exiting());
        assert_eq!(view.editor.document_count(), 0);
        assert!(!view.modal);
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
    assert!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
fn close_project_saves_before_releasing_its_session(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let first = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    harness
        .view
        .update(cx, |view, _| view.editor.new_document().unwrap());
    modify(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.run_command(zipzi_editor_core::CommandId::Close, window, cx);
            assert!(view.modal);
            assert!(!view.editor.exiting());
        });
    })
    .unwrap();
    cx.simulate_prompt_answer("Save");
    cx.run_until_parked();
    assert!(cx.did_prompt_for_new_path());
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        2
    );
    let target = harness._config_dir.path().join("closed-project.zipzi");
    cx.simulate_new_path_selection(|_| Some(target.clone()));
    cx.run_until_parked();
    assert!(target.is_file());
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.active_id(), Some(first));
        assert_eq!(view.editor.document_count(), 1);
        assert!(!view.modal);
        assert!(!view.editor.exiting());
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

#[gpui_kit::test]
fn close_project_cancelled_picker_or_failed_save_preserves_document(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    harness
        .view
        .update(cx, |view, _| view.editor.new_document().unwrap());
    modify(&harness, cx);
    let id = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    for fail in [false, true] {
        cx.update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.run_command(zipzi_editor_core::CommandId::Close, window, cx);
                assert!(view.modal);
            });
        })
        .unwrap();
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        let target = harness._config_dir.path().join("invalid-project.zipzi");
        if fail {
            std::fs::create_dir_all(&target).unwrap();
        }
        cx.simulate_new_path_selection(|_| fail.then_some(target));
        cx.run_until_parked();
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.active_id(), Some(id));
            assert!(view.editor.document().unwrap().modified());
            assert!(!view.editor.exiting());
            assert!(!view.modal);
            assert_eq!(view.feedback.error.is_some(), fail);
        });
        assert_eq!(
            host.runtime
                .read()
                .session_catalog(host.runtime.client_id())
                .unwrap()
                .len(),
            2
        );
    }
}

#[gpui_kit::test]
fn cancelling_close_save_picker_or_failing_save_preserves_unsaved_document(
    cx: &mut TestAppContext,
) {
    let (harness, _) = hosted(cx);
    harness
        .view
        .update(cx, |view, _| view.editor.new_document().unwrap());
    modify(&harness, cx);
    for fail in [false, true] {
        cx.update_window(harness.window, |_, window, cx| {
            harness
                .view
                .update(cx, |view, cx| view.close_window(window, cx));
        })
        .unwrap();
        cx.simulate_prompt_answer("Save");
        cx.run_until_parked();
        let target = harness._config_dir.path().join("invalid-save.zipzi");
        if fail {
            std::fs::create_dir_all(&target).unwrap();
        }
        cx.simulate_new_path_selection(|_| fail.then_some(target));
        cx.run_until_parked();
        harness.view.read_with(cx, |view, _| {
            assert!(!view.editor.exiting());
            assert!(!view.modal);
            assert!(view.editor.document().unwrap().modified());
            assert_eq!(view.feedback.error.is_some(), fail);
        });
    }
}

#[gpui_kit::test]
fn connected_sdk_keeps_host_and_unsaved_content_alive_without_attaching_a_session(
    cx: &mut TestAppContext,
) {
    let (harness, host) = hosted(cx);
    modify(&harness, cx);
    let _peer = connect_peer(&host);
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    harness.view.read_with(cx, |view, _| {
        assert!(!view.editor.exiting());
        assert!(!view.modal);
        assert!(view.editor.document().unwrap().modified());
    });
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
}

#[gpui_kit::test]
fn disconnected_sdk_does_not_delay_close_for_reconnect_grace(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let session = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().runtime_session_id()
    });
    let (peer, connection) = connect_peer(&host);
    host.runtime.write().attach(peer, session).unwrap();
    host.protocol
        .borrow_mut()
        .disconnect(peer, connection, std::time::Instant::now());
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    harness.view.read_with(cx, |view, _| {
        assert!(view.editor.exiting());
        assert_eq!(view.editor.document_count(), 0);
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
    assert!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .is_empty()
    );
}

#[gpui_kit::test]
fn explicit_no_window_host_stays_resident_after_its_window_is_closed(cx: &mut TestAppContext) {
    let (harness, host) = hosted_with_residency(cx, true);
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    harness
        .view
        .read_with(cx, |view, _| assert!(!view.editor.exiting()));
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
}

#[gpui_kit::test]
fn quit_from_background_reopens_and_prompts_for_unsaved_work(cx: &mut TestAppContext) {
    let (harness, host) = hosted_with_residency(cx, true);
    modify(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    drop(harness.view);
    cx.update(|cx| {
        assert!(cx.windows().is_empty());
        cx.dispatch_action(&crate::actions::RunCommand::new(
            zipzi_editor_core::CommandId::Quit,
        ));
    });
    // Kit creates the window on the next event-loop turn.
    cx.run_until_parked();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .iter()
            .any(|session| session.dirty)
    );
}

#[gpui_kit::test]
fn non_last_window_closes_without_starting_quit(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let _other = cx.add_window(|_, _| gpui_kit::EmptyView);
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
    harness
        .view
        .read_with(cx, |view, _| assert!(!view.editor.exiting()));
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
}

#[gpui_kit::test]
fn foreign_background_job_keeps_host_alive_without_sdk_connection(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    // Host jobs include work on sessions not attached to the visible workspace.
    let client = host.runtime.write().register_client().unwrap();
    let session = host
        .runtime
        .write()
        .create_session(
            client,
            &uuid::Uuid::new_v4().to_string(),
            zipzi_core::ModelSetup::default(),
        )
        .unwrap();
    let target = harness._config_dir.path().join("background.zipzi");
    let job = request_save(&host, client, session, &target);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            assert_eq!(view.editor.pending_io_count(), 0);
            view.close_window(window, cx);
        });
    })
    .unwrap();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    harness
        .view
        .read_with(cx, |view, _| assert!(!view.editor.exiting()));
    let work = host.runtime.write().take_work(job).unwrap();
    host.runtime.write().complete(work.run()).unwrap();
    assert!(target.is_file());
}

#[gpui_kit::test]
fn sdk_connecting_during_save_confirmation_cancels_automatic_exit(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    modify(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    let _peer = connect_peer(&host);
    cx.simulate_prompt_answer("Discard and Close");
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(!view.editor.exiting());
        assert!(!view.modal);
        assert!(view.editor.document().unwrap().modified());
    });
    assert_eq!(cx.update(|cx| cx.windows().len()), 1);
}

#[gpui_kit::test]
fn closing_last_window_also_prompts_for_a_detached_dirty_tab(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    modify(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .detach_document(view.editor.active_id().unwrap())
                .unwrap();
            view.refresh_document(window, cx);
            assert_eq!(view.editor.document_count(), 0);
            view.close_window(window, cx);
            assert!(view.modal);
            assert_eq!(view.editor.document_count(), 1);
        });
    })
    .unwrap();
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(!view.editor.exiting());
        assert!(view.editor.document().unwrap().modified());
    });
    assert_eq!(
        host.runtime
            .read()
            .session_catalog(host.runtime.client_id())
            .unwrap()
            .len(),
        1
    );
}

fn save_and_close(cx: &mut TestAppContext, fail: bool, reopen_before_completion: bool) {
    let (harness, host) = hosted(cx);
    let id = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    let session = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().runtime_session_id()
    });
    let mesh = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().layers()[0].id.clone()
    });
    let client = host.runtime.client_id();
    external_status_rename(&host, session, client, &mesh, "R2 changed mesh");
    harness.view.update(cx, |view, _| {
        view.editor.sync_runtime().unwrap();
    });
    let (version, history) = {
        let runtime = host.runtime.read();
        let session = runtime.session_read(client, session).unwrap();
        let history = session.history_state();
        (session.version(), (history.undo_steps, history.redo_steps))
    };
    let old_path = harness.view.read_with(cx, |view, _| {
        view.editor
            .document()
            .unwrap()
            .path()
            .map(std::path::PathBuf::from)
    });
    let target = harness._config_dir.path().join("host-save");
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.save_to(id, target.clone(), false, window, cx);
            assert!(view.editor.is_busy());
            if fail {
                std::fs::create_dir_all(&target).unwrap();
            }
            view.close_window(window, cx);
        });
    })
    .unwrap();
    let Harness {
        view,
        _assets,
        _config_dir,
        ..
    } = harness;
    drop(view); // Release the last strong view; task keeps only host + weak view.
    assert!(cx.update(|cx| cx.windows().is_empty()));
    let reopened = if reopen_before_completion {
        Some(cx.update(crate::host::reopen_fixture))
    } else {
        None
    };
    cx.run_until_parked();
    let catalog = host.runtime.read().session_catalog(client).unwrap();
    let info = catalog.iter().find(|info| info.session == session).unwrap();
    assert!(!info.saving);
    assert_eq!(info.version, version);
    assert_eq!(host.outcomes().len(), 1);
    assert_eq!(host.outcomes()[0].result.as_ref().unwrap().is_err(), fail);
    let (window, view) = reopened.unwrap_or_else(|| {
        assert!(
            cx.update(|cx| cx.windows().is_empty()),
            "completion reopened a window"
        );
        cx.update(crate::host::reopen_fixture)
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        view.read_with(cx, |view, _| {
            assert!(!view.editor.is_busy());
            let document = view.editor.document().unwrap();
            assert_eq!(document.runtime_session_id(), session);
            assert_eq!(document.history_lengths(), history);
            assert_eq!(document.modified(), fail);
            if fail {
                assert_eq!(document.path(), old_path.as_deref());
                assert!(view.feedback.error.is_some());
            } else {
                assert_eq!(document.path(), target.canonicalize().ok().as_deref());
            }
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn save_succeeds_with_no_window_and_reopens_same_runtime_session(cx: &mut TestAppContext) {
    save_and_close(cx, false, false);
}

#[gpui_kit::test]
fn save_failure_with_no_window_returns_session_and_reopens_with_error(cx: &mut TestAppContext) {
    save_and_close(cx, true, false);
}

#[gpui_kit::test]
fn window_reopened_before_old_views_save_completion_does_not_remain_busy(cx: &mut TestAppContext) {
    save_and_close(cx, false, true);
}

#[gpui_kit::test]
fn host_accepts_typed_creation_without_any_window_then_attaches_editor(cx: &mut TestAppContext) {
    let harness = setup(cx); // initializes kit/settings; close this unrelated fixture
    cx.update_window(harness.window, |_, window, _| window.remove_window())
        .unwrap();
    drop(harness);
    let host = cx.update(|cx| DesktopHost::new(false, cx));
    let session = host
        .runtime
        .write()
        .create_session(
            host.runtime.client_id(),
            "63000000-0000-4000-8000-000000000001",
            zipzi_core::ModelSetup::default(),
        )
        .unwrap();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    cx.update(|cx| cx.set_global(host.clone()));
    let (window, view) = cx.update(crate::host::reopen_fixture);
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            view.read(cx)
                .editor
                .document()
                .unwrap()
                .runtime_session_id(),
            session
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn quit_reports_an_attached_peer_without_reentering_the_close_loop(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let session = harness.view.read_with(cx, |view, _| {
        assert!(!view.editor.document().unwrap().modified());
        view.editor.document().unwrap().runtime_session_id()
    });
    let peer = host.runtime.write().register_client().unwrap();
    host.runtime.write().attach(peer, session).unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.close(window, cx);
            assert!(!view.editor.exiting());
            assert!(!view.modal);
            assert!(view.feedback.error.is_some());
            assert_eq!(view.editor.document_count(), 1);
        });
    })
    .unwrap();
    assert!(
        host.runtime
            .read()
            .session_read(host.runtime.client_id(), session)
            .is_ok()
    );
}

use zipzi_editor_core::{ObjectKind, ObjectRef};
#[gpui_kit::test]
fn r2_reopen_catches_up_external_edits(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let (session, mesh) = harness.view.read_with(cx, |view, _| {
        let document = view.editor.document().unwrap();
        let mesh = document.layers()[0].id.clone();
        let _cached = document.object_index();
        (document.runtime_session_id(), mesh)
    });
    let (client, _) = connect_peer(&host);
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.close_window(window, cx));
    })
    .unwrap();
    let Harness {
        view,
        _assets,
        _config_dir,
        ..
    } = harness;
    drop(view);
    cx.run_until_parked();
    assert!(cx.update(|cx| cx.windows().is_empty()));
    external_status_rename(&host, session, client, &mesh, "UPDATED WHILE HIDDEN");
    assert_eq!(
        crate::test_fixture::published_snapshot(&host.runtime, session)
            .unwrap()
            .document()
            .mesh(&mesh)
            .unwrap()
            .name,
        "UPDATED WHILE HIDDEN"
    );
    let (window, view) = cx.update(crate::host::reopen_fixture);
    cx.run_until_parked();
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        view.read_with(cx, |view, _| {
            let document = view.editor.document().unwrap();
            assert_eq!(document.runtime_session_id(), session);
            assert_eq!(
                document
                    .object_index()
                    .name(&ObjectRef::new(ObjectKind::Mesh, &mesh)),
                "UPDATED WHILE HIDDEN"
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn r2_detached_tab_save_failure_is_visible(cx: &mut TestAppContext) {
    let (harness, host) = hosted(cx);
    let id = harness
        .view
        .read_with(cx, |view, _| view.editor.active_id().unwrap());
    let target = harness._config_dir.path().join("failed-save");
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.save_to(id, target.clone(), false, window, cx);
            assert!(view.editor.is_busy());
            std::fs::create_dir_all(&target).unwrap();
            view.editor.detach_document(id).unwrap();
            view.refresh_document(window, cx);
            assert_eq!(view.editor.document_count(), 0);
        });
    })
    .unwrap();
    cx.run_until_parked();
    assert!(
        host.outcomes()
            .iter()
            .any(|job| job.result.as_ref().unwrap().is_err())
    );
    harness.view.read_with(cx, |view, _| {
        assert!(
            view.feedback.error.is_some(),
            "failed save was consumed without showing an error"
        );
    });
}
