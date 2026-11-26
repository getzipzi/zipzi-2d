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
    cx.update_window(h.window, |_, window, cx| {
        window.click("workspace-animation", cx);
        h.view.update(cx, |view, cx| {
            view.editor.create_timeline_motion(doc).unwrap();
            view.redraw(cx);
        });
        window.render_frame(cx);
        window.click("animation-pose-tool", cx);
        assert!(h.view.read(cx).editor.animation_pose_active());
        window.render_frame(cx);

        let mut evaluator = AnimationEvaluator::default();
        let mut present = |view: &mut crate::EditorView, cx: &mut gpui_kit::Context<_>| {
            let (viewport, _, _) = present_motion(view, cx, &mut evaluator);
            view.editor.animation_pose_overlay(viewport).bones[0].clone()
        };
        let bone = h.view.update(cx, &mut present);
        window.render_frame(cx);
        let canvas = window.find("canvas-body").bounds().origin;
        let origin = canvas + point(px(bone.origin.x), px(bone.origin.y));
        let shaft = origin + point(px((bone.tip.x - bone.origin.x) * 0.6), px(0.));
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
        window.dispatch_event(release(origin + point(px(0.), px(-24.))), cx);
        assert!(h.view.read(cx).editor.timeline_edit().is_none());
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
fn modeling_chain_tool_previews_and_commits_each_canvas_segment(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditorCommand, ViewportPoint};
    let (document, assets) = document_fixture::rectangle_document(false).unwrap();
    let h = setup_with_document(cx, document, assets);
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
            window.click("draw-bone-chain", cx);
            window.render_frame(cx);
            let model = &h.view.read(cx).editor;
            assert!(model.bone_chain_active_for(model.primary_viewport_binding().unwrap()));
            let history = model.document().unwrap().history_lengths().0;
            let center = window.find("canvas-body").bounds().center();
            let elbow = center + point(px(36.), px(-19.));
            let wrist = elbow + point(px(31.), px(11.));
            for input in [
                MouseDownEvent {
                    button: MouseButton::Left,
                    position: center,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                MouseUpEvent {
                    button: MouseButton::Left,
                    position: center,
                    modifiers: Default::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                MouseMoveEvent {
                    position: elbow,
                    pressed_button: None,
                    modifiers: Default::default(),
                }
                .to_platform_input(),
            ] {
                window.dispatch_event(input, cx);
            }
            assert!(!h.view.read(cx).editor.overlay().gizmo_lines.is_empty());
            (center, elbow, wrist, history)
        })
        .unwrap();
    for position in [elbow, wrist] {
        cx.update_window(h.window, |_, window, cx| {
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Left,
                    position,
                    modifiers: Default::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
        })
        .unwrap();
        super::common::present_canvas(&h, cx);
    }
    cx.update_window(h.window, |_, window, cx| {
        let editor = &h.view.read(cx).editor;
        let overlay = editor.overlay();
        assert_eq!(overlay.bones.len(), 2);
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
        let editor = &h.view.read(cx).editor;
        assert!(!editor.bone_chain_active_for(editor.primary_viewport_binding().unwrap()));
        assert_eq!(editor.document().unwrap().history_lengths().0, history + 2);
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_vertices_tool_picks_the_presented_mesh_and_writes_deform(cx: &mut TestAppContext) {
    use zipzi_editor_core::{AnimationCanvasTool, ModelPoint, TimelineChannelId};
    let (document, assets) = document_fixture::cropped_alpha_document().unwrap();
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
