use super::super::{Harness, setup};
use super::common::present_canvas;
use gpui_kit::{TestAppContext, point, px, test::TestWindowExt};
use zipzi_editor_core::{EditorCommand, ModelPoint, ObjectKind, ObjectRef};

fn positions(h: &Harness, object: &ObjectRef, cx: &mut TestAppContext) -> Vec<ModelPoint> {
    present_canvas(h, cx);
    h.view.read_with(cx, |view, _| {
        view.modeling_frame_for(view.presentation.viewport_slots[0])
            .unwrap()
            .canvas
            .geometry
            .mesh(&object.id)
            .unwrap()
            .vertices
            .iter()
            .map(|(_, p)| *p)
            .collect()
    })
}

#[gpui_kit::test]
fn move_icon_keeps_frame_hover_drag_and_undo_working(cx: &mut TestAppContext) {
    use zipzi_editor_core::DeformerHandle;
    let h = setup(cx);
    present_canvas(&h, cx);
    h.view.update(cx, |view, cx| {
        view.editor.set_zoom_at(view.editor.view().zoom * 0.8, None);
        view.redraw(cx);
    });
    let object = h.view.read_with(cx, |view, _| {
        view.editor
            .document()
            .unwrap()
            .context()
            .selection
            .clone()
            .unwrap()
    });
    let before = positions(&h, &object, cx);
    let scale = h.view.read_with(cx, |view, _| {
        view.modeling_frame().unwrap().canvas.transform.scale
    });
    h.in_window(cx, |window, cx| {
        window.activate_window();
        window.render_frame(cx);
        let icon = window.find(("canvas-move-handle", 0usize)).bounds();
        assert_eq!(icon.size.width, px(16.));
        assert_eq!(icon.size.height, px(16.));
        let handle = h
            .editor(cx)
            .overlay()
            .handles
            .clone()
            .into_iter()
            .find(|h| h.movement)
            .unwrap()
            .position;
        let expected =
            window.find("canvas-body").bounds().origin + point(px(handle.x), px(handle.y));
        assert!((icon.center().x - expected.x).as_f32().abs() <= 0.5);
        assert!((icon.center().y - expected.y).as_f32().abs() <= 0.5);
        window.hover(("canvas-move-handle", 0usize), cx);
        assert_eq!(
            h.editor(cx).overlay().feedback.active_handle,
            Some(DeformerHandle::Move)
        );
        window.drag(icon.center(), icon.center() + point(px(12.), px(-8.)), cx);
    });
    let after = positions(&h, &object, cx);
    for (a, b) in before.iter().zip(&after) {
        assert!((b.x - a.x - 12. / scale).abs() < 0.002);
        assert!((b.y - a.y - 8. / scale).abs() < 0.002);
    }
    h.view.update(cx, |view, cx| {
        assert!(!view.editor.gesture_active());
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
        view.editor.execute(EditorCommand::Undo).unwrap();
        view.redraw(cx);
    });
    assert_eq!(positions(&h, &object, cx), before);
}

#[gpui_kit::test]
fn arrows_nudge_canvas_objects_and_points_but_leave_text_carets_alone(cx: &mut TestAppContext) {
    let h = setup(cx);
    let object = h.view.update(cx, |view, cx| {
        let object = ObjectRef::new(ObjectKind::Mesh, &view.editor.layers()[0].id);
        view.editor
            .execute(EditorCommand::SelectObject(object.clone()))
            .unwrap();
        view.redraw(cx);
        object
    });
    let before = positions(&h, &object, cx);
    h.in_window(cx, |window, cx| {
        window.activate_window();
        let focus = h
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .active_viewport()
            .read(cx)
            .focus
            .clone();
        window.focus(&focus, cx);
        for key in ["right", "shift-up", "alt-left"] {
            window.press(key, cx);
            window.render_frame(cx);
        }
    });
    let after = positions(&h, &object, cx);
    for (a, b) in before.iter().zip(&after) {
        assert!((b.x - a.x - 0.9).abs() < 0.002, "{a:?} {b:?}");
        assert!((b.y - a.y - 10.).abs() < 0.002);
    }
    h.in_window(cx, |window, cx| {
        let p = h.editor(cx).overlay().vertices[0].position;
        window.click_at("canvas-body", point(px(p.x), px(p.y)), cx);
        let overlay = h.editor(cx).overlay();
        assert!(overlay.warp_frame_lines.is_empty());
        assert!(overlay.handles.is_empty());
        window.press("shift-right", cx);
        window.render_frame(cx);
    });
    let local = positions(&h, &object, cx);
    assert!((local[0].x - after[0].x - 10.).abs() < 0.002);
    assert_eq!(&local[1..], &after[1..]);
    super::super::properties::fill(&h, "property-input-name", "Editing", cx);
    h.in_window(cx, |window, cx| {
        window.press("left", cx);
        window.press("shift-up", cx);
        window.render_frame(cx);
    });
    assert_eq!(positions(&h, &object, cx), local);
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error)
    });
}

