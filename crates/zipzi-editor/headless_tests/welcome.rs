use super::{Harness, setup};
use gpui_kit::{TestAppContext, component::WindowExt, test::TestWindowExt};
use zipzi_editor_core::{CommandId, Editor};

fn empty_start(cx: &mut TestAppContext) -> Harness {
    let harness = setup(cx);
    harness.update_view(cx, |view, window, cx| {
        view.replace_editor(Editor::empty(), cx);
        view.welcome_pending = true;
        view.sync_welcome(window, cx);
    });
    cx.run_until_parked();
    harness
}

#[gpui_kit::test]
fn welcome_new_then_last_document_close_keeps_panel_dismissed(cx: &mut TestAppContext) {
    let harness = empty_start(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("welcome-panel").visible());
        window.click("welcome-new", cx);
        assert!(!window.has_active_dialog(cx));
        assert_eq!(harness.editor(cx).document_count(), 1);
        harness.view.update(cx, |view, cx| {
            // Observe the open document before closing it.
            view.sync_welcome(window, cx);
            view.run_command(CommandId::Close, window, cx);
            view.sync_welcome(window, cx);
        });
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(!window.has_active_dialog(cx));
        assert!(window.try_find("welcome-panel").is_none());
        assert!(harness.view.read(cx).welcome.is_none());
        assert_eq!(harness.editor(cx).document_count(), 0);
    });
}

#[gpui_kit::test]
fn welcome_open_picker_cancel_and_manual_reopen(cx: &mut TestAppContext) {
    let harness = empty_start(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("welcome-open", cx);
        assert!(!window.has_active_dialog(cx));
    });
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            assert!(!view.modal);
            assert!(view.welcome.is_none());
            view.show_welcome(window, cx);
        });
        window.render_frame(cx);
        window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        assert!(!window.has_active_dialog(cx));
        assert!(harness.view.read(cx).welcome.is_none());
        harness
            .view
            .update(cx, |view, cx| view.sync_welcome(window, cx));
    });
    cx.run_until_parked();
    assert!(harness.view.read_with(cx, |view, _| view.welcome.is_none()));
}

#[gpui_kit::test]
fn welcome_external_open_dismisses_without_blocking_queue(cx: &mut TestAppContext) {
    let harness = empty_start(cx);
    let path = harness._config_dir.path().join("welcome.zipzi");
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::save_fixture(&mut session, &path).unwrap();
    harness.update_view(cx, |view, window, cx| {
        view.enqueue_projects(vec![path.clone()], window, cx);
        assert!(view.welcome.is_none());
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document_count(), 1);
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
}

#[gpui_kit::test]
fn welcome_existing_project_skips_start_panel(cx: &mut TestAppContext) {
    let harness = setup(cx);
    harness.view.read_with(cx, |view, _| {
        assert_eq!(view.editor.document_count(), 1);
        assert!(view.welcome.is_none());
        assert!(!view.welcome_pending);
    });
}

#[gpui_kit::test]
fn welcome_manual_panel_stays_over_project_and_opens_github(cx: &mut TestAppContext) {
    let harness = setup(cx);
    harness.in_window(cx, |window, cx| {
        harness
            .view
            .update(cx, |view, cx| view.show_welcome(window, cx));
        window.render_frame(cx);
        assert!(window.find("welcome-panel").visible());
        window.click("welcome-github", cx);
        assert!(harness.view.read(cx).welcome.is_some());
        assert_eq!(harness.editor(cx).document_count(), 1);
    });
    assert_eq!(
        cx.opened_url().as_deref(),
        Some(crate::ui::about::REPOSITORY)
    );
}

#[gpui_kit::test]
fn welcome_routes_native_new_from_panel_focus(cx: &mut TestAppContext) {
    let harness = empty_start(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.dispatch_action(
            Box::new(crate::actions::RunCommand::new(CommandId::New)),
            cx,
        );
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(view.welcome.is_none());
        assert_eq!(view.editor.document_count(), 1);
        assert_eq!(
            view.editor.edit_target(),
            zipzi_editor_core::EditTarget::Setup
        );
    });
}

#[gpui_kit::test]
fn welcome_recent_button_opens_project(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let path = harness._config_dir.path().join("recent.zipzi");
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::save_fixture(&mut session, &path).unwrap();
    harness.in_window(cx, |window, cx| {
        harness.view.update(cx, |view, cx| {
            view.record_recent_file(path.clone(), cx);
            view.show_welcome(window, cx);
        });
        window.render_frame(cx);
        window.click(("welcome-recent", 0usize), cx);
    });
    cx.run_until_parked();
    harness.view.read_with(cx, |view, _| {
        assert!(view.welcome.is_none());
        assert_eq!(view.editor.document_count(), 2);
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    });
}

#[gpui_kit::test]
fn sdk_discovery_from_welcome(cx: &mut TestAppContext) {
    let harness = empty_start(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.click("welcome-agent", cx);
        window.render_frame(cx);
        window.click("agent-prompt", cx);
        let prompt = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(prompt.contains(crate::sdk_info::CONNECT));
        assert!(prompt.contains("zipzi.connect()"));
        for (id, command) in [
            ("agent-connect", crate::sdk_info::CONNECT),
            ("agent-local", crate::sdk_info::LOCAL),
        ] {
            window.render_frame(cx);
            window.click(id, cx);
            assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), command);
        }
        window.click("agent-guide", cx);
        window.render_frame(cx);
        assert!(window.find("agent-docs").visible());
        window.close_dialog(cx);
        window.render_frame(cx);
        assert!(window.find("welcome-panel").visible());
    });
}

#[gpui_kit::test]
fn sdk_discovery_from_menu(cx: &mut TestAppContext) {
    let harness = setup(cx);
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        window.dispatch_action(Box::new(crate::actions::AgentSetup), cx);
    });
    cx.run_until_parked();
    harness.in_window(cx, |window, cx| {
        window.render_frame(cx);
        assert!(window.find("agent-prompt").visible());
        assert_eq!(harness.editor(cx).document_count(), 1);
    });
}
