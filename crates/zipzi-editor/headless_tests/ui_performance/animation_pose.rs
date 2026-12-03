use super::super::{document_fixture, setup_with_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, InputEvent as _, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, TestAppContext, point, px,
};
use zipzi_editor_core::{
    AnimationEvaluator, PaletteProjection, SceneObjectType, ViewportInteractionKind,
};

use super::super::canvas::common::present_motion;

#[gpui_kit::test]
fn animation_select_deformer_displays_its_readonly_properties(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ModelPoint, ObjectKind, PropertyValue, property::deformer};

    let (document, assets) = document_fixture::sample_document_with_scene_objects().unwrap();
    let h = setup_with_document(cx, document, assets);
    cx.update_window(h.window, |_, window, cx| {
        window.click("workspace-animation", cx);
        h.view.update(cx, |view, cx| {
            view.editor
                .create_timeline_motion(view.editor.active_id().unwrap())
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.click("tool_select", cx);
        let (_, transform, _) = h.view.update(cx, |view, cx| {
            let binding = view.editor.primary_viewport_binding().unwrap();
            view.editor.reset_viewport(binding).unwrap();
            present_motion(view, cx, &mut AnimationEvaluator::default())
        });
        window.render_frame(cx);
        // Hit the warp's left edge, then the rotation control just below the grid.
        for (position, id, kind, shown, hidden) in [
            (
                ModelPoint { x: 0., y: 128. },
                502,
                "warp",
                deformer::ROWS,
                deformer::ANGLE,
            ),
            (
                ModelPoint { x: 23., y: -5. },
                501,
                "rotation",
                deformer::ANGLE,
                deformer::ROWS,
            ),
        ] {
            let point_in_view = transform.to_viewport(position);
            window.click_at(
                "canvas-body",
                point(px(point_in_view.x), px(point_in_view.y)),
                cx,
            );
            window.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            let target = crate::properties::target(editor).unwrap();
            assert_eq!(
                target.object,
                document_fixture::object(ObjectKind::Deformer, id)
            );
            assert_eq!(
                target.values(editor).unwrap()[&deformer::KIND.key],
                PropertyValue::Text(kind.into())
            );
            let form = target.definition(editor);
            assert!(form.field(shown.key).unwrap().binding.readonly);
            assert!(form.field(hidden.key).is_none());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_pose_button_routes_drag_release_and_escape_through_viewport(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    let doc = h.view.update(cx, |view, _| {
        let document = view.editor.active_id().unwrap();
        let plan = view
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "Forearm".into(),
                &[],
            )
            .unwrap();
        view.editor
            .execute_scene_object_creation(document, &plan)
            .unwrap();
        document
    });
    let mut evaluator = AnimationEvaluator::default();
    let mut present = |view: &mut crate::EditorView, cx: &mut gpui_kit::Context<_>| {
        let (viewport, _, _) = present_motion(view, cx, &mut evaluator);
        view.editor.animation_pose_overlay(viewport).bones[0].clone()
    };
    let press = |position| {
        MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
            first_mouse: false,
        }
        .to_platform_input()
    };
    let move_to = |position| {
        MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        }
        .to_platform_input()
    };
    let release = |position| {
        MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Default::default(),
            click_count: 1,
        }
        .to_platform_input()
    };
    let (origin, shaft, row, history) = cx
        .update_window(h.window, |_, window, cx| {
            window.click("workspace-animation", cx);
            h.view.update(cx, |view, cx| {
                view.editor.create_timeline_motion(doc).unwrap();
                view.redraw(cx);
            });
            window.render_frame(cx);
            window.click("tool_select", cx);
            assert!(h.view.read(cx).editor.animation_pose_active());
            window.render_frame(cx);

            let bone = h.view.update(cx, &mut present);
            window.render_frame(cx);
            let canvas = window.find("canvas-body").bounds().origin;
            let origin = canvas + point(px(bone.origin.x), px(bone.origin.y));
            let shaft = origin + point(px((bone.tip.x - bone.origin.x) * 0.6), px(0.));
            // A joint click only selects. The rotation ring offers a fixed-size grip at any zoom.
            window.dispatch_event(press(origin), cx);
            window.dispatch_event(release(origin), cx);
            let from = origin + point(px(24.), px(0.));
            window.dispatch_event(press(from), cx);
            assert_eq!(
                h.view
                    .read(cx)
                    .editor
                    .current_viewport_interaction()
                    .unwrap()
                    .kind,
                ViewportInteractionKind::Pose
            );
            window.dispatch_event(move_to(origin + point(px(24.), px(-12.))), cx);
            assert!(
                h.view.read(cx).editor.timeline_edit().is_some(),
                "move: {:?}",
                h.view.read(cx).edit_error
            );
            let editor = &h.view.read(cx).editor;
            let properties = crate::properties::target(editor)
                .unwrap()
                .values(editor)
                .unwrap();
            let rotation = properties[&zipzi_editor_core::property::bone::ROTATION.key]
                .number()
                .unwrap();
            assert!((rotation - 26.565).abs() < 0.002);
            let id = editor.document().unwrap().skeletal_document().bone_order()[0].clone();
            let row = zipzi_editor_core::TimelineRowId::Channel(
                zipzi_editor_core::TimelineChannelId::Bone {
                    bone_id: id,
                    channel: zipzi_core::skeleton::BoneChannel::Rotation,
                },
            );
            let history = editor.document().unwrap().history_lengths();
            (origin, shaft, row, history)
        })
        .unwrap();
    // Finish the first key insertion and its deferred Timeline row reveal before
    // observing the value-only moves. Hold worker results for manual frame delivery.
    let (worker, _results) = crate::animation::AnimationWorker::start();
    h.view.update(cx, |view, cx| {
        view.animation_worker = Some(worker);
        present(view, cx);
    });
    cx.update_window(h.window, |_, window, cx| window.render_frame(cx))
        .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| window.draw(cx).clear(cx))
        .unwrap();
    let status_renders = h
        .view
        .read_with(cx, |view, cx| view.status_bar.read(cx).renders());
    for (dx, dy) in [(24_f32, -24_f32), (12., -24.), (8., -24.)] {
        cx.update_window(h.window, |_, window, cx| {
            window.dispatch_event(move_to(origin + point(px(dx), px(dy))), cx);
            h.view.update(cx, &mut present);
        })
        .unwrap();
        cx.update_window(h.window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        h.view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let expected = (-dy).atan2(dx).to_degrees();
            let timeline: f32 = dock
                .timeline
                .read(cx)
                .row_value_text(&row, cx)
                .parse()
                .unwrap();
            let properties: f32 = dock
                .properties
                .read(cx)
                .field_input(zipzi_editor_core::property::bone::ROTATION.key)
                .read(cx)
                .value()
                .parse()
                .unwrap();
            assert!(
                (timeline - expected).abs() < 0.002,
                "Timeline rotation {timeline}, expected {expected}"
            );
            assert!(
                (properties - expected).abs() < 0.002,
                "Properties rotation {properties}, expected {expected}"
            );
            assert_eq!(view.status_bar.read(cx).renders(), status_renders);
            assert_eq!(view.editor.document().unwrap().history_lengths(), history);
        });
    }
    cx.update_window(h.window, |_, window, cx| {
        window.dispatch_event(release(origin + point(px(0.), px(-24.))), cx);
        assert!(h.view.read(cx).editor.timeline_edit().is_none());
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .history_lengths()
                .0,
            history.0 + 1
        );
        let history = h.view.read(cx).editor.document().unwrap().history_lengths();
        let updated = h.view.update(cx, &mut present);
        assert!((updated.tip.x - updated.origin.x).abs() < 0.001);
        assert!(updated.tip.y < updated.origin.y);
        window.render_frame(cx);

        window.dispatch_event(press(origin + point(px(0.), px(-24.))), cx);
        window.dispatch_event(move_to(shaft), cx);
        assert!(
            h.view.read(cx).editor.timeline_edit().is_some(),
            "move: {:?}",
            h.view.read(cx).edit_error
        );
        window.dispatch_event(
            KeyDownEvent {
                keystroke: Keystroke::parse("escape").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }
            .to_platform_input(),
            cx,
        );
        window.dispatch_event(release(shaft), cx);
        let editor = &h.view.read(cx).editor;
        assert!(editor.timeline_edit().is_none());
        assert!(editor.current_viewport_interaction().is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap();
            assert_eq!(
                v.editor.document().unwrap().history_lengths().0 + 1,
                history.0
            );
            assert!(
                !v.editor
                    .timeline_projection()
                    .unwrap()
                    .rows
                    .iter()
                    .any(|r| r.id == row)
            );
            v.redraw(cx);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_select_picks_the_presented_mesh_and_writes_deform(cx: &mut TestAppContext) {
    exercise_animation_mesh(cx, MeshFixture::Single);
}

#[gpui_kit::test]
fn animation_select_chooses_one_weighted_influence(cx: &mut TestAppContext) {
    exercise_animation_mesh(cx, MeshFixture::Skinned);
}

#[gpui_kit::test]
fn animation_lasso_brush_and_vertex_selection_share_one_motion_edit(cx: &mut TestAppContext) {
    exercise_animation_mesh(cx, MeshFixture::Multiple);
}

enum MeshFixture {
    Single,
    Skinned,
    Multiple,
}

fn exercise_animation_mesh(cx: &mut TestAppContext, fixture: MeshFixture) {
    let weighted = matches!(fixture, MeshFixture::Skinned);
    let multiple = matches!(fixture, MeshFixture::Multiple);
    use zipzi_editor_core::{AnimationCanvasTool, ModelPoint, TimelineChannelId};
    let (document, assets) = document_fixture::cropped_alpha_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    if weighted {
        h.view.update(cx, |view, _| {
            use zipzi_core::skeleton::{
                Bone, BoneInfluence, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
            };
            let document = view.editor.document().unwrap();
            let state = document.skeletal_document();
            let mesh = state.mesh(&state.mesh_order()[0]).unwrap();
            let host = view.editor.runtime_host();
            let session = document.runtime_session_id();
            let client = host.write().register_client().unwrap();
            document_fixture::publish_host(
                &host,
                client,
                session,
                "Two cuff influences",
                |commands| {
                    let mut bones = Vec::new();
                    for name in ["Upper arm", "Forearm"] {
                        let id = uuid::Uuid::new_v4().to_string();
                        commands.create_bone(
                            mesh.part_id.clone().into(),
                            Bone {
                                id: id.clone(),
                                name: name.into(),
                                parent_id: None,
                                length: 12.,
                                inherit: Default::default(),
                                setup: Default::default(),
                            },
                        )?;
                        bones.push(id);
                    }
                    commands.set_mesh_skinning(
                        &mesh.id,
                        Some(MeshSkinning {
                            vertices: mesh
                                .vertex_ids
                                .iter()
                                .zip(&mesh.base_positions)
                                .map(|(&vertex_id, &local)| MeshSkinVertex {
                                    vertex_id,
                                    influences: bones
                                        .iter()
                                        .enumerate()
                                        .map(|(i, bone_id)| MeshSkinInfluence {
                                            id: i as u32,
                                            bind: BoneInfluence {
                                                bone_id: bone_id.clone(),
                                                local,
                                                weight: 0.5,
                                            },
                                        })
                                        .collect(),
                                })
                                .collect(),
                        }),
                    )
                },
            )
            .unwrap();
            view.editor.sync_runtime().unwrap();
        });
    }
    cx.update_window(h.window, |_, window, cx| {
        window.click("workspace-animation", cx);
        h.view.update(cx, |view, cx| {
            view.editor
                .create_timeline_motion(view.editor.active_id().unwrap())
                .unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.click("tool_select", cx);
        assert_eq!(
            h.view.read(cx).editor.animation_canvas_tool(),
            AnimationCanvasTool::Select
        );
        let mut evaluator = AnimationEvaluator::default();
        let (identity, transform, frame) = h
            .view
            .update(cx, |view, cx| present_motion(view, cx, &mut evaluator));
        window.render_frame(cx);
        let canvas = window.find("canvas-body").bounds().origin;
        let target = &frame.drawables[0];
        let [a, b, c, ..] = target.positions.as_slice() else {
            panic!("missing fixture mesh")
        };
        let inside = transform.to_viewport(ModelPoint {
            x: (a.x + b.x + c.x) / 3.,
            y: (a.y + b.y + c.y) / 3.,
        });
        let press = |position| {
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input()
        };
        let release = |position| {
            MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input()
        };
        let select = canvas + point(px(inside.x), px(inside.y));
        window.dispatch_event(press(select), cx);
        window.dispatch_event(release(select), cx);
        let overlay = h.view.read(cx).editor.animation_pose_overlay(identity);
        let original_vertices = overlay.vertices.clone();
        let grip = overlay.vertices[0].position;
        let from = canvas + point(px(grip.x), px(grip.y));
        let to = from + point(px(9.), px(-7.));
        window.render_frame(cx);
        if multiple {
            exercise_selection_tools(
                &h,
                window,
                cx,
                &mut evaluator,
                &target.id,
                &original_vertices,
            );
        }
        if weighted {
            window.dispatch_event(press(from), cx);
            window.dispatch_event(release(from), cx);
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .current_viewport_interaction()
                    .is_none()
            );
            window.render_frame(cx);
            window.click("animation-mesh-influence", cx);
            window.press("down", cx);
            window.press("enter", cx);
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .animation_mesh_influences()
                    .iter()
                    .any(|i| i.selected)
            );
            window.render_frame(cx);
            assert!(window.try_find("pose-handle-label").is_some());
        }
        window.dispatch_event(press(from), cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .current_viewport_interaction()
                .map(|t| t.kind),
            Some(ViewportInteractionKind::Pose),
            "press: {:?}",
            h.view.read(cx).edit_error
        );
        window.dispatch_event(
            MouseMoveEvent {
                position: from + point(px(4.), px(-3.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert!(
            h.view.read(cx).editor.timeline_edit().is_some(),
            "move: {:?}",
            h.view.read(cx).edit_error
        );
        let editor = &h.view.read(cx).editor;
        let properties = crate::properties::target(editor)
            .unwrap()
            .values(editor)
            .unwrap();
        let x = properties[&crate::properties::timeline::MESH_X.key]
            .number()
            .unwrap();
        let expected = if weighted {
            8. / f64::from(transform.scale)
        } else {
            f64::from(a.x) + 4. / f64::from(transform.scale)
        };
        assert!((x - expected).abs() < 0.001);
        let rows = h
            .view
            .read(cx)
            .editor
            .timeline_projection()
            .unwrap()
            .rows
            .clone();
        for (dx, dy) in [(6., -4.), (8., -6.)] {
            window.dispatch_event(
                MouseMoveEvent {
                    position: from + point(px(dx), px(dy)),
                    pressed_button: Some(MouseButton::Left),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            let (id, _, _) = h
                .view
                .update(cx, |v, cx| present_motion(v, cx, &mut evaluator));
            let editor = &h.view.read(cx).editor;
            assert!(std::sync::Arc::ptr_eq(
                &rows,
                &editor.timeline_projection().unwrap().rows
            ));
            let vertices = editor.animation_pose_overlay(id).vertices;
            if multiple {
                for (start, moved) in original_vertices.iter().zip(&vertices) {
                    assert!(moved.selected);
                    assert!(
                        (moved.position.x - start.position.x - dx)
                            .hypot(moved.position.y - start.position.y - dy)
                            < 0.001
                    );
                }
            }
            let shown = vertices[0].position;
            assert!((shown.x - grip.x - dx).hypot(shown.y - grip.y - dy) < 0.001);
        }
        window.dispatch_event(release(to), cx);
        assert!(h.view.read(cx).editor.timeline_edit().is_none());
        let projection = h.view.read(cx).editor.timeline_projection().unwrap();
        let id = &projection
            .channel(&TimelineChannelId::MeshDeform(target.id.clone()))
            .unwrap()
            .tracks[0];
        assert_eq!(projection.tracks[id].keys.len(), 1);
        let (identity, _, _) = h
            .view
            .update(cx, |view, cx| present_motion(view, cx, &mut evaluator));
        let moved = h
            .view
            .read(cx)
            .editor
            .animation_pose_overlay(identity)
            .vertices[0]
            .position;
        assert!((moved.x - grip.x - 9.).hypot(moved.y - grip.y + 7.) < 0.001);
        let history = h.view.read(cx).editor.document().unwrap().history_lengths();
        window.render_frame(cx);
        window.dispatch_event(press(to), cx);
        window.dispatch_event(
            MouseMoveEvent {
                position: from,
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert!(
            h.view.read(cx).editor.timeline_edit().is_some(),
            "move: {:?}",
            h.view.read(cx).edit_error
        );
        window.press("escape", cx);
        window.dispatch_event(release(from), cx);
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            history
        );
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap();
            v.redraw(cx);
        });
        assert!(
            h.view
                .read(cx)
                .editor
                .timeline_projection()
                .unwrap()
                .rows
                .is_empty()
        );
    })
    .unwrap();
    if weighted {
        check_animation_weight_multiedit(&h, cx);
        check_selected_bone_fields(&h, cx);
    }
    if multiple {
        check_selected_vertex_fields(&h, cx);
    }
}

fn exercise_selection_tools(
    h: &super::super::Harness,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
    evaluator: &mut AnimationEvaluator,
    mesh: &str,
    vertices: &[zipzi_editor_core::OverlayVertex],
) {
    use super::super::slide_number_input::{press, release};
    use zipzi_editor_core::AnimationCanvasTool;
    let canvas = window.find("canvas-body").bounds().origin;
    let grip = vertices[0].position;
    let from = canvas + point(px(grip.x), px(grip.y));
    let motion = |position| {
        MouseMoveEvent {
            position,
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        }
        .to_platform_input()
    };
    let x_min = vertices
        .iter()
        .map(|v| v.position.x)
        .reduce(f32::min)
        .unwrap()
        - 3.;
    let x_max = vertices
        .iter()
        .map(|v| v.position.x)
        .reduce(f32::max)
        .unwrap()
        + 3.;
    let y_min = vertices
        .iter()
        .map(|v| v.position.y)
        .reduce(f32::min)
        .unwrap()
        - 3.;
    let y_max = vertices
        .iter()
        .map(|v| v.position.y)
        .reduce(f32::max)
        .unwrap()
        + 3.;
    let corner = |x, y| canvas + point(px(x), px(y));
    let history = h.view.read(cx).editor.document().unwrap().history_lengths();
    assert!(window.try_find("tool_manual_mesh").is_none());
    window.click("tool_brush_select", cx);
    h.view.update(cx, |v, cx| present_motion(v, cx, evaluator));
    window.render_frame(cx);
    let next = vertices[1].position;
    let next = canvas + point(px(next.x), px(next.y));
    press(window, from, cx);
    window.dispatch_event(motion(next), cx);
    release(window, next, cx);
    let weights = h
        .view
        .read(cx)
        .editor
        .animation_vertex_selection(mesh)
        .unwrap()
        .clone();
    assert!(weights.len() >= 2 && weights.values().any(|w| *w < 1.));
    window.render_frame(cx);
    let modifiers = gpui_kit::Modifiers {
        platform: cfg!(target_os = "macos"),
        control: !cfg!(target_os = "macos"),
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
    let mut previous_rows = None;
    for dx in [5., 12.] {
        window.dispatch_event(motion(from + point(px(dx), px(0.))), cx);
        let (id, _, _) = h.view.update(cx, |v, cx| present_motion(v, cx, evaluator));
        let ed = &h.view.read(cx).editor;
        let rows = ed.timeline_projection().unwrap().rows.clone();
        if let Some(previous) = previous_rows.replace(rows.clone()) {
            assert!(std::sync::Arc::ptr_eq(&previous, &rows));
        }
        let moved = ed.animation_pose_overlay(id);
        for (start, end) in vertices.iter().zip(moved.vertices) {
            let expected = dx * weights.get(&start.id).copied().unwrap_or_default();
            assert!((end.position.x - start.position.x - expected).abs() < 0.001);
        }
    }
    window.press("escape", cx);
    release(window, from, cx);
    assert_eq!(
        h.view.read(cx).editor.document().unwrap().history_lengths(),
        history
    );
    assert!(h.view.read(cx).editor.timeline_edit().is_none());
    window.render_frame(cx);
    window.click("tool_lasso", cx);
    let (id, _, _) = h.view.update(cx, |v, cx| present_motion(v, cx, evaluator));
    window.render_frame(cx);
    press(window, corner(x_min, y_min), cx);
    for (x, y) in [(x_max, y_min), (x_max, y_max), (x_min, y_max)] {
        window.dispatch_event(motion(corner(x, y)), cx);
    }
    let preview = h.view.read(cx).editor.animation_pose_overlay(id);
    assert!(preview.lasso.len() >= 4);
    assert!(preview.vertices.iter().all(|v| v.selected));
    release(window, corner(x_min, y_min), cx);
    let count = vertices.len();
    assert!(count >= 2);
    assert_eq!(
        h.view
            .read(cx)
            .editor
            .animation_vertex_selection(mesh)
            .unwrap()
            .len(),
        count
    );

    window.click("tool_brush_select", cx);
    let (id, _, _) = h.view.update(cx, |v, cx| present_motion(v, cx, evaluator));
    window.render_frame(cx);
    press(window, from, cx);
    window.dispatch_event(motion(from + point(px(2.), px(1.))), cx);
    let painted = h.view.read(cx).editor.animation_pose_overlay(id);
    assert!(painted.selection_brush.is_some());
    assert!(painted.vertices.iter().filter(|v| v.selected).count() < count);
    window.press("escape", cx);
    release(window, from, cx);
    assert_eq!(
        h.view
            .read(cx)
            .editor
            .animation_vertex_selection(mesh)
            .unwrap()
            .len(),
        count
    );
    window.click("tool_bone_weights", cx);
    window.render_frame(cx);
    window.click("tool_select", cx);
    let (latest, _, _) = h.view.update(cx, |v, cx| present_motion(v, cx, evaluator));
    window.render_frame(cx);
    let ed = &h.view.read(cx).editor;
    assert_eq!(ed.animation_canvas_tool(), AnimationCanvasTool::Select);
    assert_eq!(ed.animation_pose_overlay(latest).vertices[0].position, grip);
    assert_eq!(window.find("canvas-body").bounds().origin, canvas);
    assert_eq!(
        h.view
            .read(cx)
            .editor
            .animation_vertex_selection(mesh)
            .unwrap()
            .len(),
        count
    );
    assert_eq!(
        h.view.read(cx).editor.document().unwrap().history_lengths(),
        history
    );
}

fn check_selected_bone_fields(h: &super::super::Harness, cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, property::bone::ROTATION};
    let bones = h.view.update(cx, |v, cx| {
        let model = v.editor.document().unwrap().skeletal_document();
        let bones: Vec<_> = model
            .bone_order()
            .iter()
            .map(|id| ObjectRef::new(ObjectKind::Bone, id))
            .collect();
        assert_eq!(bones.len(), 2);
        v.editor
            .select_workspace_objects(v.editor.active_id().unwrap(), bones.clone())
            .unwrap();
        v.redraw(cx);
        bones
    });
    super::super::properties::show(h, "property-input-rotation", cx);
    cx.update_window(h.window, |_, window, cx| {
        let before = h.view.read(cx).editor.document().unwrap().history_lengths();
        window.click("property-input-rotation", cx);
        super::super::properties::select_all(window, cx);
        window.input("27", cx);
        window.press("enter", cx);
        let ed = &h.view.read(cx).editor;
        for bone in &bones {
            let channel = ed.motion_field_channel(bone, ROTATION.key).unwrap();
            assert_eq!(ed.motion_field_value(&channel), Some(27.));
        }
        assert_eq!(ed.document().unwrap().history_lengths().0, before.0 + 1);
        h.view.update(cx, |v, _| {
            v.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap()
        });
        assert!(
            h.view
                .read(cx)
                .editor
                .timeline_projection()
                .unwrap()
                .rows
                .is_empty()
        );
    })
    .unwrap();
}

fn check_selected_vertex_fields(h: &super::super::Harness, cx: &mut TestAppContext) {
    super::super::properties::show(h, "property-input-mesh_local_x", cx);
    cx.update_window(h.window, |_, window, cx| {
        let mesh = h
            .view
            .read(cx)
            .editor
            .animation_pose_selection()
            .unwrap()
            .id
            .clone();
        let editor = &h.view.read(cx).editor;
        let previous: Vec<_> = editor
            .animation_vertex_selection(&mesh)
            .unwrap()
            .keys()
            .map(|&id| {
                (
                    id,
                    editor.mesh_deform_position(&mesh, id, None, 0.).unwrap(),
                )
            })
            .collect();
        let before = editor.document().unwrap().history_lengths();
        window.click("property-input-mesh_local_x", cx);
        super::super::properties::select_all(window, cx);
        window.input("103", cx);
        window.press("enter", cx);
        let editor = &h.view.read(cx).editor;
        for (id, start) in &previous {
            let pos = editor.mesh_deform_position(&mesh, *id, None, 0.).unwrap();
            assert_eq!((pos.x, pos.y), (103., start.y));
        }
        assert_eq!(editor.document().unwrap().history_lengths().0, before.0 + 1);
        h.view.update(cx, |view, _| {
            view.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap()
        });
        let editor = &h.view.read(cx).editor;
        for (id, start) in previous {
            assert_eq!(
                editor.mesh_deform_position(&mesh, id, None, 0.).unwrap(),
                start
            );
        }
    })
    .unwrap();
}

fn check_animation_weight_multiedit(h: &super::super::Harness, cx: &mut TestAppContext) {
    let mut evaluator = AnimationEvaluator::default();
    cx.update_window(h.window, |_, w, cx| {
        let (id, _, _) = h
            .view
            .update(cx, |v, cx| present_motion(v, cx, &mut evaluator));
        w.render_frame(cx);
        let vertices = h.view.read(cx).editor.animation_pose_overlay(id).vertices;
        let p = vertices.iter().find(|v| !v.selected).unwrap().position;
        let position = w.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        let modifiers = gpui_kit::Modifiers {
            shift: true,
            ..Default::default()
        };
        w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        w.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position,
                modifiers,
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        w.render_frame(cx);
        w.click("tool_bone_weights", cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .animation_weight_controls()
                .unwrap()
                .selected,
            2
        );
    })
    .unwrap();
    super::super::properties::show(h, "property-input-vertex_weight", cx);
    cx.update_window(h.window, |_, w, cx| {
        let ed = &h.view.read(cx).editor;
        let mesh = ed.animation_pose_selection().unwrap().clone();
        let zipzi_editor_core::PropertyScope::WeightSelection { bone, vertices } =
            ed.animation_weight_scope(&mesh).unwrap()
        else {
            panic!("missing weight selection")
        };
        let before = ed.document().unwrap().history_lengths();
        w.click("property-input-vertex_weight", cx);
        super::super::properties::select_all(w, cx);
        w.input("65", cx);
        w.press("enter", cx);
        let ed = &h.view.read(cx).editor;
        let model = ed.document().unwrap().skeletal_document();
        let skin = model.mesh(&mesh.id).unwrap().skinning.as_ref().unwrap();
        for v in &skin.vertices {
            let weight = v
                .influences
                .iter()
                .find(|i| i.bind.bone_id == bone)
                .unwrap()
                .bind
                .weight;
            let expected = if vertices.contains(&v.vertex_id) {
                0.65
            } else {
                0.5
            };
            assert!((weight - expected).abs() < 1e-5);
        }
        assert_eq!(ed.document().unwrap().history_lengths().0, before.0 + 1);
        assert!(ed.timeline_projection().unwrap().rows.is_empty());
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(zipzi_editor_core::EditorCommand::Undo)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("tool_select", cx);
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_tree_diamonds_timeline_keys_and_summary_share_stable_targets(cx: &mut TestAppContext) {
    use super::super::slide_number_input::{press, release, slide};
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_editor_core::{
        EditorCommand, ObjectKind, PanelKind, TimelineChannelId, TimelineRowId,
    };
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    let bone = h.view.update(cx, |v, _| {
        let id = v.editor.active_id().unwrap();
        let plan = v
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Bone,
                "Forearm".into(),
                &[],
            )
            .unwrap();
        v.editor.execute_scene_object_creation(id, &plan).unwrap();
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()[0]
            .clone()
    });
    let channel = TimelineChannelId::Bone {
        bone_id: bone.clone(),
        channel: BoneChannel::Rotation,
    };
    let row = TimelineRowId::Channel(channel.clone());
    let bone_label = format!("bone-label-{bone}");
    let doc = cx
        .update_window(h.window, |_, w, cx| {
            w.click("workspace-animation", cx);
            let doc = h.view.update(cx, |v, cx| {
                let doc = v.editor.active_id().unwrap();
                v.editor.create_timeline_motion(doc).unwrap();
                v.dock
                    .as_ref()
                    .unwrap()
                    .show(PanelKind::BoneTree, None, w, cx);
                v.redraw(cx);
                doc
            });
            w.render_frame(cx);
            w.click(bone_label.clone(), cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.workspace_selection()[0].kind, ObjectKind::Bone);
            assert!(editor.timeline_projection().unwrap().rows.is_empty());
            // Hide the Timeline before the first key. The model stays addressable by object and field.
            h.view.update(cx, |v, cx| {
                v.dock
                    .as_ref()
                    .unwrap()
                    .toggle(PanelKind::AnimationTimeline, w, cx);
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.click("motion-key-rotation", cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                assert_eq!(v.editor.timeline_projection().unwrap().rows.len(), 2);
                v.dock
                    .as_ref()
                    .unwrap()
                    .show(PanelKind::AnimationTimeline, None, w, cx);
                v.editor.seek_timeline(doc, 0.4).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            doc
        })
        .unwrap();
    cx.run_until_parked();
    super::super::properties::show(&h, "motion-key-rotation", cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("motion-key-rotation", cx);
        w.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, _w, cx| {
        let v = h.view.read(cx);
        let p = v.editor.timeline_projection().unwrap();
        assert_eq!(
            p.tracks[&p.channel(&channel).unwrap().tracks[0]].keys.len(),
            2,
            "{:?}",
            v.edit_error
        );
    })
    .unwrap();
    super::super::properties::show(&h, "motion-key-x", cx);
    cx.update_window(h.window, |_, w, cx| {
        w.click("motion-key-x", cx);
        w.render_frame(cx);
        let timeline = h.view.read(cx).dock.as_ref().unwrap().timeline.clone();
        let key = {
            let p = h.view.read(cx).editor.timeline_projection().unwrap();
            let id = &p.channel(&channel).unwrap().tracks[0];
            p.tracks[id].keys[1].reference.clone()
        };
        h.view.update(cx, |v, cx| {
            v.editor.seek_timeline(doc, 0.).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(format!("timeline-label-{row:?}"), cx);
        assert_eq!(h.view.read(cx).editor.animation().unwrap().edit_time, 0.);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .animation()
                .unwrap()
                .inspected_field
                .as_ref(),
            Some(&channel)
        );
        w.render_frame(cx);
        let pos = timeline.read(cx).key_position(&key).unwrap();
        press(w, pos, cx);
        release(w, pos, cx);
        assert!((h.view.read(cx).editor.animation().unwrap().edit_time - 0.4).abs() < 1e-5);
        assert!(
            h.view
                .read(cx)
                .editor
                .timeline_view()
                .unwrap()
                .keys
                .contains(&key)
        );
        h.view.update(cx, |v, cx| {
            v.editor.seek_timeline(doc, 0.).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let target = crate::properties::target(&h.view.read(cx).editor).unwrap();
        assert!(
            target
                .title(&h.view.read(cx).editor)
                .unwrap()
                .0
                .contains("12")
        );
        let obj = TimelineRowId::Object(channel.object().unwrap());
        let summary = point(
            pos.x,
            w.find(format!("timeline-label-{obj:?}"))
                .bounds()
                .center()
                .y,
        );
        press(w, summary, cx);
        release(w, summary, cx);
        assert_eq!(
            h.view.read(cx).editor.timeline_view().unwrap().keys.len(),
            2
        );
        w.click(bone_label.clone(), cx);
        w.press("delete", cx);
        w.render_frame(cx);
        assert_eq!(
            h.view.read(cx).editor.timeline_view().unwrap().keys.len(),
            2
        );
        let dest = summary + point(px(24.), px(0.));
        press(w, summary, cx);
        slide(w, dest, false, cx);
        release(w, dest, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.animation().unwrap().edit_time, 0.);
        assert!(
            editor
                .timeline_projection()
                .unwrap()
                .key(&key)
                .unwrap()
                .time
                > 0.4 + 1e-4
        );
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        assert!(
            (h.view
                .read(cx)
                .editor
                .timeline_projection()
                .unwrap()
                .key(&key)
                .unwrap()
                .time
                - 0.4)
                .abs()
                < 1e-5
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_result_fields_follow_the_presented_frame_through_seek_and_playback(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{AnimationPreviewMode, PanelKind, TimelineChannelId, property};
    let (doc, assets) = document_fixture::animation_document().unwrap();
    let parameter = doc.parameters()[0].id.clone();
    let channel = TimelineChannelId::Parameter(parameter.clone());
    let h = setup_with_document(cx, doc, assets);
    let mut evaluator = AnimationEvaluator::default();
    cx.update_window(h.window, |_, w, cx| {
        w.click("workspace-animation", cx);
        w.click(("animation-motion", 0usize), cx);
        let document = h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(doc, AnimationPreviewMode::Result)
                .unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Parameters, None, w, cx);
            v.redraw(cx);
            doc
        });
        w.click(format!("parameter-name-{parameter}"), cx);
        let mut last = None;
        for (time, playing) in [(0.4, false), (0.8, false), (1.2, true)] {
            h.view.update(cx, |v, cx| {
                if playing {
                    v.editor.toggle_animation().unwrap();
                    v.editor.advance_animation_clock(time);
                } else {
                    v.editor.seek_timeline(document, time).unwrap();
                }
                if let Some(last) = last {
                    assert_eq!(v.editor.motion_field_value(&channel), Some(last));
                }
                present_motion(v, cx, &mut evaluator);
            });
            w.render_frame(cx);
            let v = h.view.read(cx);
            let shown = v.displayed_animation().unwrap().parameters[&parameter];
            let dock = v.dock.as_ref().unwrap();
            let slider = dock
                .parameters
                .read(cx)
                .parameter_display_in_test(&parameter, cx)
                .0;
            let value = dock
                .properties
                .read(cx)
                .field_input(property::parameter::MOTION_VALUE.key)
                .read(cx)
                .value()
                .parse::<f32>()
                .unwrap();
            assert_eq!(slider, shown);
            assert!((value - shown).abs() < 0.001);
            let history = v.editor.document().unwrap().history_lengths();
            assert!(v.editor.motion_field_command(&channel, None).is_err());
            w.click(format!("parameter-motion-key-{parameter}"), cx);
            assert_eq!(
                h.view.read(cx).editor.document().unwrap().history_lengths(),
                history
            );
            assert!(last.is_none_or(|last| (last - shown).abs() > 0.01));
            last = Some(shown);
        }
    })
    .unwrap();
}
