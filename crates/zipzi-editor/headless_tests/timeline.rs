mod canvas_selection;
mod clip_preview;
mod curve_authoring;
mod curve_axis;
mod curves_navigation;
mod events_inspector;
mod keys_marquee;
mod panel_layout;

pub(super) fn tool(window: &mut gpui_kit::Window, id: &str, cx: &mut gpui_kit::App) {
    use gpui_kit::test::TestWindowExt;
    if window.try_find(id.to_owned()).is_some() {
        window.click(id.to_owned(), cx);
    } else {
        window.press("escape", cx);
        window.render_frame(cx);
        window.click("timeline-more", cx);
        window.render_frame(cx);
        window.click(
            format!("timeline-menu-{}", id.trim_start_matches("timeline-")),
            cx,
        );
    }
    window.render_frame(cx);
}

// Exercise retained pan behavior independently of the hidden toolbar control.
pub(super) fn toggle_pan_tool(
    harness: &super::Harness,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    use gpui_kit::test::TestWindowExt;
    assert!(window.try_find("timeline-pan").is_none());
    let timeline = harness
        .view
        .read(cx)
        .dock
        .as_ref()
        .unwrap()
        .timeline
        .clone();
    timeline.update(cx, |timeline, cx| {
        timeline.toggle_pan_tool_for_test(window, cx)
    });
    window.render_frame(cx);
}
mod loop_range;

pub(super) fn select_fixture_event(
    view: &mut crate::EditorView,
    index: usize,
    cx: &mut gpui_kit::Context<crate::EditorView>,
) {
    use zipzi_editor_core::TimelineRowId;
    let editor = &mut view.editor;
    let document = editor.active_id().unwrap();
    let id = editor.timeline_projection().unwrap().events[index]
        .id
        .clone();
    editor
        .update_timeline_view(document, |state| {
            state.keys.clear();
            state.events = [id].into();
            state.channels = [TimelineRowId::Events].into();
            state.curve_focus = None;
            state.reveal_row = Some(TimelineRowId::Events);
        })
        .unwrap();
    editor.inspect_timeline_selection(document).unwrap();
    view.redraw(cx);
}
