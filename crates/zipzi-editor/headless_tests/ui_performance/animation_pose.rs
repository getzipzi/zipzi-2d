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
        window.render_frame(cx);
        assert!(window.try_find("canvas-toolbar").is_none());
        assert!(window.try_find("animation-tool-options").is_none());
        let (identity, transform, _) = h.view.update(cx, |view, cx| {
            let binding = view.editor.primary_viewport_binding().unwrap();
            view.editor.reset_viewport(binding).unwrap();
            present_motion(view, cx, &mut AnimationEvaluator::default())
        });
        window.render_frame(cx);
        for (button, kind) in [
            ("btn_warp_deformers", zipzi_editor_core::ControlKind::Warp),
            (
                "btn_bone_rotation",
                zipzi_editor_core::ControlKind::Rotation,
            ),
        ] {
            assert_eq!(window.find(button).checked(), Some(true));
            window.click(button, cx);
            window.render_frame(cx);
            assert_eq!(window.find(button).checked(), Some(false));
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .animation_object_overlay(identity)
                    .deformers
                    .iter()
                    .all(|d| d.kind != kind)
            );
            window.click(button, cx);
            window.render_frame(cx);
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .animation_object_overlay(identity)
                    .deformers
                    .iter()
                    .any(|d| d.kind == kind)
            );
        }
        let history = h.view.read(cx).editor.document().unwrap().history_lengths();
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
            let cursor = window.find("canvas-body").bounds().origin
                + point(px(point_in_view.x), px(point_in_view.y));
            window.dispatch_event(
                MouseMoveEvent {
                    position: cursor,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let overlay = h.view.read(cx).editor.animation_object_overlay(identity);
            assert!(overlay.deformers.iter().any(|d| d.hovered));
            assert!(overlay.hovered_object_label.is_some());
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
        let p = transform.to_viewport(ModelPoint { x: 0., y: 128. });
        let press = window.find("canvas-body").bounds().origin + point(px(p.x), px(p.y));
        let end = press + point(px(18.), px(12.));
        use super::super::slide_number_input::{press_with_modifiers, release, slide};
        press_with_modifiers(
            window,
            press,
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        slide(window, end, true, cx);
        release(window, end, cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(
            editor.workspace_selection(),
            &[document_fixture::object(ObjectKind::Deformer, 502)]
        );
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        assert!(editor.current_viewport_interaction().is_none());
        window.click("btn_warp_deformers", cx);
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
        assert_eq!(window.find("btn_warp_deformers").checked(), Some(true));
    })
    .unwrap();
}

#[gpui_kit::test]
fn animation_bone_handles_preview_commit_and_cancel_through_viewport(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_with_document(cx, document, assets);
    h.view.update(cx, |view, _| {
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
    });
    let mut evaluator = AnimationEvaluator::default();
    let mut present = |view: &mut crate::EditorView, cx: &mut gpui_kit::Context<_>| {
        let (viewport, _, _) = present_motion(view, cx, &mut evaluator);
        view.editor.animation_object_overlay(viewport).bones[0].clone()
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
            window.render_frame(cx);
            window.click(("animation-motion", 0usize), cx);
            let mode =
                |cx: &gpui_kit::App| h.view.read(cx).editor.animation().unwrap().preview_mode;
            assert_eq!(mode(cx), zipzi_editor_core::AnimationPreviewMode::Result);
            window.render_frame(cx);
            assert!(window.try_find("canvas-toolbar").is_none());

            let bone = h.view.update(cx, &mut present);
            window.render_frame(cx);
            let canvas = window.find("canvas-body").bounds().origin;
            let origin = canvas + point(px(bone.origin.x), px(bone.origin.y));
            let shaft = origin + point(px((bone.tip.x - bone.origin.x) * 0.6), px(0.));
            // A joint click only selects. The rotation ring offers a fixed-size grip at any zoom.
            window.dispatch_event(
                MouseMoveEvent {
                    position: shaft,
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            let view = h.view.read(cx);
            let overlay = view
                .editor
                .animation_object_overlay(view.animation_frame().unwrap().state.viewport);
            assert!(overlay.bones[0].hovered);
            assert_eq!(overlay.hovered_object_label.as_deref(), Some("Forearm"));
            let before = view.editor.document().unwrap().history_lengths();
            window.dispatch_event(press(origin), cx);
            window.dispatch_event(release(origin), cx);
            assert_eq!(mode(cx), zipzi_editor_core::AnimationPreviewMode::Result);
            assert_eq!(
                h.view.read(cx).editor.document().unwrap().history_lengths(),
                before
            );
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
            assert_eq!(mode(cx), zipzi_editor_core::AnimationPreviewMode::Editing);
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
    let mut candidate = h
        .view
        .read_with(cx, |view, _| view.editor.timeline_edit().unwrap().identity);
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
            let next = view.editor.timeline_edit().unwrap().identity;
            assert_eq!(next.edit, candidate.edit);
            assert!(next.revision > candidate.revision);
            candidate = next;
            let frame = view.animation_frame().unwrap().state.viewport;
            assert_eq!(frame.content.candidate, Some(next));
            let bone = &view.editor.animation_object_overlay(frame).bones[0];
            let angle = (bone.origin.y - bone.tip.y)
                .atan2(bone.tip.x - bone.origin.x)
                .to_degrees();
            assert!((angle - expected).abs() < 0.002);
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
            let length = w.find("property-input-length").bounds();
            let rotation = w.find("property-input-rotation").bounds();
            assert_eq!(rotation.left(), length.left());
            assert_eq!(rotation.right(), length.right());
            assert!(w.find("motion-key-rotation").bounds().right() <= rotation.left());
            w.click("motion-key-rotation", cx);
            w.render_frame(cx);
            assert_eq!(
                h.view.read(cx).editor.motion_field_key_at_head(&channel),
                Some(true)
            );
            w.click("motion-key-rotation", cx);
            w.render_frame(cx);
            assert!(
                h.view
                    .read(cx)
                    .editor
                    .timeline_projection()
                    .unwrap()
                    .rows
                    .is_empty()
            );
            h.view.update(cx, |v, cx| {
                v.editor.execute(EditorCommand::Undo).unwrap();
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
fn animation_result_fields_follow_playback_and_key_buttons_toggle_after_pause(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{
        AnimationPreviewMode, EditorCommand, PanelKind, TimelineChannelId, TimelineRowId, property,
        timeline_time,
    };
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
            let expression = v
                .editor
                .document()
                .unwrap()
                .animation_catalog()
                .expressions
                .iter()
                .find(|expression| expression.name == "Add")
                .unwrap()
                .id
                .clone();
            v.editor.select_expression(doc, expression).unwrap();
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
            let field = dock
                .properties
                .read(cx)
                .field_input(property::parameter::MOTION_VALUE.key);
            let field = field.read(cx);
            let value = field.value().parse::<f32>().unwrap();
            assert_eq!(slider, shown);
            assert!((value - shown).abs() < 0.001);
            assert!(field.presentation().is_disabled());
            if playing {
                let history = v.editor.document().unwrap().history_lengths();
                assert!(v.editor.toggle_motion_key(&channel, None).is_err());
                w.click(format!("parameter-motion-key-{parameter}"), cx);
                assert_eq!(
                    h.view.read(cx).editor.document().unwrap().history_lengths(),
                    history
                );
            }
            assert!(last.is_none_or(|last| (last - shown).abs() > 0.01));
            last = Some(shown);
        }

        w.click("animation-play-pause", cx);
        w.render_frame(cx);
        assert!(!h.view.read(cx).editor.animation().unwrap().playing);
        let shown = last.unwrap();
        let row = TimelineRowId::Channel(channel.clone());
        for (seek, button) in [
            (None, "motion-key-motion_value".to_owned()),
            (Some(0.7), format!("parameter-motion-key-{parameter}")),
            (Some(0.9), format!("timeline-insert-{row:?}")),
        ] {
            if let Some(time) = seek {
                h.view.update(cx, |v, cx| {
                    v.editor.seek_timeline(document, time).unwrap();
                    v.redraw(cx);
                });
                w.render_frame(cx);
            }
            let editor = &h.view.read(cx).editor;
            let projection = editor.timeline_projection().unwrap();
            let track = &projection.channel(&channel).unwrap().tracks[0];
            let animation = editor.animation().unwrap();
            let time = timeline_time(
                f64::from(animation.edit_time),
                projection.fps,
                editor.timeline_view().unwrap().snap,
            )
            .unwrap();
            let raw = projection
                .raw_value(&channel, Some(track), f64::from(time))
                .unwrap();
            if seek.is_none() {
                assert!((shown - raw).abs() > 0.01);
            }
            let history = editor.document().unwrap().history_lengths().0;
            assert_eq!(editor.motion_field_key_at_head(&channel), Some(false));
            assert_ne!(w.find(button.clone()).disabled(), Some(true));
            w.click(button.clone(), cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(
                editor.animation().unwrap().preview_mode,
                AnimationPreviewMode::Result
            );
            assert_eq!(editor.document().unwrap().history_lengths().0, history + 1);
            assert_eq!(editor.motion_field_key_at_head(&channel), Some(true));
            let projection = editor.timeline_projection().unwrap();
            let keys = projection.tracks[track].visible_keys(f64::from(time), f64::from(time));
            assert_eq!(keys.len(), 1);
            assert!((keys[0].value - raw).abs() < 1e-5);
            assert_eq!(
                w.find(button.clone()).label(),
                Some(rust_i18n::t!("timeline.key_remove").as_ref())
            );
            w.click(button, cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(editor.motion_field_key_at_head(&channel), Some(false));
            assert_eq!(editor.document().unwrap().history_lengths().0, history + 2);
            assert_eq!(
                editor.timeline_projection().unwrap().tracks[track]
                    .keys
                    .len(),
                2
            );
        }
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        assert_eq!(
            h.view.read(cx).editor.motion_field_key_at_head(&channel),
            Some(true)
        );
    })
    .unwrap();
}
