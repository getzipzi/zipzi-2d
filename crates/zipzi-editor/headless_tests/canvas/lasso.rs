use super::super::{Harness, setup};
use super::common::present_canvas;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    App, AppContext as _, InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, TestAppContext, Window, point, px,
};
use zipzi_editor_core::{ToolId, ViewportPoint};

fn selected(harness: &Harness, cx: &App) -> Vec<u32> {
    harness
        .view
        .read(cx)
        .editor
        .overlay()
        .vertices
        .iter()
        .filter(|v| v.selected)
        .map(|v| v.id)
        .collect()
}

#[gpui_kit::test]
fn canvas_cursor_capture_survives_leaving_canvas_and_restores_after_release(
    cx: &mut TestAppContext,
) {
    use gpui_kit::CursorStyle;
    let h = setup(cx);
    present_canvas(&h, cx);
    cx.update_window(h.window, |_, window, cx| window.click("tool_lasso", cx))
        .unwrap();
    present_canvas(&h, cx);
    for (button, expected, cancel) in [
        (MouseButton::Left, CursorStyle::Crosshair, false),
        (MouseButton::Middle, CursorStyle::ClosedHand, false),
        (MouseButton::Left, CursorStyle::Crosshair, true),
        (MouseButton::Middle, CursorStyle::ClosedHand, true),
    ] {
        h.view.update(cx, |view, cx| {
            view.editor.reset_view();
            view.redraw(cx);
        });
        present_canvas(&h, cx);
        cx.update_window(h.window, |_, window, cx| {
            window.activate_window();
            let body = window.find("canvas-body").bounds();
            let vertex = h.view.read(cx).editor.overlay().vertices[0].position;
            let start = body.origin + point(px(vertex.x - 22.), px(vertex.y - 22.));
            assert!(body.contains(&start));
            let outside = body.origin + point(px(10.), px(-10.));
            window.dispatch_event(
                MouseMoveEvent {
                    position: outside,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let idle_cursor = window.requested_cursor_style();
            assert_ne!(
                idle_cursor, expected,
                "the header must exercise a different cursor"
            );
            window.dispatch_event(
                MouseDownEvent {
                    position: start,
                    button,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert!(
                h.view.read(cx).editor.viewport_interaction_active(),
                "{button:?}, cancel={cancel}"
            );
            window.dispatch_event(
                MouseMoveEvent {
                    position: outside,
                    pressed_button: Some(button),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(window.requested_cursor_style(), expected);
            if cancel {
                window.press("escape", cx);
                window.render_frame(cx);
                assert_eq!(window.requested_cursor_style(), idle_cursor);
            }
            window.dispatch_event(
                MouseUpEvent {
                    position: outside,
                    button,
                    click_count: 1,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(window.requested_cursor_style(), idle_cursor);
            assert!(!h.view.read(cx).editor.viewport_interaction_active());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn lasso_cursor_keeps_press_time_selection_after_modifiers_are_released(cx: &mut TestAppContext) {
    use crate::tool_cursors::ToolCursor;
    use gpui_kit::ModifiersChangedEvent;
    use zipzi_editor_core::CanvasSelectionOperation as O;
    let h = setup(cx);
    present_canvas(&h, cx);
    for (modifiers, operation) in [
        (Modifiers::default(), O::Replace),
        (
            Modifiers {
                shift: true,
                ..Default::default()
            },
            O::Add,
        ),
        (
            Modifiers {
                alt: true,
                ..Default::default()
            },
            O::Remove,
        ),
    ] {
        cx.update_window(h.window, |_, window, cx| {
            window.activate_window();
            window.click("tool_lasso", cx);
            let point = h.view.read(cx).editor.overlay().vertices[0].position;
            draw(&h, point, modifiers, false, window, cx);
            window.dispatch_event(
                ModifiersChangedEvent {
                    modifiers: Modifiers::default(),
                    capslock: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let cursor = |cx: &App| {
                let view = h.view.read(cx);
                view.viewport_surface(view.presentation.viewport_slots[0], cx)
                    .unwrap()
                    .read(cx)
                    .tool_cursor_kind
            };
            assert_eq!(cursor(cx), Some(ToolCursor::Lasso(operation)));
            window.press("escape", cx);
            window.render_frame(cx);
            assert_eq!(cursor(cx), Some(ToolCursor::Lasso(O::Replace)));
            assert_eq!(
                h.view.read(cx).editor.document().unwrap().history_lengths(),
                (0, 0)
            );
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn idle_lasso_cursor_updates_modifiers_while_canvas_is_not_focused(cx: &mut TestAppContext) {
    use crate::tool_cursors::ToolCursor;
    use gpui_kit::ModifiersChangedEvent;
    use gpui_kit::component::WindowExt;
    use zipzi_editor_core::CanvasSelectionOperation as O;

    let (document, assets) =
        super::super::document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    let h = super::super::setup_character_document(cx, document, assets);
    present_canvas(&h, cx);
    super::common::select_first_vertex(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        window.click("tool_lasso", cx);
        window.click(format!("parameter-value-{parameter}"), cx);
        assert!(window.has_focused_input(cx));
        let vertex = h.view.read(cx).editor.overlay().vertices[0].position;
        let origin = window.find("canvas-body").bounds().origin;
        window.dispatch_event(
            MouseMoveEvent {
                position: origin + point(px(vertex.x - 22.), px(vertex.y - 22.)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        // Keep the pointer on the canvas while keyboard focus stays in Properties.
        window.render_frame(cx);
        let cursor = |cx: &App| {
            let view = h.view.read(cx);
            view.viewport_surface(view.presentation.viewport_slots[0], cx)
                .unwrap()
                .read(cx)
                .tool_cursor_kind
        };
        assert_eq!(cursor(cx), Some(ToolCursor::Lasso(O::Replace)));
        for (modifiers, operation) in [
            (
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
                O::Add,
            ),
            (
                Modifiers {
                    alt: true,
                    ..Default::default()
                },
                O::Remove,
            ),
            (Modifiers::default(), O::Replace),
        ] {
            window.dispatch_event(
                ModifiersChangedEvent {
                    modifiers,
                    capslock: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            assert_eq!(cursor(cx), Some(ToolCursor::Lasso(operation)));
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn direct_point_selection_survives_shape_changes_and_select_all(cx: &mut TestAppContext) {
    let h = setup(cx);
    present_canvas(&h, cx);
    cx.update_window(h.window, |_, window, cx| {
        assert!(window.try_find("canvas-selection-bar").is_none());
        window.click("tool_select", cx);
        for _ in 0..2 {
            window.press("secondary-a", cx);
            window.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert!(!editor.document().unwrap().context().selections.is_empty());
            assert!(!editor.canvas_components().is_empty());
            assert!(editor.overlay().vertices.iter().all(|v| v.selected));
        }
        let objects = h
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .context()
            .selections
            .clone();
        window.press("escape", cx);
        window.render_frame(cx);
        let v = h.view.read(cx).editor.overlay().vertices[0].position;
        window.click_at("canvas-body", point(px(v.x), px(v.y)), cx);
        assert_eq!(selected(&h, cx).len(), 1);
        for tool in ["tool_lasso", "tool_select"] {
            window.click(tool, cx);
            window.press("secondary-a", cx);
            window.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert!(!editor.canvas_components().is_empty());
            assert_eq!(editor.document().unwrap().context().selections, objects);
            assert!(!selected(&h, cx).is_empty());
        }
        window.press("escape", cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.canvas_components().is_empty());
        assert_eq!(editor.document().unwrap().context().selections, objects);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    })
    .unwrap();
}

#[gpui_kit::test]
fn select_all_shortcut_selects_canvas_vertices_and_leaves_text_selection_to_inputs(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::{WindowExt, input::AnyInputState};
    for tool in [ToolId::Select, ToolId::Lasso] {
        let (document, assets) =
            super::super::document_fixture::sample_document_with_binding(true).unwrap();
        let parameter = document.parameters()[0].id.clone();
        let harness = super::super::setup_character_document(cx, document, assets);
        present_canvas(&harness, cx);
        cx.update_window(harness.window, |_, window, cx| {
            window.click(
                if tool == ToolId::Lasso {
                    "tool_lasso"
                } else {
                    "tool_select"
                },
                cx,
            );
            for _ in 0..2 {
                window.press("secondary-a", cx);
                window.render_frame(cx);
                let editor = &harness.view.read(cx).editor;
                assert_eq!(editor.document().unwrap().context().selections.len(), 1);
                assert_eq!(editor.canvas_components().len(), 4);
                assert!(editor.overlay().vertices.iter().all(|v| v.selected));
            }
            let vertex = harness.view.read(cx).editor.overlay().vertices[0].position;
            window.click_at("canvas-body", point(px(vertex.x), px(vertex.y)), cx);
            window.press("secondary-a", cx);
            window.render_frame(cx);
            let vertices = harness.view.read(cx).editor.overlay().vertices.clone();
            assert_eq!(vertices.len(), 4);
            assert!(vertices.iter().all(|v| v.selected && v.editable));
            // Leave a partial canvas selection so text Select All cannot silently change it.
            let other = vertices[1].position;
            window.click_with_options(
                "canvas-body",
                gpui_kit::test::ClickOptions::new()
                    .with_offset(point(px(other.x), px(other.y)))
                    .with_modifiers(Modifiers {
                        shift: true,
                        ..Default::default()
                    }),
                cx,
            );
            let before = selected(&harness, cx);
            assert_eq!(before.len(), 3);
            window.click(format!("parameter-value-{parameter}"), cx);
            window.press("secondary-a", cx);
            let Some(AnyInputState::Input(input)) = window.focused_input(cx) else {
                panic!("input not focused")
            };
            assert_eq!(
                input.read(cx).selected_range(),
                0..input.read(cx).value().len()
            );
            assert_eq!(selected(&harness, cx), before);
            let view = harness.view.read(cx);
            assert_eq!(view.editor.active_tool(), tool);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        })
        .unwrap();
    }
}

fn draw(
    harness: &Harness,
    center: ViewportPoint,
    modifiers: Modifiers,
    finish: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let origin = window.find("canvas-body").bounds().origin;
    let at = |x, y| origin + point(px(center.x + x), px(center.y + y));
    window.dispatch_event(
        MouseDownEvent {
            button: MouseButton::Left,
            position: at(-22., -22.),
            modifiers,
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input(),
        cx,
    );
    window.render_frame(cx);
    for (x, y) in [(22., -22.), (22., 22.)] {
        window.dispatch_event(
            MouseMoveEvent {
                position: at(x, y),
                pressed_button: Some(MouseButton::Left),
                modifiers,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    }
    let view = harness.view.read(cx);
    assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
    assert!(view.editor.gesture_active());
    let is_lasso = view.editor.active_tool() == ToolId::Lasso;
    assert_eq!(!view.editor.overlay().lasso.is_empty(), is_lasso);
    assert_eq!(view.editor.overlay().marquee.is_some(), !is_lasso);
    if is_lasso {
        let operation = if modifiers.alt {
            zipzi_editor_core::CanvasSelectionOperation::Remove
        } else if modifiers.shift {
            zipzi_editor_core::CanvasSelectionOperation::Add
        } else {
            zipzi_editor_core::CanvasSelectionOperation::Replace
        };
        assert_eq!(
            view.viewport_surface(view.presentation.viewport_slots[0], cx)
                .unwrap()
                .read(cx)
                .tool_cursor_kind,
            Some(crate::tool_cursors::ToolCursor::Lasso(operation))
        );
    }
    assert!(!view.editor.document().unwrap().has_pending_edit());
    assert_eq!(
        view.editor
            .viewport_interaction_hints(view.editor.current_viewport_interaction().unwrap()),
        &[
            zipzi_editor_core::InteractionHint::Drag(if is_lasso {
                zipzi_editor_core::HintAction::LassoSelect
            } else {
                zipzi_editor_core::HintAction::Transform
            }),
            zipzi_editor_core::InteractionHint::Shift(zipzi_editor_core::HintAction::AddSelection),
            zipzi_editor_core::InteractionHint::Alt(zipzi_editor_core::HintAction::RemoveSelection),
            zipzi_editor_core::InteractionHint::Command(
                zipzi_editor_core::CommandId::CancelGesture
            ),
        ][..]
    );
    if finish {
        // No final Move: native Up must supply the last polygon vertex.
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: at(if is_lasso { -22. } else { 22. }, 22.),
                modifiers,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
    }
}

#[gpui_kit::test]
fn selection_tools_native_modifiers_and_shortcuts_preserve_components(cx: &mut TestAppContext) {
    for tool in [ToolId::Select, ToolId::Lasso] {
        let harness = setup(cx);
        present_canvas(&harness, cx);
        super::common::select_first_vertex(&harness, cx);
        cx.update_window(harness.window, |_, window, cx| {
            let vertices = harness.view.read(cx).editor.overlay().vertices.clone();
            let original = harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .selected_vertex_positions();
            let evaluations = harness.view.read(cx).editor.evaluation_count();
            window.click(
                if tool == ToolId::Lasso {
                    "tool_lasso"
                } else {
                    "tool_select"
                },
                cx,
            );
            assert_eq!(harness.view.read(cx).editor.active_tool(), tool);
            draw(
                &harness,
                vertices[0].position,
                Modifiers::default(),
                true,
                window,
                cx,
            );
            assert_eq!(selected(&harness, cx), vec![vertices[0].id]);
            draw(
                &harness,
                vertices[1].position,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
                true,
                window,
                cx,
            );
            assert_eq!(selected(&harness, cx).len(), 2);
            draw(
                &harness,
                vertices[0].position,
                Modifiers {
                    alt: true,
                    shift: true,
                    ..Default::default()
                },
                true,
                window,
                cx,
            );
            assert_eq!(selected(&harness, cx), vec![vertices[1].id]);
            window.press("v", cx);
            assert_eq!(harness.view.read(cx).editor.active_tool(), ToolId::Select);
            assert_eq!(selected(&harness, cx), vec![vertices[1].id]);
            window.press("l", cx);
            assert_eq!(harness.view.read(cx).editor.active_tool(), ToolId::Lasso);
            assert_eq!(selected(&harness, cx), vec![vertices[1].id]);
            let view = harness.view.read(cx);
            assert_eq!(
                view.editor.document().unwrap().selected_vertex_positions(),
                original
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
            assert_eq!(view.editor.evaluation_count(), evaluations);
            assert!(!view.editor.gesture_active());
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn lasso_hover_cursor_and_vertex_drag_use_select_editing_and_preserve_the_tool(
    cx: &mut TestAppContext,
) {
    for cancel in [false, true] {
        let harness = setup(cx);
        present_canvas(&harness, cx);
        super::common::select_first_vertex(&harness, cx);
        cx.update_window(harness.window, |_, window, cx| {
            let vertices = harness.view.read(cx).editor.overlay().vertices.clone();
            let original = harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .selected_vertex_positions();
            window.click("tool_lasso", cx);
            draw(
                &harness,
                vertices[0].position,
                Modifiers::default(),
                true,
                window,
                cx,
            );
            draw(
                &harness,
                vertices[1].position,
                Modifiers {
                    shift: true,
                    ..Default::default()
                },
                true,
                window,
                cx,
            );
            assert_eq!(selected(&harness, cx).len(), 2);
            let origin = window.find("canvas-body").bounds().origin;
            let start = origin + point(px(vertices[0].position.x), px(vertices[0].position.y));
            let end = start + point(px(24.), px(12.));
            window.dispatch_event(
                MouseMoveEvent {
                    position: start,
                    pressed_button: None,
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let overlay = harness.view.read(cx).editor.overlay();
            assert!(
                overlay
                    .vertices
                    .iter()
                    .any(|v| v.id == vertices[0].id && v.hovered)
            );
            assert_eq!(
                overlay.feedback.active_component.as_ref().map(|c| c.id),
                Some(vertices[0].id)
            );
            assert_eq!(harness.view.read(cx).editor.active_tool(), ToolId::Lasso);
            {
                let view = harness.view.read(cx);
                assert_eq!(
                    view.viewport_surface(view.presentation.viewport_slots[0], cx)
                        .unwrap()
                        .read(cx)
                        .tool_cursor_kind,
                    Some(crate::tool_cursors::ToolCursor::Move)
                );
            }
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: start,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let view = harness.view.read(cx);
            assert!(!view.editor.document().unwrap().has_pending_edit());
            assert_eq!(
                view.editor.viewport_interaction_hints(
                    view.editor.current_viewport_interaction().unwrap()
                ),
                &[
                    zipzi_editor_core::InteractionHint::Drag(
                        zipzi_editor_core::HintAction::Transform
                    ),
                    zipzi_editor_core::InteractionHint::Command(
                        zipzi_editor_core::CommandId::CancelGesture
                    )
                ][..]
            );
            window.dispatch_event(
                MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let view = harness.view.read(cx);
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            assert!(view.editor.document().unwrap().has_pending_edit());
            assert!(view.editor.overlay().lasso.is_empty());
            assert!(view.editor.overlay().marquee.is_none());
            assert_eq!(
                view.editor
                    .overlay()
                    .feedback
                    .active_component
                    .as_ref()
                    .map(|c| c.id),
                Some(vertices[0].id)
            );
            let positions = view.editor.document().unwrap().selected_vertex_positions();
            assert_eq!(
                positions
                    .iter()
                    .zip(&original)
                    .filter(|(a, b)| a != b)
                    .count(),
                2
            );
            if cancel {
                window.press("escape", cx);
            } else {
                window.dispatch_event(
                    MouseUpEvent {
                        button: MouseButton::Left,
                        position: end,
                        modifiers: Default::default(),
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            window.render_frame(cx);
            let view = harness.view.read(cx);
            assert_eq!(view.editor.active_tool(), ToolId::Lasso);
            assert!(!view.editor.gesture_active());
            assert!(!view.editor.document().unwrap().has_pending_edit());
            assert_eq!(selected(&harness, cx).len(), 2);
            assert_eq!(
                view.editor.document().unwrap().selected_vertex_positions(),
                if cancel { original } else { positions }
            );
            assert_eq!(
                view.editor.document().unwrap().history_lengths(),
                (usize::from(!cancel), 0)
            );
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn lasso_blank_click_keeps_objects_and_clears_native_point_selection(cx: &mut TestAppContext) {
    for (shift, alt) in [(false, false), (true, false), (false, true), (true, true)] {
        let harness = setup(cx);
        present_canvas(&harness, cx);
        super::common::select_first_vertex(&harness, cx);
        cx.update_window(harness.window, |_, window, cx| {
            window.click("tool_lasso", cx);
            let v = harness.view.read(cx).editor.overlay().vertices[0].position;
            draw(&harness, v, Modifiers::default(), true, window, cx);
            assert_eq!(selected(&harness, cx).len(), 1);
            let bounds = window.find("canvas-body").bounds();
            let blank = bounds.bottom_right() - point(px(8.), px(8.));
            let modifiers = Modifiers {
                shift,
                alt,
                ..Default::default()
            };
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: blank,
                    modifiers,
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            assert_eq!(selected(&harness, cx).len(), 1);
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: blank,
                    modifiers,
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let view = harness.view.read(cx);
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.context().selections.len(), 1);
            assert_eq!(doc.context().selection, doc.context().inspected);
            assert!(view.editor.canvas_components().is_empty());
            assert!(selected(&harness, cx).is_empty());
            assert!(!view.editor.gesture_active());
            assert_eq!(doc.history_lengths(), (0, 0));
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn lasso_escape_switch_and_focus_loss_discard_native_capture(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    present_canvas(&harness, cx);
    super::common::select_first_vertex(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("tool_lasso", cx);
        let v = harness.view.read(cx).editor.overlay().vertices[0].position;
        draw(&harness, v, Modifiers::default(), true, window, cx);
    })
    .unwrap();
    for cancel in 0..3 {
        cx.update_window(harness.window, |_, window, cx| {
            window.click("tool_lasso", cx);
            let vertices = harness.view.read(cx).editor.overlay().vertices.clone();
            let before = selected(&harness, cx);
            draw(
                &harness,
                vertices[1].position,
                Modifiers::default(),
                false,
                window,
                cx,
            );
            assert_eq!(selected(&harness, cx), before);
            match cancel {
                0 => window.press("escape", cx),
                1 => window.press("v", cx),
                _ => {
                    let focus = harness.view.read(cx).focus.clone();
                    window.focus(&focus, cx);
                }
            }
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let view = harness.view.read(cx);
            assert!(!view.editor.gesture_active(), "cancel {cancel}");
            assert!(view.editor.overlay().lasso.is_empty());
            assert_eq!(selected(&harness, cx).len(), 1);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        })
        .unwrap();
    }
}
