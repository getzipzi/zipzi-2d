use super::super::setup;
use super::common::*;
#[path = "../../../../fixtures/multi-mesh-edit.rs"]
mod glue_fixture;
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, InputEvent as _, PinchEvent, ScrollDelta, ScrollEvent, TestAppContext, point,
    px,
};

#[gpui_kit::test]
fn mesh_scene_demand_flushes_latest_and_uses_release_position(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let harness = setup(cx);
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        let start = harness.view.read(cx).editor.overlay().vertices[1].position;
        let from = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        let before = harness.view.read(cx).editor.evaluation_count();
        let pointer_move = |dx, dy| {
            MouseMoveEvent {
                position: from + point(px(dx), px(dy)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input()
        };
        window.dispatch_event(pointer_move(-1., 0.), cx);
        assert_eq!(harness.view.read(cx).editor.evaluation_count(), before);
        for index in 1..=3 {
            window.dispatch_event(pointer_move(-12. * index as f32, 6.), cx);
            assert_eq!(
                harness.view.read(cx).editor.evaluation_count(),
                before + 1,
                "the first changed candidate requests a scene immediately"
            );
        }
        window.simulate_next_frame(cx);
        assert_eq!(
            harness.view.read(cx).editor.evaluation_count(),
            before + 2,
            "one trailing evaluation for both queued moves"
        );
        let shown = harness
            .view
            .read(cx)
            .editor
            .document()
            .unwrap()
            .selected_vertex_positions();
        window.dispatch_event(pointer_move(-24., 6.), cx);
        window.dispatch_event(pointer_move(-12., 6.), cx);
        assert_eq!(harness.view.read(cx).editor.evaluation_count(), before + 3);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: from + point(px(-36.), px(6.)),
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .selected_vertex_positions(),
            shown
        );
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (1, 0)
        );
        window.simulate_next_frame(cx);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .selected_vertex_positions(),
            shown,
            "scheduled callback must not replay input after release"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn mesh_scene_demand_keeps_the_last_legal_candidate_and_settles_at_the_boundary(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

    for (flush_before_release, cancel) in [(true, false), (false, false), (false, true)] {
        let harness = setup(cx);
        harness.view.update(cx, |view, _| {
            // A finite pointer can still map to a non-finite source position.
            view.editor.set_zoom_at(0.5, None);
        });
        present_canvas(&harness, cx);
        cx.update_window(harness.window, |_, window, cx| {
            let surface = harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .active_viewport()
                .clone();
            let positions = |cx: &gpui_kit::App| {
                harness
                    .view
                    .read(cx)
                    .editor
                    .document()
                    .unwrap()
                    .selected_vertex_positions()
            };
            let evaluations = |cx: &gpui_kit::App| harness.view.read(cx).editor.evaluation_count();
            let original = positions(cx);
            let start = harness.view.read(cx).editor.overlay().vertices[1].position;
            let from = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: from,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let before = evaluations(cx);
            let move_to = |position| {
                MouseMoveEvent {
                    position,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input()
            };
            window.dispatch_event(move_to(from + point(px(-1.), px(0.))), cx);
            assert_eq!(evaluations(cx), before);
            window.dispatch_event(move_to(from + point(px(-12.), px(6.))), cx);
            let first = positions(cx);
            assert_ne!(first, original);
            assert_eq!(evaluations(cx), before + 1);

            window.dispatch_event(move_to(from + point(px(-24.), px(6.))), cx);
            let last_legal = positions(cx);
            assert_ne!(
                first, last_legal,
                "the second candidate must apply before the frame"
            );
            assert_eq!(evaluations(cx), before + 1);
            let valid_feedback = harness
                .view
                .read(cx)
                .editor
                .overlay()
                .feedback
                .interaction_label;
            let invalid = point(px(f32::MAX), from.y);
            window.dispatch_event(move_to(invalid), cx);
            assert_eq!(positions(cx), last_legal);
            let rejected_feedback = harness
                .view
                .read(cx)
                .editor
                .overlay()
                .feedback
                .interaction_label;
            assert!(
                rejected_feedback.is_some() && rejected_feedback != valid_feedback,
                "the rejected candidate must report its constraint: {rejected_feedback:?}"
            );
            assert!(surface.read(cx).mesh_input_pending());

            if flush_before_release {
                window.simulate_next_frame(cx);
                assert_eq!(evaluations(cx), before + 2);
                assert!(!surface.read(cx).mesh_input_pending());
            }
            if cancel {
                window.press("escape", cx);
            } else {
                window.dispatch_event(
                    MouseUpEvent {
                        button: MouseButton::Left,
                        position: invalid,
                        modifiers: Default::default(),
                        click_count: 1,
                    }
                    .to_platform_input(),
                    cx,
                );
            }
            let view = harness.view.read(cx);
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            assert!(!view.editor.gesture_active());
            assert_eq!(
                view.editor.document().unwrap().history_lengths(),
                (usize::from(!cancel), 0)
            );
            assert_eq!(&positions(cx), if cancel { &original } else { &last_legal });
            assert_eq!(evaluations(cx), before + 2);
            assert!(!surface.read(cx).mesh_input_pending());
            window.simulate_next_frame(cx);
            assert_eq!(evaluations(cx), before + 2, "the old frame must be inert");
            if !cancel {
                window.press("secondary-z", cx);
                assert_eq!(positions(cx), original);
            }
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn mesh_scene_demand_preserves_shift_lock_through_modifier_changes(cx: &mut TestAppContext) {
    use gpui_kit::{Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};

    let harness = setup(cx);
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        let vertex = |cx: &gpui_kit::App| {
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .selected_vertex_positions()[1]
                .1
        };
        let start = harness.view.read(cx).editor.overlay().vertices[1].position;
        let from = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
        let original = vertex(cx);
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        let move_by = |dx, dy, shift| {
            MouseMoveEvent {
                position: from + point(px(dx), px(dy)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Modifiers {
                    shift,
                    ..Default::default()
                },
            }
            .to_platform_input()
        };
        window.dispatch_event(move_by(-12., 4., false), cx);
        window.dispatch_event(move_by(-18., 6., false), cx);
        assert_ne!(vertex(cx).y, original.y);

        // The first shifted sample locks X, even though the next sample has
        // a greater vertical displacement and arrives before the next frame.
        window.dispatch_event(move_by(-24., 10., true), cx);
        window.dispatch_event(move_by(-28., 40., true), cx);
        let locked = vertex(cx);
        assert_eq!(locked.y, original.y);
        assert_ne!(locked.x, original.x);
        window.dispatch_event(move_by(-28., 40., false), cx);
        let unlocked = vertex(cx);
        assert_eq!(unlocked.x, locked.x);
        assert_ne!(unlocked.y, locked.y);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: from + point(px(-28.), px(40.)),
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.simulate_next_frame(cx);
        assert_eq!(vertex(cx), unlocked);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (1, 0)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn mesh_drag_release_evaluates_final_position_without_intermediate_moves(cx: &mut TestAppContext) {
    use zipzi_editor_core::{CanvasInput, EditorCommand, ViewportPoint};
    let harness = setup(cx);
    present_canvas(&harness, cx);
    harness.view.update(cx, |view, _| {
        let binding = view.editor.primary_viewport_binding().unwrap();
        let start = view.editor.overlay().vertices[1].position;
        let token = view
            .editor
            .begin_canvas_gesture(binding, start, false, false, false)
            .unwrap()
            .capture
            .unwrap();
        assert!(view.editor.mesh_vertex_drag_for(binding));
        let original = view.editor.document().unwrap().selected_vertex_positions();
        assert!(!original.is_empty());
        let history = view.editor.document().unwrap().history_lengths();
        let end = ViewportPoint {
            x: start.x - 24.,
            y: start.y + 12.,
        };
        view.editor
            .update_canvas_gesture(
                token,
                CanvasInput::Move {
                    point: end,
                    left_down: true,
                },
            )
            .unwrap();
        let expected = view.editor.document().unwrap().selected_vertex_positions();
        assert_ne!(original, expected);
        view.editor.cancel_viewport_interaction(token);
        assert_eq!(
            view.editor.document().unwrap().selected_vertex_positions(),
            original
        );
        let preview = view.editor.preview().unwrap();
        assert!(view.editor.present_frame(preview.canvas.unwrap()));
        let token = view
            .editor
            .begin_canvas_gesture(binding, start, false, false, false)
            .unwrap()
            .capture
            .unwrap();
        view.editor
            .update_canvas_gesture(token, CanvasInput::Up { point: end })
            .unwrap();
        assert!(!view.editor.mesh_vertex_drag_for(binding));
        assert_eq!(
            view.editor.document().unwrap().selected_vertex_positions(),
            expected
        );
        assert_eq!(
            view.editor.document().unwrap().history_lengths(),
            (history.0 + 1, 0)
        );
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            view.editor.document().unwrap().selected_vertex_positions(),
            original
        );
    });
}

#[gpui_kit::test]
fn bound_parameter_slider_stays_quiet_until_a_canvas_edit_is_attempted(cx: &mut TestAppContext) {
    let (document, assets) =
        super::super::document_fixture::sample_document_with_binding(true).unwrap();
    let parameter = document.parameters()[0].id.clone();
    assert_preview_slider_quiet_until_edit(
        cx,
        document,
        assets,
        parameter,
        &["stored keyform", "Pose"],
    );
}

#[gpui_kit::test]
fn blendshape_parameter_slider_stays_quiet_until_a_canvas_edit_is_attempted(
    cx: &mut TestAppContext,
) {
    let (document, assets) = super::super::document_fixture::rectangle_document(true).unwrap();
    let parameter = document
        .parameters()
        .into_iter()
        .find(|p| p.name == "Blend")
        .unwrap()
        .id;
    assert_preview_slider_quiet_until_edit(cx, document, assets, parameter, &["BlendShape"]);
}

#[gpui_kit::test]
fn glue_parameter_slider_and_connected_vertex_edit_stay_available(cx: &mut TestAppContext) {
    let (mut document, assets) = super::super::document_fixture::rectangle_document(true).unwrap();
    document
        .select(&uuid::Uuid::from_u128(909).to_string())
        .unwrap();
    let parameter = document
        .parameters()
        .into_iter()
        .find(|p| p.name == "Pose")
        .unwrap()
        .id;
    assert_preview_slider_quiet_until_edit(cx, document, assets, parameter, &[]);
}

#[gpui_kit::test]
fn glue_toolbar_switches_connections_and_visible_weight_brushes(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, GlueBrushMode, ObjectKind, ObjectRef, ToolId};
    let assets = tempfile::tempdir().unwrap();
    let mut session = glue_fixture::create(
        assets.path(),
        include_bytes!("../../../zipzi-editor-core/tests/fixtures/alpha-asymmetric.png"),
    )
    .unwrap();
    let glue_id = glue_fixture::id(5);
    crate::test_fixture::publish_fixture(&mut session, "Glue", |edit| {
        crate::test_fixture::insert_glue(
            edit,
            zipzi_core::Glue {
                id: glue_id.clone(),
                mesh_a_id: glue_fixture::id(2).into(),
                mesh_b_id: glue_fixture::id(4).into(),
                pairs: vec![zipzi_core::GlueVertexPair {
                    vertex_a: Some(0),
                    vertex_b: Some(0),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
    })
    .unwrap();
    let saved =
        crate::test_fixture::save_fixture(&mut session, &assets.path().join("glue.zipzi")).unwrap();
    let document = zipzi_editor_core::Document::open(&saved.path).unwrap();
    let harness = super::super::setup_with_document(cx, document, assets);
    cx.update_window(harness.window, |_, _, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::SelectObjects(vec![]))
                .unwrap();
            view.redraw(cx);
        });
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("tool_glue", cx);
        window.render_frame(cx);
        assert!(window.find(format!("glue-label-{glue_id}")).visible());
        assert!(
            window.try_find("brush-selection-controls").is_none(),
            "brush controls wait for a Glue target"
        );
        assert!(!harness.view.read(cx).editor.glue_editing_weights());
        window.click(format!("glue-label-{glue_id}"), cx);
        window.render_frame(cx);
        assert!(window.find("glue-brush-modes").visible());
        assert!(harness.view.read(cx).editor.glue_editing_weights());
        window.click("tool_select", cx);
        window.render_frame(cx);
        assert!(window.try_find("brush-selection-controls").is_none());
        window.click(format!("glue-label-{glue_id}"), cx);
        window.render_frame(cx);
        assert!(window.find("glue-brush-modes").visible());
        assert!(harness.view.read(cx).editor.glue_editing_weights());
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (0, 0)
        );
    })
    .unwrap();
    cx.update_window(harness.window, |_, _, cx| {
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::SelectObjects(
                    [2, 4]
                        .map(|id| ObjectRef::new(ObjectKind::Mesh, glue_fixture::id(id)))
                        .into(),
                ))
                .unwrap();
            view.redraw(cx);
        });
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("tool_manual_mesh", cx);
        window.render_frame(cx);
        assert!(window.find("mesh-edit-actions").visible());
        assert!(window.find("mesh-glue-add-point").visible());
        assert!(window.find("mesh-glue-bind").visible());
        assert!(window.find("mesh-glue-unbind").visible());
        assert!(window.try_find("glue-stitch-bar").is_none());
        window.click("mesh-glue-add-point", cx);
        window.render_frame(cx);
        assert!(
            harness
                .view
                .read(cx)
                .editor
                .manual_glue_controls(
                    harness
                        .view
                        .read(cx)
                        .editor
                        .primary_viewport_binding()
                        .unwrap()
                )
                .unwrap()
                .add_glue_point
        );
        window.click("tool_manual_mesh", cx);
        harness.view.update(cx, |view, cx| {
            view.editor
                .execute(EditorCommand::SelectObject(ObjectRef::new(
                    ObjectKind::Glue,
                    glue_id.clone(),
                )))
                .unwrap();
            view.redraw(cx);
        });
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("glue-edit-points", cx);
        window.render_frame(cx);
        assert!(window.find("mesh-edit-actions").visible());
        assert!(harness.view.read(cx).editor.manual_active());
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("mesh-glue-weights", cx);
        window.render_frame(cx);
        assert!(window.find("glue-brush-modes").visible());
        window.click("glue-mode-follow-b", cx);
        assert_eq!(
            harness.view.read(cx).editor.glue_brush_mode(),
            GlueBrushMode::FollowB
        );
        assert_eq!(harness.view.read(cx).editor.active_tool(), ToolId::Glue);
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (0, 0)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn blendshape_slider_selects_a_delta_keyform_for_canvas_editing(cx: &mut TestAppContext) {
    let (document, assets) = super::super::document_fixture::rectangle_document(true).unwrap();
    let parameter = document
        .parameters()
        .into_iter()
        .find(|p| p.name == "Blend")
        .unwrap()
        .id;
    assert_preview_slider_quiet_until_edit(cx, document, assets, parameter, &[]);
}

#[gpui_kit::test]
fn blendshape_slider_zero_keyform_allows_base_editing(cx: &mut TestAppContext) {
    let (document, assets) = super::super::document_fixture::rectangle_document(true).unwrap();
    let parameter = document
        .parameters()
        .into_iter()
        .find(|p| p.name == "Blend")
        .unwrap()
        .id;
    assert_preview_slider_quiet_until_edit_at(cx, document, assets, parameter, &[], Some(0.));
}

fn assert_preview_slider_quiet_until_edit(
    cx: &mut TestAppContext,
    document: zipzi_editor_core::Document,
    assets: tempfile::TempDir,
    parameter: String,
    expected_reason: &[&str],
) {
    assert_preview_slider_quiet_until_edit_at(
        cx,
        document,
        assets,
        parameter,
        expected_reason,
        None,
    );
}

fn assert_preview_slider_quiet_until_edit_at(
    cx: &mut TestAppContext,
    document: zipzi_editor_core::Document,
    assets: tempfile::TempDir,
    parameter: String,
    expected_reason: &[&str],
    final_fraction: Option<f32>,
) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let is_blend = document
        .parameters()
        .iter()
        .find(|p| p.id == parameter)
        .unwrap()
        .name
        == "Blend";
    let final_fraction = final_fraction.unwrap_or(if is_blend && expected_reason.is_empty() {
        1.
    } else {
        0.65
    });
    let harness = super::super::setup_with_document(cx, document, assets);
    if is_blend && expected_reason.is_empty() {
        harness.view.update(cx, |v, cx| {
            v.editor
                .open_character_axis(v.editor.active_id().unwrap(), &parameter)
                .unwrap();
            v.redraw(cx);
        });
    }
    cx.update_window(harness.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    present_canvas(&harness, cx);
    harness
        .view
        .update(cx, |view, cx| view.set_status_message("Ready", cx));
    let track = cx
        .update_window(harness.window, |_, window, _| {
            window
                .within(format!("parameter-row-{parameter}"))
                .find("slider-bar-container")
                .bounds()
        })
        .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: point(track.left() + px(1.), track.center().y),
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    for fraction in [0.35, 0.65] {
        cx.update_window(harness.window, |_, window, cx| {
            window.dispatch_event(
                MouseMoveEvent {
                    position: point(track.left() + track.size.width * fraction, track.center().y),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        present_canvas(&harness, cx);
        harness.view.update(cx, |view, cx| {
            for frame in view.presentation.viewport_frames.values_mut() {
                frame.error = None;
            }
            // Frame adoption synchronizes these notices in the real preview worker.
            view.sync_viewport_notice(cx);
            crate::workspace::status_bar::StatusBar::sync(&view.feedback.bar, view, cx);
            let value = view
                .editor
                .document()
                .unwrap()
                .parameters()
                .into_iter()
                .find(|p| p.id == parameter)
                .unwrap()
                .value;
            assert!(value > 0. && value < 1.);
            assert_eq!(
                view.editor.overlay().feedback.unavailable.is_some(),
                !expected_reason.is_empty() || is_blend
            );
            let blocked = !expected_reason.is_empty() || is_blend;
            assert!(
                view.editor
                    .overlay()
                    .vertices
                    .iter()
                    .all(|v| v.editable == !blocked)
            );
            assert!(view.feedback.error.is_none());
            assert_eq!(
                view.feedback.bar.read(cx).displayed_message(),
                Some(("Ready", false))
            );
        });
    }
    cx.update_window(harness.window, |_, window, cx| {
        window.dispatch_event(
            MouseMoveEvent {
                position: point(
                    track.left() + track.size.width * final_fraction,
                    track.center().y,
                ),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: point(
                    track.left() + track.size.width * final_fraction,
                    track.center().y,
                ),
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let p = harness
            .view
            .read_with(cx, |view, _| view.editor.overlay().vertices[0].position);
        let start = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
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
        harness
            .view
            .read_with(cx, |view, _| assert!(view.feedback.error.is_none()));
        window.dispatch_event(
            MouseMoveEvent {
                position: start + point(px(-20.), px(10.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        harness.view.read_with(cx, |view, _| {
            if expected_reason.is_empty() {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                assert!(view.editor.document().unwrap().has_pending_edit());
                return;
            }
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            assert!(!view.editor.document().unwrap().has_pending_edit());
            assert!(view.editor.overlay().vertices.iter().all(|v| !v.selected));
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        });
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: start + point(px(-20.), px(10.)),
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        if expected_reason.is_empty() {
            harness.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
            });
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn viewport_transform_delta_updates_status_bar_and_clears_on_finish_or_cancel(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{
        CanvasInput, DeformerHandle, EditorCommand, ObjectKind, ObjectRef, ViewportPoint,
    };
    let (document, assets) =
        super::super::document_fixture::sample_document_with_scene_objects().unwrap();
    let harness = super::super::setup_with_document(cx, document, assets);
    let object = ObjectRef::new(ObjectKind::Deformer, uuid::Uuid::from_u128(502).to_string());
    for cancel in [false, true] {
        harness.view.update(cx, |view, _| {
            view.editor
                .execute(EditorCommand::SelectObject(object.clone()))
                .unwrap();
        });
        present_canvas(&harness, cx);
        harness.view.update(cx, |view, cx| {
            // Synthetic frames have no running preview worker.
            for frame in view.presentation.viewport_frames.values_mut() {
                frame.error = None;
            }
            view.set_status_message("Ready", cx);
            let frame = view.modeling_frame().unwrap().canvas.clone();
            let control = frame
                .geometry
                .controls
                .iter()
                .find(|control| control.object == object)
                .unwrap();
            let gizmo = frame
                .geometry
                .deformer_gizmo(control, frame.transform)
                .unwrap();
            let start = gizmo
                .handles
                .iter()
                .find(|(handle, _)| *handle == DeformerHandle::Scale(4))
                .unwrap()
                .1;
            let token = view
                .editor
                .begin_canvas_gesture(frame.version.binding, start, false, false, false)
                .unwrap()
                .capture
                .unwrap();
            let mut previous = None;
            let mut end = start;
            for distance in [20., 40.] {
                end = ViewportPoint {
                    x: start.x + distance,
                    y: start.y + distance,
                };
                view.editor
                    .update_canvas_gesture(
                        token,
                        CanvasInput::Move {
                            point: end,
                            left_down: true,
                        },
                    )
                    .unwrap();
                let delta = view
                    .editor
                    .overlay_for_viewport(token.binding)
                    .feedback
                    .interaction_label
                    .unwrap();
                assert!(delta.contains('%'));
                let delta = format!("Whole Warp · {delta}");
                assert_ne!(previous.as_ref(), Some(&delta));
                crate::workspace::status_bar::StatusBar::sync(&view.feedback.bar, view, cx);
                assert_eq!(
                    view.feedback.bar.read(cx).displayed_message(),
                    Some((delta.as_str(), false))
                );
                previous = Some(delta);
            }
            view.set_edit_error("Operation failed", cx);
            assert_eq!(
                view.feedback.bar.read(cx).displayed_message(),
                Some(("Operation failed", true))
            );
            view.clear_edit_error(cx);
            assert_eq!(
                view.feedback.bar.read(cx).displayed_message(),
                Some((previous.as_deref().unwrap(), false))
            );
            view.editor
                .update_canvas_gesture(
                    token,
                    if cancel {
                        CanvasInput::Cancel
                    } else {
                        CanvasInput::Up { point: end }
                    },
                )
                .unwrap();
            crate::workspace::status_bar::StatusBar::sync(&view.feedback.bar, view, cx);
            assert_eq!(view.feedback.bar.read(cx).displayed_message(), None);
        });
    }
}

#[gpui_kit::test]
fn viewport_editing_notice_uses_timed_status_message_without_a_canvas_banner(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{EditorCommand, ObjectKind, ObjectRef};
    let harness = setup(cx);
    present_canvas(&harness, cx);
    let object = harness.view.read_with(cx, |view, _| {
        ObjectRef::new(ObjectKind::Mesh, view.editor.layers()[0].id.clone())
    });
    harness.view.update(cx, |view, cx| {
        // This test presents a synthetic frame without starting the preview worker.
        for frame in view.presentation.viewport_frames.values_mut() {
            frame.error = None;
        }
        view.editor
            .execute(EditorCommand::SelectCanvasObjects(vec![object.clone()]))
            .unwrap();
        view.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![object.clone()],
                locked: true,
            })
            .unwrap();
        view.sync_viewport_notice(cx);
    });
    let reason = harness.view.read_with(cx, |view, cx| {
        let reason = view.editor.overlay().feedback.unavailable.unwrap();
        assert_eq!(
            view.feedback.bar.read(cx).displayed_message(),
            Some((reason.as_str(), false))
        );
        reason
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("canvas-vertex-notice").is_none());
        assert!(window.find("app-status-message").visible());
    })
    .unwrap();
    cx.run_until_parked();
    cx.background_executor
        .advance_clock(crate::EditorView::STATUS_MESSAGE_TIMEOUT);
    cx.run_until_parked();
    harness.view.update(cx, |view, cx| {
        view.sync_viewport_notice(cx);
        assert_eq!(
            view.editor.overlay().feedback.unavailable.as_deref(),
            Some(reason.as_str())
        );
        assert!(view.feedback.bar.read(cx).displayed_message().is_none());
        view.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![object.clone()],
                locked: false,
            })
            .unwrap();
        view.sync_viewport_notice(cx);
        view.set_edit_error("Operation failed", cx);
        view.editor
            .execute(EditorCommand::SetObjectsLocked {
                objects: vec![object],
                locked: true,
            })
            .unwrap();
        view.sync_viewport_notice(cx);
        assert_eq!(
            view.feedback.bar.read(cx).displayed_message(),
            Some(("Operation failed", true))
        );
    });
}

#[gpui_kit::test]
fn hover_without_a_presented_frame_keeps_document_observers_idle(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};

    let harness = setup(cx);
    assert!(
        harness
            .view
            .read_with(cx, |view, _| view.modeling_frame().is_none())
    );
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe =
        cx.update(|cx| cx.observe(&harness.view, move |_, _| observed.set(observed.get() + 1)));
    cx.update_window(harness.window, |_, window, cx| {
        window.hover("canvas-body", cx);
        window.dispatch_event(
            gpui_kit::MouseExitEvent {
                position: window.find("canvas-body").bounds().center(),
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    assert_eq!(notifications.get(), 0);
    harness.view.read_with(cx, |view, _| {
        assert!(!view.editor.gesture_active());
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn losing_the_presented_frame_rolls_back_a_live_edit_and_notifies_observers(
    cx: &mut TestAppContext,
) {
    use std::{cell::Cell, rc::Rc};

    let harness = setup(cx);
    present_canvas(&harness, cx);
    let original = harness.view.update(cx, |view, _| {
        let original = view.editor.document().unwrap().selected_vertex_positions();
        let start = view.editor.overlay().vertices[1].position;
        let binding = view.editor.primary_viewport_binding().unwrap();
        let token = view
            .editor
            .begin_canvas_gesture(binding, start, false, false, false)
            .unwrap()
            .capture
            .unwrap();
        assert!(
            view.editor
                .update_canvas_gesture(
                    token,
                    zipzi_editor_core::CanvasInput::Move {
                        point: zipzi_editor_core::ViewportPoint {
                            x: start.x - 24.,
                            y: start.y + 12.,
                        },
                        left_down: true,
                    }
                )
                .unwrap()
                .model_changed
        );
        assert!(view.editor.gesture_active());
        assert_ne!(
            view.editor.document().unwrap().selected_vertex_positions(),
            original
        );
        view.presentation
            .viewport_frames
            .entry(view.presentation.viewport_slots[0])
            .or_default()
            .modeling = None;
        original
    });
    let notifications = Rc::new(Cell::new(0));
    let observed = notifications.clone();
    let _observe =
        cx.update(|cx| cx.observe(&harness.view, move |_, _| observed.set(observed.get() + 1)));
    cx.update_window(harness.window, |_, window, cx| {
        window.hover("canvas-body", cx)
    })
    .unwrap();
    assert!(notifications.get() > 0);
    harness.view.read_with(cx, |view, _| {
        assert!(!view.editor.gesture_active());
        assert_eq!(
            view.editor.document().unwrap().selected_vertex_positions(),
            original
        );
        assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn surface_click_and_tool_shortcuts_use_document_selection(cx: &mut TestAppContext) {
    let harness = setup(cx);
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        let (selected, point) = harness.view.read_with(cx, |view, _| {
            (
                view.editor
                    .document()
                    .unwrap()
                    .selected_id()
                    .unwrap()
                    .to_owned(),
                view.modeling_frame()
                    .as_ref()
                    .unwrap()
                    .canvas
                    .transform
                    .to_viewport(zipzi_editor_core::ModelPoint { x: 128., y: 128. }),
            )
        });
        window.click_at("canvas-body", gpui_kit::point(px(point.x), px(point.y)), cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.document().unwrap().selected_id(),
                Some(selected.as_str())
            );
            assert_eq!(view.editor.active_tool(), zipzi_editor_core::ToolId::Select);
            assert_eq!(view.editor.overlay().vertices.len(), 4);
            assert!(view.editor.overlay().vertices.iter().all(|v| !v.selected));
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        });
        window.press("e", cx);
        assert_eq!(
            harness
                .view
                .read_with(cx, |view, _| view.editor.active_tool()),
            zipzi_editor_core::ToolId::Select
        );
        window.press("v", cx);
        assert_eq!(
            harness
                .view
                .read_with(cx, |view, _| view.editor.active_tool()),
            zipzi_editor_core::ToolId::Select
        );
        window.press("d", cx);
        assert_eq!(
            harness
                .view
                .read_with(cx, |view, _| view.editor.active_tool()),
            zipzi_editor_core::ToolId::Select
        );
        window.press("g", cx);
        assert_eq!(
            harness.view.read(cx).editor.active_tool(),
            zipzi_editor_core::ToolId::Glue
        );
        harness.view.update(cx, |view, cx| {
            view.run_command(zipzi_editor_core::CommandId::GlueTool, window, cx)
        });
        assert_eq!(
            harness
                .view
                .read_with(cx, |view, _| view.editor.active_tool()),
            zipzi_editor_core::ToolId::Glue
        );
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            let checked = |id| {
                view.menus.state.commands[zipzi_editor_core::COMMANDS
                    .iter()
                    .position(|spec| spec.id == id)
                    .unwrap()]
                .checked
            };
            assert!(checked(zipzi_editor_core::CommandId::GlueTool));
            assert!(!checked(zipzi_editor_core::CommandId::SelectTool));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn overlap_menu_selects_a_candidate_and_keeps_history(cx: &mut TestAppContext) {
    let harness = setup(cx);
    present_canvas(&harness, cx);
    let original = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().context().selection.clone()
    });
    let top = harness.view.read_with(cx, |view, _| {
        view.editor
            .layers()
            .into_iter()
            .find(|l| l.name == "Second")
            .unwrap()
            .id
    });
    cx.update_window(harness.window, |_, window, cx| {
        let center = harness.view.read_with(cx, |view, _| {
            view.modeling_frame()
                .unwrap()
                .canvas
                .transform
                .to_viewport(zipzi_editor_core::ModelPoint { x: 128., y: 128. })
        });
        window.click_with_options(
            "canvas-body",
            gpui_kit::test::ClickOptions::new()
                .with_offset(point(px(center.x), px(center.y)))
                .with_button(gpui_kit::MouseButton::Right),
            cx,
        );
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_some());
        assert_eq!(
            harness.view.read_with(cx, |view, _| view
                .editor
                .document()
                .unwrap()
                .context()
                .selection
                .clone()),
            original
        );
        window.within("popup-menu").click(1usize, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        harness.view.read_with(cx, |view, cx| {
            assert!(
                view.dock
                    .as_ref()
                    .unwrap()
                    .active_viewport()
                    .read(cx)
                    .focus
                    .is_focused(window)
            );
            assert_eq!(
                view.editor.document().unwrap().selected_id(),
                Some(top.as_str())
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn helper_menu_toggles_preserve_selection_history_and_canvas_focus(cx: &mut TestAppContext) {
    use zipzi_editor_core::{CommandId, DeformerVisibility};
    let harness = setup(cx);
    present_canvas(&harness, cx);
    let original = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().context().selections.clone()
    });
    for (index, expected) in [
        (
            0usize,
            DeformerVisibility {
                hide_unselected_warps: false,
                hide_unselected_bone_controls: false,
                ancestors: true,
                all: false,
            },
        ),
        (
            1usize,
            DeformerVisibility {
                hide_unselected_warps: false,
                hide_unselected_bone_controls: false,
                ancestors: true,
                all: true,
            },
        ),
        (
            0usize,
            DeformerVisibility {
                hide_unselected_warps: false,
                hide_unselected_bone_controls: false,
                ancestors: false,
                all: true,
            },
        ),
        (1usize, DeformerVisibility::default()),
    ] {
        cx.update_window(harness.window, |_, window, cx| {
            let center = harness.view.read_with(cx, |view, _| {
                view.modeling_frame()
                    .unwrap()
                    .canvas
                    .transform
                    .to_viewport(zipzi_editor_core::ModelPoint { x: 128., y: 128. })
            });
            window.click_with_options(
                "canvas-body",
                gpui_kit::test::ClickOptions::new()
                    .with_offset(point(px(center.x), px(center.y)))
                    .with_button(gpui_kit::MouseButton::Right),
                cx,
            );
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            let mut root = window.within("popup-menu");
            let display = (0..12usize)
                .find(|&i| {
                    root.try_find(i).is_some_and(|item| {
                        item.label() == Some(crate::t!("menu.deformer_visibility").as_ref())
                    })
                })
                .unwrap();
            root.hover(display, cx);
            window.render_frame(cx);
            let mut submenu = window.within("submenu");
            let mut menu = submenu.within("popup-menu");
            for (row, command) in [
                (0usize, CommandId::ToggleAncestorDeformers),
                (1usize, CommandId::ToggleDeformers),
            ] {
                assert_eq!(
                    menu.find(row).label(),
                    Some(rust_i18n::t!(command.spec().label).as_ref())
                );
            }
            menu.click(index, cx);
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("popup-menu").is_none());
            harness.view.read_with(cx, |view, cx| {
                assert_eq!(view.editor.deformer_visibility(), expected);
                assert_eq!(view.menus.state.deformer_visibility, expected);
                assert_eq!(
                    view.editor.document().unwrap().context().selections,
                    original
                );
                assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
                assert!(
                    view.dock
                        .as_ref()
                        .unwrap()
                        .active_viewport()
                        .read(cx)
                        .focus
                        .is_focused(window)
                );
            });
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn vertex_drag_commits_once_and_shortcut_undo_redo_restores_geometry(cx: &mut TestAppContext) {
    let harness = setup(cx);
    present_canvas(&harness, cx);
    let original = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().selected_vertex_positions()
    });
    cx.update_window(harness.window, |_, window, cx| {
        let start = harness
            .view
            .read_with(cx, |view, _| view.editor.overlay().vertices[1].position);
        let origin = window.find("canvas-body").bounds().origin;
        let from = origin + point(px(start.x), px(start.y));
        window.drag(from, from + point(px(-24.), px(12.)), cx);
        harness.view.read_with(cx, |view, _| {
            assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
            let positions = view.editor.document().unwrap().selected_vertex_positions();
            assert_ne!(positions[1], original[1]);
            for i in [0, 2, 3] {
                assert_eq!(positions[i], original[i]);
            }
            assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
            assert!(!view.editor.gesture_active());
        });
        window.press("secondary-z", cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor.document().unwrap().selected_vertex_positions(),
                original
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 1));
            assert_eq!(
                view.editor
                    .overlay()
                    .vertices
                    .iter()
                    .filter(|v| v.selected)
                    .map(|v| v.id)
                    .collect::<Vec<_>>(),
                vec![original[1].0]
            );
        });
        window.press("secondary-shift-z", cx);
        harness.view.read_with(cx, |view, _| {
            assert_ne!(
                view.editor.document().unwrap().selected_vertex_positions(),
                original
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
            assert_eq!(
                view.editor
                    .overlay()
                    .vertices
                    .iter()
                    .filter(|v| v.selected)
                    .map(|v| v.id)
                    .collect::<Vec<_>>(),
                vec![original[1].0]
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn escape_tool_switch_and_focus_loss_cancel_a_live_vertex_drag(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent};
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    let original = harness.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().selected_vertex_positions()
    });
    for cancel in 0..3 {
        present_canvas(&harness, cx);
        cx.update_window(harness.window, |_, window, cx| {
            window.click("tool_select", cx);
            let start = harness
                .view
                .read_with(cx, |view, _| view.editor.overlay().vertices[1].position);
            let from = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
            let to = from + point(px(-24.), px(12.));
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: from,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(
                MouseMoveEvent {
                    position: to,
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            harness.view.read_with(cx, |view, _| {
                assert!(view.feedback.error.is_none(), "{:?}", view.feedback.error);
                assert!(view.editor.document().unwrap().has_pending_edit());
                assert_ne!(
                    view.editor.document().unwrap().selected_vertex_positions(),
                    original
                );
            });
            let before_navigation = harness.view.read_with(cx, |view, _| {
                (
                    view.editor.view(),
                    view.editor.document().unwrap().selected_vertex_positions(),
                )
            });
            for event in [
                ScrollEvent {
                    position: to,
                    delta: ScrollDelta::Pixels(point(px(30.), px(20.))),
                    ..Default::default()
                }
                .to_platform_input(),
                PinchEvent {
                    position: to,
                    delta: 0.2,
                    ..Default::default()
                }
                .to_platform_input(),
            ] {
                window.dispatch_event(event, cx);
                window.render_frame(cx);
            }
            harness.view.read_with(cx, |view, _| {
                assert_eq!(view.editor.view().zoom, before_navigation.0.zoom);
                assert_eq!(view.editor.view().pan, before_navigation.0.pan);
                assert_eq!(
                    view.editor.document().unwrap().selected_vertex_positions(),
                    before_navigation.1
                );
                assert!(view.editor.document().unwrap().has_pending_edit());
            });
            match cancel {
                0 => window.press("escape", cx),
                1 => window.press("h", cx),
                _ => {
                    let focus = harness.view.read_with(cx, |view, _| view.focus.clone());
                    window.focus(&focus, cx);
                }
            }
        })
        .unwrap();
        cx.run_until_parked();
        cx.update_window(harness.window, |_, window, cx| {
            window.render_frame(cx);
            harness.view.read_with(cx, |view, _| {
                assert!(
                    !view.editor.gesture_active(),
                    "cancel path {cancel} left a gesture active"
                );
                assert_eq!(
                    view.editor.document().unwrap().selected_vertex_positions(),
                    original,
                    "cancel path {cancel} must roll back before mouse release"
                );
            });
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: window.find("canvas-body").bounds().center(),
                    modifiers: Default::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            harness.view.read_with(cx, |view, _| {
                assert_eq!(
                    view.editor.document().unwrap().selected_vertex_positions(),
                    original
                );
                assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
                assert!(!view.editor.gesture_active());
                assert!(!view.editor.document().unwrap().has_pending_edit());
            });
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn selected_warp_exposes_points_and_object_handles_together(cx: &mut TestAppContext) {
    use zipzi_core::{Canvas, Transform, TransformData, Vec2, WarpTransform};
    use zipzi_editor_core::{Document, ModelPoint, ToolId};
    let assets = tempfile::tempdir().unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        Canvas::new(256., 256., Vec2::new(0., 0.), 1.),
    )
    .unwrap();
    crate::test_fixture::publish_fixture(&mut session, "fixture", |edit| {
        crate::test_fixture::insert_transform(
            edit,
            Transform {
                id: id.clone(),
                name: "Warp".into(),
                data: TransformData::Warp(WarpTransform {
                    bezier: None,
                    rows: 1,
                    columns: 1,
                    quad: true,
                    points: vec![
                        Vec2::new(32., 32.),
                        Vec2::new(224., 32.),
                        Vec2::new(32., 224.),
                        Vec2::new(224., 224.),
                    ],
                }),
                ..Default::default()
            },
        )
    })
    .unwrap();
    let saved =
        crate::test_fixture::save_fixture(&mut session, &assets.path().join("model")).unwrap();
    let harness =
        super::super::setup_with_document(cx, Document::open(&saved.path).unwrap(), assets);
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        let outline = harness
            .view
            .read(cx)
            .modeling_frame()
            .as_ref()
            .unwrap()
            .canvas
            .transform
            .to_viewport(ModelPoint { x: 128., y: 32. });
        window.click_at("canvas-body", point(px(outline.x), px(outline.y)), cx);
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        assert!(window.try_find("deformer-actions").is_none());
        assert!(window.try_find("tool_deformer").is_none());
        assert!(window.try_find("deformer-adjust").is_none());
        assert!(
            window
                .try_find("deformer-input-editor.deformer_angle")
                .is_none()
        );
        harness.view.read_with(cx, |view, _| {
            assert_eq!(
                view.editor
                    .document()
                    .unwrap()
                    .context()
                    .selection
                    .as_ref()
                    .map(|r| r.id.as_str()),
                Some(id.as_str())
            );
            assert_eq!(view.editor.active_tool(), ToolId::Select);
            assert!(view.editor.overlay().vertices.iter().all(|v| !v.selected));
            assert_eq!(
                view.editor
                    .overlay()
                    .handles
                    .iter()
                    .filter(|h| !h.round && !h.movement)
                    .count(),
                8
            );
            assert_eq!(
                view.editor
                    .overlay()
                    .handles
                    .iter()
                    .filter(|h| h.round && !h.tangent)
                    .count(),
                1
            );
        });
        assert_eq!(harness.view.read(cx).editor.overlay().vertices.len(), 8);
        assert!(window.try_find("deformer-keep-children").is_none());
        assert!(window.try_find("deformer-warp-bezier").is_none());
        assert!(window.try_find("deformer-warp-fine").is_none());
        let start = harness.view.read_with(cx, |view, _| {
            view.editor
                .overlay()
                .handles
                .iter()
                .find(|h| h.tangent)
                .unwrap()
                .position
        });
        let bounds = window.find("canvas-body").bounds();
        let start = bounds.origin + point(px(start.x), px(start.y));
        window.drag(start, start + point(px(20.), px(0.)), cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.active_tool(), ToolId::Select);
            assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
        });
    })
    .unwrap();
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        let original = harness.view.read_with(cx, |view, _| {
            view.modeling_frame()
                .as_ref()
                .unwrap()
                .canvas
                .geometry
                .controls[0]
                .points
                .clone()
        });
        window.hover("canvas-body", cx);
        window.press("h", cx);
        let bounds = window.find("canvas-body").bounds();
        let start = bounds.center();
        window.drag(start, start + point(px(20.), px(0.)), cx);
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.document().unwrap().history_lengths(), (1, 0));
            assert_eq!(
                view.modeling_frame()
                    .as_ref()
                    .unwrap()
                    .canvas
                    .geometry
                    .controls[0]
                    .points,
                original
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn a_cancelled_capture_does_not_swallow_the_next_pointer_down(cx: &mut TestAppContext) {
    let harness = setup(cx);
    present_canvas(&harness, cx);
    cx.update_window(harness.window, |_, window, cx| {
        let start = harness.view.read(cx).editor.overlay().vertices[1].position;
        let position = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
        let press = gpui_kit::MouseDownEvent {
            button: gpui_kit::MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        };
        window.dispatch_event(press.clone().to_platform_input(), cx);
        assert!(harness.view.read(cx).editor.gesture_active());
        let canvas = harness
            .view
            .read(cx)
            .modeling_frame()
            .unwrap()
            .image
            .clone();
        harness.view.update(cx, |view, _| {
            let document = view.editor.active_id().unwrap();
            view.editor
                .end_editing(document, zipzi_editor_core::EditingLifecycle::BlockingUi)
                .unwrap();
        });
        assert!(!harness.view.read(cx).editor.gesture_active());
        harness.view.update(cx, |view, _| {
            let frame = view.editor.preview().unwrap().canvas.unwrap();
            assert!(view.editor.present_frame(frame.clone()));
            view.presentation
                .viewport_frames
                .entry(frame.version.binding.viewport)
                .or_default()
                .modeling = Some(crate::preview::Presented {
                image: canvas,
                canvas: frame.clone(),
            });
        });
        window.dispatch_event(press.to_platform_input(), cx);
        assert!(harness.view.read(cx).editor.gesture_active());
        window.dispatch_event(
            gpui_kit::MouseUpEvent {
                button: gpui_kit::MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        assert!(!harness.view.read(cx).editor.gesture_active());
        assert_eq!(
            harness
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths(),
            (0, 0)
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn escape_under_canvas_select_exits_points_before_clearing_objects(cx: &mut TestAppContext) {
    use gpui_kit::{MouseButton, MouseDownEvent, MouseUpEvent};
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    present_canvas(&harness, cx);

    cx.update_window(harness.window, |_, window, cx| {
        window.click("tool_select", cx);
        assert_eq!(
            harness.view.read(cx).editor.active_tool(),
            zipzi_editor_core::ToolId::Select
        );

        let start = harness
            .view
            .read_with(cx, |view, _| view.editor.overlay().vertices[1].position);
        let from = window.find("canvas-body").bounds().origin + point(px(start.x), px(start.y));
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);

        harness.view.read_with(cx, |view, _| {
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .context()
                    .selections
                    .is_empty()
            );
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .selected_vertex_positions()
                    .is_empty()
            );
        });

        window.press("backspace", cx);
        window.render_frame(cx);
        assert!(!harness.view.read(cx).modal);
        window.press("escape", cx);
        window.render_frame(cx);
        let editor = &harness.view.read(cx).editor;
        assert!(editor.canvas_components().is_empty());
        assert!(!editor.document().unwrap().context().selections.is_empty());
        assert!(editor.overlay().vertices.iter().all(|v| !v.selected));
        window.press("escape", cx);
        window.render_frame(cx);

        harness.view.read_with(cx, |view, _| {
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .context()
                    .selections
                    .is_empty()
            );
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .selected_vertex_positions()
                    .is_empty()
            );
            assert!(view.editor.overlay().vertices.is_empty());
        });

        // Re-select by clicking the vertex again.
        window.click("tool_select", cx);
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);

        harness.view.read_with(cx, |view, _| {
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .context()
                    .selections
                    .is_empty()
            );
        });

        // Switch to Hand tool: pressing escape does NOT clear selection.
        window.press("h", cx);
        assert_eq!(
            harness.view.read(cx).editor.active_tool(),
            zipzi_editor_core::ToolId::Hand
        );
        window.press("escape", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert!(
                !view
                    .editor
                    .document()
                    .unwrap()
                    .context()
                    .selections
                    .is_empty()
            );
        });

        // Switch back to Select tool.
        window.press("v", cx);
        assert_eq!(
            harness.view.read(cx).editor.active_tool(),
            zipzi_editor_core::ToolId::Select
        );

        // The platform shortcut triggers Deselect and clears selection.
        window.press("secondary-d", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, _| {
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .context()
                    .selections
                    .is_empty()
            );
            assert!(
                view.editor
                    .document()
                    .unwrap()
                    .selected_vertex_positions()
                    .is_empty()
            );
            assert!(view.editor.overlay().vertices.is_empty());
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn glue_restricted_point_explains_its_parameter_on_hover_without_an_error(cx: &mut TestAppContext) {
    use gpui_kit::MouseMoveEvent;
    let (mut document, assets) = super::super::document_fixture::rectangle_document(true).unwrap();
    document
        .set_preview_parameter(&uuid::Uuid::from_u128(904).to_string(), 0.5)
        .unwrap();
    let harness = super::super::setup_with_document(cx, document, assets);
    cx.update_window(harness.window, |_, window, _| window.activate_window())
        .unwrap();
    cx.run_until_parked();
    present_canvas(&harness, cx);
    harness.view.update(cx, |view, cx| {
        for frame in view.presentation.viewport_frames.values_mut() {
            frame.error = None;
        }
        view.set_status_message("Ready", cx);
        assert!(
            view.editor.overlay().glues[0]
                .points
                .iter()
                .any(|p| p.state == zipzi_editor_core::GluePointState::Restricted)
        );
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let p = harness
            .view
            .read_with(cx, |view, _| view.editor.overlay().vertices[0].position);
        let position = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        window.dispatch_event(
            MouseMoveEvent {
                position,
                pressed_button: None,
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        harness.view.read_with(cx, |view, cx| {
            let overlay = view.editor.overlay();
            let hint = overlay
                .feedback
                .point_unavailable
                .as_deref()
                .expect("restricted Glue hover must explain its cause");
            assert!(hint.contains("Pose") && hint.contains("0.5"), "{hint}");
            assert!(view.feedback.error.is_none());
            assert_eq!(
                view.feedback.bar.read(cx).displayed_message(),
                Some((hint, false))
            );
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        });
        window.render_frame(cx);
        assert_eq!(
            window.find("hovered-object-name").label(),
            Some("Rectangle")
        );
    })
    .unwrap();
    harness.view.update(cx, |view, cx| {
        let binding = view.modeling_frame().unwrap().canvas.version.binding;
        view.editor.hover_canvas(binding, None).unwrap();
        crate::workspace::status_bar::StatusBar::sync(&view.feedback.bar, view, cx);
        assert_eq!(
            view.feedback.bar.read(cx).displayed_message(),
            Some(("Ready", false))
        );
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("hovered-object-name").is_none());
    })
    .unwrap();
}
