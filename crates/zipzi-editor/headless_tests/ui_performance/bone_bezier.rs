use super::super::{
    Harness, setup_with_document,
    slide_number_input::{press, release, slide},
    timeline::tool,
};
use gpui_kit::{AppContext as _, TestAppContext, point, px, test::TestWindowExt};
use std::{cell::Cell, rc::Rc, sync::Arc};
use zipzi_core::skeleton::BoneChannel;
use zipzi_editor_core::{
    AnimationEvaluator, CommandId, Document, ObjectKind, TimelineCandidateIdentity,
    TimelineChannelId, property::PropertyKey,
};

fn present_requested_frame(
    h: &Harness,
    cx: &mut TestAppContext,
    evaluator: &mut AnimationEvaluator,
    candidate: Option<TimelineCandidateIdentity>,
) {
    cx.run_until_parked();
    h.view.update(cx, |view, cx| {
        let (request, trace_id) = view
            .presentation
            .animation_worker
            .as_ref()
            .unwrap()
            .take_pending()
            .expect("the input must enqueue an animation evaluation");
        assert_eq!(request.identity.candidate, candidate);
        view.receive_animation_result(
            crate::animation::ResultFrame {
                trace_id,
                identity: request.identity,
                result: evaluator.evaluate(&request, |_, _| true),
            },
            cx,
        );
        let frame = view
            .presentation
            .requests
            .as_ref()
            .unwrap()
            .take_pending()
            .expect("the evaluated input must enqueue a viewport frame");
        assert_eq!(frame.animation.as_ref().unwrap().identity, request.identity);
        view.receive_viewport_frame(
            crate::preview::Frame {
                binding: Some(frame.binding),
                trace_id: frame.trace_id,
                revision: frame.revision,
                canvas: frame.canvas,
                animation: frame.animation,
                stats: Default::default(),
                image: Ok(crate::preview::test_image()),
            },
            cx,
        );
    });
}