#[gpui_kit::test]
fn frame_scale_modifiers_update_on_key_changes_and_pointer_events(cx: &mut TestAppContext) {
    use gpui_kit::{
        InputEvent as _, Modifiers, ModifiersChangedEvent, MouseButton, MouseDownEvent,
        MouseMoveEvent, MouseUpEvent,
    };
    let h = setup(cx);
    let object = h.view.update(cx, |view, cx| {
        let object = ObjectRef::new(ObjectKind::Mesh, &view.editor.layers()[0].id);
        view.editor
            .execute(EditorCommand::SelectObject(object.clone()))
            .unwrap();
        view.redraw(cx);
        object
    });
    let before = positions(&h, &object, cx);
    let center = ModelPoint {
        x: (before[0].x + before[2].x) / 2.,
        y: (before[0].y + before[2].y) / 2.,
    };
    let end = h.in_window(cx, |window, cx| {
        window.activate_window();
        assert!(h.editor(cx).overlay().vertices.iter().all(|v| !v.selected));
        let (start, scale) = h.view.read_with(cx, |view, _| {
            (
                view.editor.overlay().handles[4].position,
                view.modeling_frame_for(view.presentation.viewport_slots[0])
                    .unwrap()
                    .canvas
                    .transform
                    .scale,
            )
        });
        let from = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
        let end = from
            + point(
                px((before[2].x - center.x) * 0.237 * scale),
                px((center.y - before[0].y) * 0.237 * scale),
            );
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        end
    });
    let free = positions(&h, &object, cx);
    let fine = Modifiers {
        shift: true,
        alt: true,
        ..Default::default()
    };
    for _ in 0..2 {
        // No mouse movement: pressing Shift+Alt immediately changes pivot and scale steps.
        h.in_window(cx, |window, cx| {
            window.dispatch_event(
                ModifiersChangedEvent {
                    modifiers: fine,
                    capslock: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        for (a, b) in before.iter().zip(positions(&h, &object, cx)) {
            assert!(
                (b.x - center.x - (a.x - center.x) * 1.24).abs() < 0.002,
                "{a:?} {b:?}"
            );
            assert!(
                (b.y - center.y - (a.y - center.y) * 1.24).abs() < 0.002,
                "{a:?} -> {b:?}, center={center:?}, state={:?}",
                h.view.read_with(cx, |view, _| view
                    .editor
                    .overlay()
                    .feedback
                    .interaction_label)
            );
        }
        h.in_window(cx, |window, cx| {
            window.dispatch_event(
                ModifiersChangedEvent {
                    modifiers: Modifiers::default(),
                    capslock: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        });
        assert_eq!(positions(&h, &object, cx), free);
    }
    // Pointer events also carry authoritative state if a modifier notification was missed.
    h.in_window(cx, |window, cx| {
        window.dispatch_event(
            ModifiersChangedEvent {
                modifiers: fine,
                capslock: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseMoveEvent {
                position: end,
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    assert_eq!(positions(&h, &object, cx), free);
    h.in_window(cx, |window, cx| {
        window.dispatch_event(
            ModifiersChangedEvent {
                modifiers: fine,
                capslock: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: end,
                modifiers: Modifiers::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    });
    assert_eq!(positions(&h, &object, cx), free);
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
    });
    h.view.update(cx, |view, cx| {
        view.editor.execute(EditorCommand::Undo).unwrap();
        view.redraw(cx);
    });
    assert_eq!(positions(&h, &object, cx), before);
}
