use super::super::{Harness, setup};
use super::common::present_canvas;
use gpui_kit::{AppContext as _, TestAppContext, point, px, test::TestWindowExt};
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
    cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        window.render_frame(cx);
        let icon = window.find(("canvas-move-handle", 0usize)).bounds();
        assert_eq!(icon.size.width, px(16.));
        assert_eq!(icon.size.height, px(16.));
        let handle = h
            .view
            .read(cx)
            .editor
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
            h.view.read(cx).editor.overlay().feedback.active_handle,
            Some(DeformerHandle::Move)
        );
        window.drag(icon.center(), icon.center() + point(px(12.), px(-8.)), cx);
    })
    .unwrap();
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
fn rotation_deformer_cursor_uses_bone_normal_during_hover_and_capture(cx: &mut TestAppContext) {
    use super::super::{document_fixture, setup_with_document};
    use crate::tool_cursors::ToolCursor;
    use gpui_kit::{InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    use zipzi_editor_core::{DeformerAdjustment, HitTarget, ToolId, ViewportPoint};

    let (document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let rotation = document_fixture::object(ObjectKind::Deformer, 501);
    let h = setup_with_document(cx, document, assets);
    h.view.update(cx, |view, cx| {
        let meshes: Vec<_> = view
            .editor
            .layers()
            .iter()
            .map(|mesh| ObjectRef::new(ObjectKind::Mesh, &mesh.id))
            .collect();
        // Isolate the bone from child artwork and the overlapping Warp pick surface.
        for object in meshes
            .into_iter()
            .chain([document_fixture::object(ObjectKind::Deformer, 502)])
        {
            view.editor
                .execute(EditorCommand::SetObjectVisible {
                    object,
                    visible: false,
                })
                .unwrap();
        }
        view.editor
            .execute(EditorCommand::SelectObject(rotation.clone()))
            .unwrap();
        view.editor.reset_view();
        view.redraw(cx);
    });
    // Authored rotation is counterclockwise; cursor variants use screen-space clockwise angles.
    // A horizontal bone therefore needs the 90-degree variant, not the default top handle.
    for (delta, expected) in [(0., 8), (45., 4), (45., 0), (90., 24)] {
        h.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::AdjustDeformer {
                    object: rotation.clone(),
                    adjustment: DeformerAdjustment {
                        translation: Default::default(),
                        angle: delta,
                        scale: 1.,
                    },
                })
                .unwrap();
            view.redraw(cx);
        });
        present_canvas(&h, cx);
        cx.update_window(h.window, |_, window, cx| {
            window.activate_window();
            let start = h.view.read_with(cx, |view, _| {
                let frame = &view.modeling_frame().unwrap().canvas;
                let control = frame
                    .geometry
                    .controls
                    .iter()
                    .find(|c| c.object == rotation)
                    .unwrap();
                let gizmo = frame
                    .geometry
                    .deformer_gizmo(control, frame.transform)
                    .unwrap();
                let tip = gizmo.handles[0].1;
                let dx = tip.x - gizmo.center.x;
                let dy = tip.y - gizmo.center.y;
                let length = dx.hypot(dy);
                // Pick the bone interior, away from its center and scale endpoint.
                let start = ViewportPoint {
                    x: (gizmo.center.x + tip.x) * 0.5 - dy / length * 2.,
                    y: (gizmo.center.y + tip.y) * 0.5 + dx / length * 2.,
                };
                assert_eq!(
                    frame.geometry.hit(
                        start,
                        frame.transform,
                        std::slice::from_ref(&rotation),
                        ToolId::Select,
                        Default::default(),
                    ),
                    Some(HitTarget::RotationHandle(rotation.clone()))
                );
                start
            });
            let body = window.find("canvas-body").bounds();
            let position = body.origin + point(px(start.x), px(start.y));
            assert!(body.contains(&position));
            window.dispatch_event(
                MouseMoveEvent {
                    position,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let check = |window: &gpui_kit::Window, cx: &gpui_kit::App| {
                let view = h.view.read(cx);
                assert_eq!(
                    view.editor.overlay().feedback.active_control_kind,
                    Some(zipzi_editor_core::ControlKind::Rotation)
                );
                let surface = view
                    .viewport_surface(view.presentation.viewport_slots[0], cx)
                    .unwrap();
                assert_eq!(
                    surface.read(cx).tool_cursor_kind,
                    Some(ToolCursor::Rotate(expected))
                );
                assert_eq!(
                    window.requested_cursor_style(),
                    view.tool_cursors.style(ToolCursor::Rotate(expected))
                );
            };
            check(window, cx);
            window.dispatch_event(
                MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            check(window, cx);
            window.dispatch_event(
                MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn command_rotation_drag_keeps_child_artwork_fixed_through_native_events(cx: &mut TestAppContext) {
    use gpui_kit::{
        InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    };
    let h = setup(cx);
    let (mesh, rotation) = h.view.update(cx, |view, cx| {
        let mesh = ObjectRef::new(ObjectKind::Mesh, &view.editor.layers()[0].id);
        let plan = view
            .editor
            .document()
            .unwrap()
            .plan_scene_object_creation(
                zipzi_editor_core::SceneObjectType::Rotation,
                "Rotation".into(),
                &[mesh.clone()],
            )
            .unwrap();
        let rotation = view
            .editor
            .execute_scene_object_creation(view.editor.active_id().unwrap(), &plan)
            .unwrap()
            .suggested_selection[0]
            .clone();
        view.editor
            .execute(EditorCommand::SelectObject(rotation.clone()))
            .unwrap();
        view.redraw(cx);
        (mesh, rotation)
    });
    let before = positions(&h, &mesh, cx);
    let history = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().history_lengths()
    });
    cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        let gizmo = h.view.read_with(cx, |view, _| {
            let frame = &view.modeling_frame().unwrap().canvas;
            let control = frame
                .geometry
                .controls
                .iter()
                .find(|c| c.object == rotation)
                .unwrap();
            frame
                .geometry
                .deformer_gizmo(control, frame.transform)
                .unwrap()
        });
        let start = zipzi_editor_core::ViewportPoint {
            x: (gizmo.center.x + gizmo.handles[0].1.x) * 0.5,
            y: (gizmo.center.y + gizmo.handles[0].1.y) * 0.5,
        };
        let origin = window.find("canvas-body").bounds().origin;
        let from = origin + point(px(start.x), px(start.y));
        let (sin, cos) = 23.4f32.to_radians().sin_cos();
        let (x, y) = (start.x - gizmo.center.x, start.y - gizmo.center.y);
        let end = origin
            + point(
                px(gizmo.center.x + x * cos - y * sin),
                px(gizmo.center.y + x * sin + y * cos),
            );
        let modifiers = Modifiers {
            platform: cfg!(target_os = "macos"),
            control: cfg!(not(target_os = "macos")),
            ..Default::default()
        };
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers,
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
                modifiers,
            }
            .to_platform_input(),
            cx,
        );
        assert!(
            h.view
                .read(cx)
                .editor
                .overlay()
                .feedback
                .deformer_keep_children
        );
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: end,
                modifiers,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    })
    .unwrap();
    for (a, b) in before.iter().zip(positions(&h, &mesh, cx)) {
        assert!((a.x - b.x).hypot(a.y - b.y) < 0.001);
    }
    h.view.read_with(cx, |view, _| {
        assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
        assert_eq!(
            view.editor.document().unwrap().history_lengths(),
            (history.0 + 1, 0)
        );
    });
    h.view.update(cx, |view, cx| {
        view.editor.execute(EditorCommand::Undo).unwrap();
        view.redraw(cx);
    });
    assert_eq!(positions(&h, &mesh, cx), before);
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
    cx.update_window(h.window, |_, window, cx| {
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
    })
    .unwrap();
    let after = positions(&h, &object, cx);
    for (a, b) in before.iter().zip(&after) {
        assert!((b.x - a.x - 0.9).abs() < 0.002, "{a:?} {b:?}");
        assert!((b.y - a.y - 10.).abs() < 0.002);
    }
    cx.update_window(h.window, |_, window, cx| {
        let p = h.view.read(cx).editor.overlay().vertices[0].position;
        window.click_at("canvas-body", point(px(p.x), px(p.y)), cx);
        let overlay = h.view.read(cx).editor.overlay();
        assert!(overlay.warp_frame_lines.is_empty());
        assert!(overlay.handles.is_empty());
        window.press("shift-right", cx);
        window.render_frame(cx);
    })
    .unwrap();
    let local = positions(&h, &object, cx);
    assert!((local[0].x - after[0].x - 10.).abs() < 0.002);
    assert_eq!(&local[1..], &after[1..]);
    super::super::properties::fill(&h, "property-input-name", "Editing", cx);
    cx.update_window(h.window, |_, window, cx| {
        window.press("left", cx);
        window.press("shift-up", cx);
        window.render_frame(cx);
    })
    .unwrap();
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
    let end = cx
        .update_window(h.window, |_, window, cx| {
            window.activate_window();
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .overlay()
                    .vertices
                    .iter()
                    .all(|v| !v.selected)
            );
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
        })
        .unwrap();
    let free = positions(&h, &object, cx);
    let fine = Modifiers {
        shift: true,
        alt: true,
        ..Default::default()
    };
    for _ in 0..2 {
        // No mouse movement: pressing Shift+Alt immediately changes pivot and scale steps.
        cx.update_window(h.window, |_, window, cx| {
            window.dispatch_event(
                ModifiersChangedEvent {
                    modifiers: fine,
                    capslock: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        })
        .unwrap();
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
        cx.update_window(h.window, |_, window, cx| {
            window.dispatch_event(
                ModifiersChangedEvent {
                    modifiers: Modifiers::default(),
                    capslock: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
        })
        .unwrap();
        assert_eq!(positions(&h, &object, cx), free);
    }
    // Pointer events also carry authoritative state if a modifier notification was missed.
    cx.update_window(h.window, |_, window, cx| {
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
    })
    .unwrap();
    assert_eq!(positions(&h, &object, cx), free);
    cx.update_window(h.window, |_, window, cx| {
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
    })
    .unwrap();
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
