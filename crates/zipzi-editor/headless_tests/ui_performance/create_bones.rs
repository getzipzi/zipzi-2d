use super::super::{
    canvas::common::present_canvas,
    setup_with_document,
    slide_number_input::{press, release, slide},
};
use gpui_kit::{AppContext as _, TestAppContext, point, px, test::TestWindowExt};
use std::{cell::Cell, rc::Rc};
use zipzi_editor_core::Document;

#[gpui_kit::test]
fn create_bones_on_a_blank_canvas_previews_each_move_and_publishes_on_release(
    cx: &mut TestAppContext,
) {
    let h = setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    present_canvas(&h, cx);
    let start = cx
        .update_window(h.window, |_, window, cx| {
            window.activate_window();
            window.click("draw-bone-chain", cx);
            window.render_frame(cx);
            let start = window.find("canvas-body").bounds().center();
            press(window, start, cx);
            assert_eq!(h.view.read(cx).editor.overlay().bones.len(), 1);
            start
        })
        .unwrap();
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let (index, props) = h.view.read_with(cx, |view, _| {
        (
            view.editor.document().unwrap().object_index(),
            view.dock.as_ref().unwrap().properties.clone(),
        )
    });
    cx.update_window(h.window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let panel_notifications = Rc::new(Cell::new(0));
    let seen = panel_notifications.clone();
    let _observe_panel = cx.update(|cx| cx.observe(&props, move |_, _| seen.set(seen.get() + 1)));
    let counts = props.read_with(cx, |panel, _| panel.work_counts());
    for offset in [12., 25., 39.] {
        cx.update_window(h.window, |_, window, cx| {
            slide(window, start + point(px(offset), px(8.)), false, cx);
            window.draw(cx).clear(cx);
            let view = h.view.read(cx);
            let overlay = view.editor.overlay();
            let bone = &overlay.bones[0];
            assert_eq!(bone.tip.x - bone.origin.x, offset);
            assert_eq!(bone.tip.y - bone.origin.y, 8.);
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (0, 0));
            assert!(std::sync::Arc::ptr_eq(&index, &doc.object_index()));
        })
        .unwrap();
        cx.run_until_parked();
    }
    let after = props.read_with(cx, |panel, _| panel.work_counts());
    assert_eq!((counts.0, counts.1), (after.0, after.1));
    assert_eq!(panel_notifications.get(), 0);
    assert_eq!(notifications.get(), 0);
    cx.update_window(h.window, |_, window, cx| {
        window.press("escape", cx);
        release(window, start, cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
        assert!(editor.overlay().bones.is_empty());
        assert!(editor.document().unwrap().part_tree().is_empty());
        press(window, start, cx);
        slide(window, start + point(px(25.), px(8.)), false, cx);
    })
    .unwrap();
    let mut visual = gpui_kit::VisualTestContext::from_window(h.window, cx);
    visual.deactivate_window();
    visual.update(|window, cx| {
        let editor = &h.view.read(cx).editor;
        assert!(editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
        assert!(!editor.viewport_interaction_active());
        window.activate_window();
        release(window, start, cx);
    });
    present_canvas(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(h.view.read(cx).editor.overlay().bones.is_empty());
        press(window, start, cx);
        release(window, start, cx);
    })
    .unwrap();
    let root = h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let model = doc.skeletal_document();
        assert_eq!(model.bone(&model.bone_order()[0]).unwrap().length, 0.);
        assert_eq!(doc.history_lengths(), (1, 0));
        doc.context().selection.clone().unwrap()
    });
    present_canvas(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        let tip = start + point(px(30.), px(10.));
        press(window, start, cx);
        release(window, tip, cx);
        let doc = h.view.read(cx).editor.document().unwrap();
        let child = doc.context().selection.clone().unwrap();
        assert_eq!(
            doc.skeletal_document()
                .bone(&child.id)
                .unwrap()
                .parent_id
                .as_ref(),
            Some(&root.id)
        );
        for (key, history) in [
            ("secondary-z", (1, 1)),
            ("secondary-shift-z", (2, 0)),
            ("secondary-z", (1, 1)),
            ("secondary-z", (0, 2)),
        ] {
            window.press(key, cx);
            let editor = &h.view.read(cx).editor;
            assert!(editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
            let doc = editor.document().unwrap();
            assert_eq!(doc.history_lengths(), history);
            if history == (1, 1) {
                assert_eq!(doc.context().selection.as_ref(), Some(&root));
            }
        }
        assert!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .part_tree()
                .is_empty()
        );
    })
    .unwrap();
    present_canvas(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        press(window, start, cx);
        release(window, start + point(px(12.), px(8.)), cx);
        let doc = h.view.read(cx).editor.document().unwrap();
        assert_eq!(doc.skeletal_document().bone_order().len(), 1);
        assert_eq!(doc.history_lengths(), (1, 0));
    })
    .unwrap();
}