#[gpui_kit::test]
fn bone_bezier_moves_refresh_the_candidate_curve_properties_and_canvas(cx: &mut TestAppContext) {
    let assets = tempfile::tempdir().unwrap();
    let input = assets.path().join("bone-bezier.json");
    std::fs::write(
        &input,
        include_bytes!("../../../../fixtures/animation_cpu/bone_bezier_authoring.json"),
    )
    .unwrap();
    let (document, _) = Document::import_spine(&input).unwrap();
    let h = setup_with_document(cx, document, assets);
    let (start, end, peer) = cx.update_window(h.window, |_, window, cx| {
        window.activate_window();
        crate::workspace::choose_layout(window, "layout-default", cx);
        window.render_frame(cx);
        window.click(("animation-motion", 0usize), cx);
        window.render_frame(cx);
        let projection = h.view.read(cx).editor.timeline_projection().unwrap();
        let track_id = |component| {
            projection.tracks.values().find(|track| {
                matches!(track.channel, TimelineChannelId::Bone { channel, .. } if channel == component)
            }).unwrap().id.clone()
        };
        let track = &projection.tracks[&track_id(BoneChannel::X)];
        let start = track.keys[0].reference.clone();
        let end = track.keys[1].reference.clone();
        let timeline = h.view.read(cx).dock.as_ref().unwrap().timeline.clone();
        let origin = timeline.read(cx).key_position(&start).unwrap();
        press(window, origin, cx);
        release(window, origin, cx);
        tool(window, "timeline-view", cx);
        let document = h.view.read(cx).editor.active_id().unwrap();
        h.view.update(cx, |view, cx| {
            view.editor.update_timeline_view(document, |state| {
                state.aligned_handles = true;
                state.normalized = false;
            }).unwrap();
            view.editor.seek_timeline(document, 0.35).unwrap();
            view.presentation.requests = Some(crate::preview::RequestSender::deferred());
            view.presentation.animation_worker = Some(crate::animation::AnimationWorker::default());
            view.redraw(cx);
        });
        window.render_frame(cx);
        (start, end, track_id(BoneChannel::Y))
    }).unwrap();
    let mut evaluator = AnimationEvaluator::default();
    present_requested_frame(&h, cx, &mut evaluator, None);
    cx.run_until_parked();
    let timeline = h
        .view
        .read_with(cx, |view, _| view.dock.as_ref().unwrap().timeline.clone());
    let history = h.view.read_with(cx, |view, _| {
        view.editor.document().unwrap().history_lengths()
    });
    assert_eq!(
        history,
        (0, 0),
        "opening interval controls is a view change"
    );
    let get_handles = |view: &crate::EditorView| {
        view.editor
            .timeline_projection()
            .unwrap()
            .display_handles(&end)
            .unwrap()
    };
    let initial = h.view.read_with(cx, |view, _| get_handles(view));
    let owner_notifications = Rc::new(Cell::new(0));
    let seen = owner_notifications.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let control1 = PropertyKey::new(ObjectKind::Motion, "control1_value");
    let mut controls = vec![initial.control1];
    for (normalized, commit) in [(false, true), (true, true), (true, false)] {
        let before = *controls.last().unwrap();
        let history = (controls.len() - 1, 0);
        let (origin, baseline) = cx
            .update_window(h.window, |_, window, cx| {
                if h.view.read(cx).editor.timeline_view().unwrap().normalized != normalized {
                    tool(window, "timeline-normalized", cx);
                }
                window.render_frame(cx);
                let origin = timeline.read(cx).handle_position(&end).unwrap();
                let editor = &h.view.read(cx).editor;
                assert_eq!(editor.timeline_view().unwrap().normalized, normalized);
                let baseline = editor.timeline_projection().unwrap();
                press(window, origin, cx);
                assert_eq!(get_handles(h.view.read(cx)).control1, before);
                (origin, baseline)
            })
            .unwrap();
        cx.run_until_parked();
        let notifications = owner_notifications.get();
        let mut revision = h.view.read_with(cx, |view, _| {
            view.editor.timeline_edit().unwrap().identity.revision
        });
        let mut previous_value = before.value;
        let mut previous_pose = None;
        for step in [1., 2.] {
            let destination = origin + point(px(4. * step), px(-7. * step));
            cx.update_window(h.window, |_, window, cx| {
                slide(window, destination, false, cx)
            })
            .unwrap();
            let candidate = h
                .view
                .read_with(cx, |view, _| view.editor.timeline_edit().unwrap().identity);
            present_requested_frame(&h, cx, &mut evaluator, Some(candidate));
            cx.update_window(h.window, |_, window, cx| {
                window.draw(cx).clear(cx);
                let view = h.view.read(cx);
                let edit = view.editor.timeline_edit().unwrap();
                assert!(edit.identity.revision > revision);
                revision = edit.identity.revision;
                assert_eq!(view.editor.document().unwrap().history_lengths(), history);
                let projected = view.editor.timeline_projection().unwrap();
                assert!(Arc::ptr_eq(&baseline.rows, &projected.rows));
                assert!(Arc::ptr_eq(
                    &baseline.tracks[&peer],
                    &projected.tracks[&peer]
                ));
                assert!(!Arc::ptr_eq(
                    &baseline.tracks[&start.track_id],
                    &projected.tracks[&start.track_id]
                ));
                let handles = projected.display_handles(&end).unwrap();
                assert!(handles.control1.time > before.time);
                assert!(handles.control1.value > previous_value);
                assert_eq!(handles.control2, initial.control2);
                let marker = timeline.read(cx).handle_position(&end).unwrap();
                assert!((marker.x - destination.x).abs() < px(0.2));
                assert!((marker.y - destination.y).abs() < px(0.2));
                let frame = view.animation_frame().unwrap().state.viewport;
                assert_eq!(frame.content.candidate, Some(edit.identity));
                let pose = view.editor.animation_object_overlay(frame).bones[0]
                    .origin
                    .x;
                assert!(previous_pose.is_none_or(|previous| pose != previous));
                previous_pose = Some(pose);
                let field = view
                    .dock
                    .as_ref()
                    .unwrap()
                    .properties
                    .read(cx)
                    .field_input(control1);
                let displayed = field.read(cx).value().parse::<f32>().unwrap();
                assert!((displayed - handles.control1.value).abs() < 0.002);
                previous_value = handles.control1.value;
            })
            .unwrap();
        }
        assert_eq!(owner_notifications.get(), notifications);
        cx.update_window(h.window, |_, window, cx| {
            if !commit {
                window.press("escape", cx);
            }
            release(window, origin, cx);
            window.render_frame(cx);
            let view = h.view.read(cx);
            assert!(view.editor.timeline_edit().is_none());
            assert_eq!(
                view.editor.document().unwrap().history_lengths(),
                (history.0 + usize::from(commit), 0)
            );
            assert_eq!(
                get_handles(view).control1.value,
                if commit { previous_value } else { before.value }
            );
            if commit {
                controls.push(get_handles(view).control1);
            }
        })
        .unwrap();
        cx.run_until_parked();
    }

    let committed = h.view.read_with(cx, |view, _| get_handles(view));
    for (command, expected) in [
        (CommandId::Undo, controls[1]),
        (CommandId::Undo, controls[0]),
        (CommandId::Redo, controls[1]),
        (CommandId::Redo, controls[2]),
    ] {
        cx.update_window(h.window, |_, window, cx| {
            h.view
                .update(cx, |view, cx| view.run_command(command, window, cx));
            window.render_frame(cx);
            assert_eq!(get_handles(h.view.read(cx)).control1, expected);
        })
        .unwrap();
        cx.run_until_parked();
    }

    let field = "property-input-control2_value";
    super::super::properties::show(&h, field, cx);
    cx.update_window(h.window, |_, window, cx| {
        window.click(field, cx);
        window.press("cmd-a", cx);
        window.input("7.125", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, window, cx| window.press("enter", cx))
        .unwrap();
    cx.run_until_parked();
    h.view.read_with(cx, |view, _| {
        let handles = get_handles(view);
        assert_eq!(handles.control1, committed.control1);
        assert_eq!(handles.control2.time, initial.control2.time);
        assert_eq!(handles.control2.value, 7.125);
        assert_eq!(view.editor.document().unwrap().history_lengths(), (3, 0));
    });
}
