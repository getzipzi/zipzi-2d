use super::super::{document_fixture, setup_with_document};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, InputEvent as _, KeyDownEvent, Keystroke, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, TestAppContext, point, px,
};
use zipzi_editor_core::{
    AnimationEvaluator, PaletteProjection, SceneObjectType, ViewportInteractionKind,
};

fn present_motion(
    view: &mut crate::EditorView,
    cx: &mut gpui_kit::Context<crate::EditorView>,
    evaluator: &mut AnimationEvaluator,
) -> (
    zipzi_editor_core::AnimationViewportIdentity,
    zipzi_editor_core::ViewportTransform,
    std::sync::Arc<zipzi_core::DrawableFrame>,
) {
    view.editor.invalidate_animation_requests();
    let request = view.editor.animation_request().unwrap();
    let content = evaluator.evaluate(&request, |_, _| true).unwrap();
    let binding = view.editor.primary_viewport_binding().unwrap();
    let (viewport, transform) = view
        .editor
        .animation_viewport_request(binding, content.identity)
        .unwrap();
    view.receive_viewport_frame(
        crate::preview::Frame {
            binding: Some(binding),
            trace_id: 0,
            revision: viewport.request,
            canvas: None,
            animation: Some(crate::animation::Presentation {
                identity: content.identity,
                viewport,
                snapshot: content.snapshot,
                transform,
                geometry: content.geometry,
            }),
            stats: Default::default(),
            image: Ok(crate::preview::test_image()),
        },
        cx,
    );
    (viewport, transform, content.scene.viewport_frame)
}

#[gpui_kit::test]
fn modeling_bone_moves_refresh_preview_and_properties_without_notifying_editor(
    cx: &mut TestAppContext,
) {
    check_modeling_bone_drag(cx, false);
}

#[gpui_kit::test]
fn modeling_bone_keyform_moves_refresh_properties(cx: &mut TestAppContext) {
    check_modeling_bone_drag(cx, true);
}

