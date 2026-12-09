use super::{Harness, setup};
use gpui_kit::{AppContext as _, TestAppContext};
use std::time::Duration;

fn advance(cx: &mut TestAppContext, seconds: u64) {
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(Duration::from_secs(seconds));
    cx.run_until_parked();
}

fn setup_status(cx: &mut TestAppContext) -> Harness {
    let h = setup(cx);
    h.view.update(cx, |view, cx| {
        view.presentation._frames = None;
        view.presentation.requests = Some(crate::preview::RequestSender::deferred());
        view.reset_viewport_images();
        view.clear_edit_error(cx);
    });
    h
}

#[gpui_kit::test]
fn an_older_status_timeout_cannot_clear_a_newer_status(cx: &mut TestAppContext) {
    let h = setup_status(cx);
    let bar = h.view.read_with(cx, |view, _| view.feedback.bar.clone());
    h.view
        .update(cx, |view, cx| view.set_status_message("First", cx));
    advance(cx, 2);
    h.view
        .update(cx, |view, cx| view.set_status_message("Second", cx));
    advance(cx, 2);
    bar.read_with(cx, |bar, _| {
        assert_eq!(bar.displayed_message(), Some(("Second", false)))
    });
    advance(cx, 2);
    bar.read_with(cx, |bar, _| assert_eq!(bar.displayed_message(), None));
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.message.is_empty());
        assert!(view.feedback.error.is_none());
        assert!(view.feedback.transient.is_none());
    });
}

#[gpui_kit::test]
fn clearing_error_feedback_does_not_resurrect_an_old_success(cx: &mut TestAppContext) {
    let h = setup_status(cx);
    let bar = h.view.read_with(cx, |view, _| view.feedback.bar.clone());
    h.view
        .update(cx, |view, cx| view.set_status_message("Saved", cx));
    advance(cx, 1);
    h.view
        .update(cx, |view, cx| view.set_edit_error("Failed", cx));
    bar.read_with(cx, |bar, _| {
        assert_eq!(bar.displayed_message(), Some(("Failed", true)))
    });
    h.view.update(cx, |view, cx| view.clear_edit_error(cx));
    bar.read_with(cx, |bar, _| assert_eq!(bar.displayed_message(), None));
    let problems = bar.read_with(cx, |bar, _| bar.problems.clone());
    assert_eq!(
        problems.read_with(cx, |problems, _| problems.counts()),
        (1, 0)
    );
    advance(cx, 3);
    bar.read_with(cx, |bar, _| assert_eq!(bar.displayed_message(), None));
}

#[gpui_kit::test]
fn a_normal_status_can_cover_an_error_and_duplicates_refresh_their_lifetime(
    cx: &mut TestAppContext,
) {
    let h = setup_status(cx);
    let bar = h.view.read_with(cx, |view, _| view.feedback.bar.clone());
    h.view
        .update(cx, |view, cx| view.set_edit_error("Old failure", cx));
    advance(cx, 1);
    h.view
        .update(cx, |view, cx| view.set_status_message("Saved", cx));
    h.view
        .read_with(cx, |view, _| assert!(view.feedback.error.is_none()));
    advance(cx, 2);
    h.view
        .update(cx, |view, cx| view.set_status_message("Saved", cx));
    advance(cx, 2);
    bar.read_with(cx, |bar, _| {
        assert_eq!(bar.displayed_message(), Some(("Saved", false)))
    });
    advance(cx, 2);
    bar.read_with(cx, |bar, _| assert_eq!(bar.displayed_message(), None));
}

#[gpui_kit::test]
fn status_tasks_show_concurrent_rows_and_keep_recent_results(cx: &mut TestAppContext) {
    use crate::status::TaskOutcome;
    use gpui_kit::test::TestWindowExt;
    let h = setup_status(cx);
    let (first, second) = h.view.update(cx, |view, cx| {
        let first = view.begin_operation_status("Preparing view".into(), None, cx);
        let second =
            view.begin_operation_status("Exporting".into(), Some("character-walk.mp4".into()), cx);
        view.set_edit_error("Another operation failed", cx);
        view.set_status_message("Editing", cx);
        (first, second)
    });
    let bar = h.view.read_with(cx, |view, _| view.feedback.bar.clone());
    advance(cx, 2);
    assert_eq!(
        bar.read_with(cx, |bar, _| bar.displayed_message().unwrap().0.to_owned()),
        "Editing"
    );
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("app-status-task-count").is_some());
        assert!(window.try_find("app-status-task-running").is_some());
        window.click("app-status-tasks", cx);
    })
    .unwrap();
    advance(cx, 2);
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(
            window
                .find(format!("status-task-{first}"))
                .bounds()
                .bottom()
                <= window.find(format!("status-task-{second}")).bounds().top()
        );
        assert_eq!(bar.read(cx).displayed_message(), None);
        window.click("status-tasks-pin", cx);
        window.render_frame(cx);
        window.click("app-status-bar", cx);
        window.render_frame(cx);
        assert!(window.try_find("status-task-list").is_some());
        window.click("app-status-problems", cx);
        window.render_frame(cx);
        assert!(window.try_find("status-problems-content").is_some());
        assert!(window.try_find("status-task-list").is_none());
        window.click("app-status-tasks", cx);
        window.render_frame(cx);
        assert!(window.try_find("status-problems-content").is_none());
        assert!(window.try_find("status-task-list").is_some());
        h.view.update(cx, |view, cx| {
            view.finish_task_status(second, TaskOutcome::Failed, cx)
        });
        window.render_frame(cx);
        assert!(window.try_find(format!("status-task-{first}")).is_some());
        assert!(window.try_find(format!("status-task-{second}")).is_none());
        assert!(
            window
                .try_find(format!("status-task-result-{second}"))
                .is_some()
        );
        h.view.update(cx, |view, cx| {
            view.finish_task_status(first, TaskOutcome::Completed, cx)
        });
        window.render_frame(cx);
        assert!(
            window
                .find(format!("status-task-result-{first}"))
                .bounds()
                .bottom()
                <= window
                    .find(format!("status-task-result-{second}"))
                    .bounds()
                    .top()
        );
        window.click("app-status-tasks", cx);
        window.render_frame(cx);
        assert!(window.try_find("status-task-list").is_none());
        window.click("app-status-tasks", cx);
        window.render_frame(cx);
        window.click("status-tasks-clear", cx);
        window.render_frame(cx);
        assert!(window.try_find("status-task-list").is_none());
        assert!(window.try_find("app-status-tasks").is_none());
    })
    .unwrap();
}
