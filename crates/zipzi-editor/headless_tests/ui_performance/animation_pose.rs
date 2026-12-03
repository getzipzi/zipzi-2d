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
            window.click("animation-pose-tool", cx);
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
            assert!(h.view.read(cx).editor.timeline_edit().is_some());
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
        assert!(h.view.read(cx).editor.timeline_edit().is_some());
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
fn animation_vertices_tool_picks_the_presented_mesh_and_writes_deform(cx: &mut TestAppContext) {
    animation_vertices_with_optional_weights(cx, false);
}

#[gpui_kit::test]
fn animation_vertices_tool_chooses_one_weighted_influence(cx: &mut TestAppContext) {
    animation_vertices_with_optional_weights(cx, true);
}

fn animation_vertices_with_optional_weights(cx: &mut TestAppContext, weighted: bool) {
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
        window.click("animation-vertices-tool", cx);
        assert_eq!(
            h.view.read(cx).editor.animation_canvas_tool(),
            AnimationCanvasTool::Vertices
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
        let grip = overlay.vertices[0].position;
        let from = canvas + point(px(grip.x), px(grip.y));
        let to = from + point(px(9.), px(-7.));
        window.render_frame(cx);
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
        window.dispatch_event(
            MouseMoveEvent {
                position: from + point(px(4.), px(-3.)),
                pressed_button: Some(MouseButton::Left),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert!(h.view.read(cx).editor.timeline_edit().is_some());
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
            let shown = editor.animation_pose_overlay(id).vertices[0].position;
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
        assert!(h.view.read(cx).editor.timeline_edit().is_some());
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