fn check_modeling_bone_drag(cx: &mut TestAppContext, bind_parameter: bool) {
    use std::{cell::Cell, rc::Rc};
    use zipzi_editor_core::{
        EditorCommand, ObjectKind, ObjectRef, ParameterKeyformAction, PropertyScope, property::bone,
    };

    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    let (bone_id, initial_x, history) = h.view.update(cx, |view, cx| {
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
        let bone_id = view
            .editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()[0]
            .clone();
        view.editor
            .execute(EditorCommand::SelectObject(ObjectRef::new(
                ObjectKind::Bone,
                &bone_id,
            )))
            .unwrap();
        if bind_parameter {
            let parameter_id = view.editor.document().unwrap().parameters()[0].id.clone();
            view.editor
                .execute(EditorCommand::EditSelectedParameterKeyforms {
                    parameter_id,
                    action: ParameterKeyformAction::AddEndpointsAndMidpoint,
                })
                .unwrap();
        }
        view.requests = Some(crate::preview::RequestSender::deferred());
        view.redraw(cx);
        let document = view.editor.document().unwrap();
        let initial_x = document.skeletal_document().bone(&bone_id).unwrap().setup.x;
        (bone_id, initial_x, document.history_lengths())
    });
    super::common::present_canvas(&h, cx);
    if !bind_parameter {
        super::super::scene_creation_commands::expand_bone_section(
            &h,
            crate::properties::bone::TRANSFORM_SECTION,
            cx,
        );
    }
    let origin = cx
        .update_window(h.window, |_, window, cx| {
            let origin = h.view.read(cx).editor.overlay().bone_ring.unwrap().origin;
            window.find("canvas-body").bounds().origin + point(px(origin.x), px(origin.y))
        })
        .unwrap();
    let move_to = |offset| {
        MouseMoveEvent {
            position: origin + point(px(offset), px(0.)),
            pressed_button: Some(MouseButton::Left),
            modifiers: Default::default(),
        }
        .to_platform_input()
    };
    cx.update_window(h.window, |_, window, cx| {
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: origin,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        let capture = h
            .view
            .read(cx)
            .editor
            .current_viewport_interaction()
            .unwrap();
        window.dispatch_event(move_to(1.), cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.current_viewport_interaction(), Some(capture));
        let document = editor.document().unwrap();
        assert!(!document.has_pending_edit());
        assert_eq!(document.history_lengths(), history);
        window.dispatch_event(move_to(8.), cx);
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    let object = ObjectRef::new(ObjectKind::Bone, &bone_id);
    let scope = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().property_scope(&object)
    });
    assert_eq!(
        matches!(scope, PropertyScope::BoneKeyform { .. }),
        bind_parameter
    );
    let candidate_x = |document: &zipzi_editor_core::Document| {
        let model = document.skeletal_document();
        if let PropertyScope::BoneKeyform { binding, samples } = &scope {
            let zipzi_core::SceneTrack::Bone { keyforms, .. } =
                &model.scene_binding(binding).unwrap().track
            else {
                panic!("expected bone keyforms");
            };
            keyforms
                .iter()
                .find(|form| &form.samples == samples)
                .unwrap()
                .local
                .x
        } else {
            model.bone(&bone_id).unwrap().setup.x
        }
    };
    let mut last_x = h
        .view
        .read_with(cx, |view, _| candidate_x(view.editor.document().unwrap()));
    let notifications = Rc::new(Cell::new(0));
    let count = notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| count.set(count.get() + 1)));
    for offset in [12., 16., 20.] {
        cx.update_window(h.window, |_, window, cx| {
            window.dispatch_event(move_to(offset), cx);
            h.view.update(cx, |view, cx| {
                let request = view
                    .requests
                    .as_ref()
                    .unwrap()
                    .take_pending()
                    .expect("bone move did not request a preview");
                view.receive_viewport_frame(
                    crate::preview::Frame {
                        binding: Some(request.binding),
                        trace_id: request.trace_id,
                        revision: request.revision,
                        canvas: request.canvas,
                        animation: None,
                        stats: (0, 0, 0),
                        image: Ok(crate::preview::test_image()),
                    },
                    cx,
                );
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
            });
        })
        .unwrap();
        cx.update_window(h.window, |_, window, cx| window.draw(cx).clear(cx))
            .unwrap();
        let x = h.view.read_with(cx, |view, cx| {
            let doc = view.editor.document().unwrap();
            assert!(doc.has_pending_edit());
            let x = candidate_x(doc);
            let panel = view.dock.as_ref().unwrap().properties.read(cx);
            let displayed: f32 = panel
                .field_input(bone::X.key)
                .read(cx)
                .value()
                .parse()
                .unwrap();
            assert!(
                (displayed - x).abs() < 0.001,
                "Properties X {displayed}, candidate X {x}"
            );
            x
        });
        assert_ne!(x, last_x);
        last_x = x;
        assert_eq!(notifications.get(), 0);
    }
    cx.update_window(h.window, |_, window, cx| {
        window.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: origin + point(px(20.), px(0.)),
                modifiers: Default::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
    h.view.update(cx, |view, _| {
        let document = view.editor.document().unwrap();
        assert!(!document.has_pending_edit());
        assert_eq!(document.history_lengths().0, history.0 + 1);
        assert_eq!(candidate_x(document), last_x);
        if bind_parameter {
            assert_eq!(
                document.skeletal_document().bone(&bone_id).unwrap().setup.x,
                initial_x
            );
        }
        view.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(candidate_x(view.editor.document().unwrap()), initial_x);
    });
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
    })
    .unwrap();
}