#[gpui_kit::test]
fn create_bones_hover_and_click_an_existing_bone_to_branch(cx: &mut TestAppContext) {
    use crate::tool_cursors::ToolCursor;
    use gpui_kit::{App, CursorStyle, InputEvent as _, MouseMoveEvent};

    let h = setup_with_document(
        cx,
        Document::new_blank().unwrap(),
        tempfile::tempdir().unwrap(),
    );
    present_canvas(&h, cx);
    let cursor = |cx: &App| {
        let view = h.view.read(cx);
        view.viewport_surface(view.presentation.viewport_slots[0], cx)
            .unwrap()
            .read(cx)
            .tool_cursor_kind
    };
    let start = cx
        .update_window(h.window, |_, window, cx| {
            window.activate_window();
            window.click("draw-bone-chain", cx);
            window.render_frame(cx);
            window.find("canvas-body").bounds().center()
        })
        .unwrap();
    let elbow = start + point(px(60.), px(0.));
    let tip = elbow + point(px(0.), px(40.));
    for (from, to) in [(start, elbow), (elbow, tip)] {
        cx.update_window(h.window, |_, window, cx| {
            press(window, from, cx);
            slide(window, to, false, cx);
            release(window, to, cx);
        })
        .unwrap();
        present_canvas(&h, cx);
    }
    cx.update_window(h.window, |_, window, cx| {
        let middle = start + point(px(30.), px(0.));
        let blank = middle - point(px(0.), px(30.));
        // The frame arriving after release also updates the cursor at the stationary tip.
        assert_eq!(cursor(cx), Some(ToolCursor::Standard(CursorStyle::Arrow)));
        for (position, expected) in [
            (blank, CursorStyle::Crosshair),
            (middle, CursorStyle::Arrow),
        ] {
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(cursor(cx), Some(ToolCursor::Standard(expected)));
        }
        let overlay = h.view.read(cx).editor.overlay();
        assert!(overlay.bones[0].hovered && !overlay.bones[0].selected);
        assert!(overlay.bones[1].selected && !overlay.bones[1].hovered);
        press(window, middle, cx);
        window.render_frame(cx);
        assert_eq!(cursor(cx), Some(ToolCursor::Standard(CursorStyle::Arrow)));
        assert_eq!(h.view.read(cx).editor.overlay().bones.len(), 2);
        release(window, middle, cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
        let doc = editor.document().unwrap();
        let root = doc.skeletal_document().bone_order()[0].clone();
        assert_eq!(doc.context().selection.as_ref().unwrap().id, root);
        assert_eq!(doc.history_lengths(), (2, 0));

        press(window, middle, cx);
        slide(window, blank, false, cx);
        window.render_frame(cx);
        assert_eq!(
            cursor(cx),
            Some(ToolCursor::Standard(CursorStyle::Crosshair))
        );
        assert_eq!(h.view.read(cx).editor.overlay().bones.len(), 3);
        release(window, blank, cx);
        let doc = h.view.read(cx).editor.document().unwrap();
        let model = doc.skeletal_document();
        assert_eq!(model.bone_order().len(), 3);
        let branch = model
            .bone(&doc.context().selection.as_ref().unwrap().id)
            .unwrap();
        assert_eq!(branch.parent_id.as_ref(), Some(&root));
        assert_eq!(doc.history_lengths(), (3, 0));
    })
    .unwrap();
}