#[gpui_kit::test]
fn modeling_chain_tool_draws_segments_and_properties_reparents_a_bone(cx: &mut TestAppContext) {
    use zipzi_editor_core::{CommandId, CommandSource, Editor, EditorCommand, ViewportPoint};
    let (document, assets) = document_fixture::cropped_alpha_document().unwrap();
    let mesh = document.layers()[0].id.clone();
    let mesh_part = document
        .skeletal_document()
        .mesh(&mesh)
        .unwrap()
        .part_id
        .clone();
    let h = setup_with_document(cx, document, assets);
    let tool_state = |editor: &Editor, id| {
        editor.command_state(editor.command_for_viewport(
            id,
            editor.primary_viewport_binding().unwrap(),
            CommandSource::Toolbar,
        ))
    };
    cx.update_window(h.window, |_, window, cx| {
        window.render_frame(cx);
        let tool = window.within("canvas-toolbar").find("draw-bone-chain");
        assert!(tool.visible());
        assert_eq!(tool.label(), Some("Create Bones"));
        assert!(window.try_find("create-bones-title").is_none());
        assert!(tool_state(&h.view.read(cx).editor, CommandId::DrawBoneChain).enabled);
    })
    .unwrap();
    h.view.update(cx, |view, cx| {
        let document = view.editor.active_id().unwrap();
        let plan = view
            .editor
            .plan_scene_object_creation_in(
                PaletteProjection::Organization,
                SceneObjectType::Part,
                "Sleeve".into(),
                &[],
            )
            .unwrap();
        let result = view
            .editor
            .execute_scene_object_creation(document, &plan)
            .unwrap();
        view.editor
            .execute(EditorCommand::SelectObject(
                result.suggested_selection[0].clone(),
            ))
            .unwrap();
        view.redraw(cx);
    });
    super::common::present_canvas(&h, cx);
    let (center, elbow, wrist, history) = cx
        .update_window(h.window, |_, window, cx| {
            window.click("tool_lasso", cx);
            window.render_frame(cx);
            window.within("canvas-toolbar").click("draw-bone-chain", cx);
            window.render_frame(cx);
            assert!(window.try_find("create-bones-title").is_none());
            let editor = &h.view.read(cx).editor;
            assert!(tool_state(editor, CommandId::DrawBoneChain).checked);
            assert!(!tool_state(editor, CommandId::SelectTool).checked);
            assert!(!tool_state(editor, CommandId::LassoTool).checked);

            window.click("tool_select", cx);
            window.render_frame(cx);
            assert!(window.try_find("create-bones-title").is_none());
            let editor = &h.view.read(cx).editor;
            assert!(!editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
            assert!(tool_state(editor, CommandId::SelectTool).checked);
            window.within("canvas-toolbar").click("draw-bone-chain", cx);
            window.render_frame(cx);
            let model = &h.view.read(cx).editor;
            assert!(model.bone_chain_active_for(model.primary_viewport_binding().unwrap()));
            let history = model.document().unwrap().history_lengths().0;
            let frame = model
                .displayed_modeling_frame(model.primary_viewport_binding().unwrap())
                .unwrap();
            let hit = frame
                .transform
                .to_viewport(zipzi_editor_core::ModelPoint { x: 128., y: 128. });
            let canvas = window.find("canvas-body").bounds();
            let hit = canvas.origin + point(px(hit.x), px(hit.y));
            let modifiers = gpui_kit::Modifiers {
                platform: cfg!(target_os = "macos"),
                control: !cfg!(target_os = "macos"),
                ..Default::default()
            };
            window.dispatch_event(
                MouseMoveEvent {
                    position: hit,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            for keys in [modifiers, Default::default(), modifiers] {
                window.dispatch_event(
                    gpui_kit::ModifiersChangedEvent {
                        modifiers: keys,
                        capslock: Default::default(),
                    }
                    .to_platform_input(),
                    cx,
                );
                let overlay = h.view.read(cx).editor.overlay();
                if keys == modifiers {
                    assert_eq!(overlay.hovered_object_label.as_deref(), Some("Rectangle"));
                    assert!(!overlay.hover_lines.is_empty());
                } else {
                    assert!(overlay.hovered_object_label.is_none());
                    assert!(overlay.hover_lines.is_empty());
                }
            }
            use crate::headless_tests::slide_number_input::{press_with_modifiers, release, slide};
            press_with_modifiers(window, hit, modifiers, cx);
            let corner = hit + point(px(12.), px(5.));
            slide(window, corner, false, cx);
            let overlay = h.view.read(cx).editor.overlay();
            assert!(overlay.marquee.is_some());
            assert!(overlay.hover_lines.is_empty());
            release(window, corner, cx);
            assert!(h.view.read(cx).editor.overlay().accent_lines.is_empty());
            press_with_modifiers(window, hit, modifiers, cx);
            release(window, hit, cx);
            assert!(!h.view.read(cx).editor.overlay().accent_lines.is_empty());
            let center = window.find("canvas-body").bounds().center();
            let elbow = center + point(px(36.), px(-19.));
            let wrist = elbow + point(px(31.), px(11.));
            (center, elbow, wrist, history)
        })
        .unwrap();
    for (start, end) in [(center, elbow), (elbow, wrist)] {
        cx.update_window(h.window, |_, window, cx| {
            use crate::headless_tests::slide_number_input::{press, release, slide};
            press(window, start, cx);
            slide(window, end, false, cx);
            release(window, end, cx);
        })
        .unwrap();
        super::common::present_canvas(&h, cx);
    }
    cx.update_window(h.window, |_, window, cx| {
        let editor = &h.view.read(cx).editor;
        let overlay = editor.overlay();
        assert_eq!(overlay.bones.len(), 2);
        let model = editor.document().unwrap().skeletal_document();
        let bone = &model.bone_order()[0];
        assert_eq!(model.scene_deformer_parent(&mesh), Some(bone.as_str()));
        assert_eq!(model.mesh(&mesh).unwrap().part_id, mesh_part);
        assert_ne!(model.bone_record(bone).unwrap().part_id.as_str(), mesh_part);
        let canvas = window.find("canvas-body").bounds().origin;
        let project = |p: gpui_kit::Point<gpui_kit::Pixels>| ViewportPoint {
            x: (p.x - canvas.x).as_f32(),
            y: (p.y - canvas.y).as_f32(),
        };
        let close = |a: ViewportPoint, b: ViewportPoint| (a.x - b.x).hypot(a.y - b.y) < 0.001;
        assert!(close(overlay.bones[0].origin, project(center)));
        assert!(close(overlay.bones[0].tip, project(elbow)));
        assert!(close(overlay.bones[1].tip, project(wrist)));
        assert_eq!(editor.document().unwrap().history_lengths().0, history + 2);
        window.press("escape", cx);
        window.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert!(!editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
        assert!(!tool_state(editor, CommandId::DrawBoneChain).checked);
        assert!(tool_state(editor, CommandId::SelectTool).checked);
        assert_eq!(editor.document().unwrap().history_lengths().0, history + 2);
    })
    .unwrap();
    let (forearm, parent, before) = h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        let model = doc.skeletal_document();
        let forearm = model.bone_order()[1].clone();
        let parent = model.bone(&forearm).unwrap().parent_id.clone().unwrap();
        let rig = model.prepared_rig().unwrap().unwrap();
        (forearm, parent, rig.setup_worlds()[1])
    });
    cx.update(|cx| cx.set_reduce_motion(true));
    let field = "property-select-parent_id";
    let root = crate::t!("properties.model_space");
    let parent_name = h.view.read_with(cx, |view, _| {
        view.editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&parent)
            .unwrap()
            .name
            .clone()
    });
    let assert_selected = |id: &str, cx: &mut TestAppContext| {
        cx.update_window(h.window, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find(field).value().unwrap().contains(id));
        })
        .unwrap();
    };
    assert_selected(&parent_name, cx);
    super::super::properties::choose_reference(&h, field, &root, cx);
    assert_selected(&root, cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(doc.history_lengths().0, history + 3);
        let model = doc.skeletal_document();
        let bone_index = model
            .bone_order()
            .iter()
            .position(|id| id == &forearm)
            .unwrap();
        assert!(model.bone(&forearm).unwrap().parent_id.is_none());
        let rig = model.prepared_rig().unwrap().unwrap();
        let after = rig.setup_worlds()[bone_index];
        for (a, b) in [
            (before.origin, after.origin),
            (before.x_axis, after.x_axis),
            (before.y_axis, after.y_axis),
        ] {
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-5);
        }
    });
    super::super::properties::choose_reference(&h, field, &parent_name, cx);
    assert_selected(&parent_name, cx);
    h.view.read_with(cx, |view, _| {
        let doc = view.editor.document().unwrap();
        assert_eq!(
            doc.skeletal_document()
                .bone(&forearm)
                .unwrap()
                .parent_id
                .as_ref(),
            Some(&parent)
        );
        assert_eq!(doc.history_lengths().0, history + 4);
    });
    h.view.update(cx, |view, cx| {
        let result = view.editor.execute(EditorCommand::Undo);
        view.complete_edit(result, cx);
    });
    cx.run_until_parked();
    assert_selected(&root, cx);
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
    })
    .unwrap();
}
