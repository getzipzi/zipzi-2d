use super::setup_with_document;
use gpui_kit::{TestAppContext, test::TestWindowExt};
use zipzi_editor_core::{AnimationEvaluator, ControlKind, Document, ViewportScene};

#[gpui_kit::test]
fn transport_publishes_compact_ticks_and_pause_restores_picking(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("playback.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/playback/joy-v53.zipzi"),
    )
    .unwrap();
    let h = setup_with_document(cx, Document::open(&path).unwrap(), dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 0usize), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, _| {
            for b in v.editor.visible_viewport_bindings() {
                for kind in [ControlKind::Rotation, ControlKind::Warp] {
                    v.editor.set_regular_deformers_visible(b, kind, false);
                }
                v.editor.hover_animation_object(b, None);
            }
            v.presentation.requests = Some(crate::preview::RequestSender::deferred());
            v.presentation.animation_worker = Some(crate::animation::AnimationWorker::default());
        });
        w.click("animation-play-pause", cx);
        assert!(h.editor(cx).animation().unwrap().playing);
        let mut evaluator = AnimationEvaluator::default();
        for time in [0.1, 0.22, 0.35] {
            h.view.update(cx, |v, cx| {
                v.editor.advance_animation_clock(time);
                v.request_playback_frame(cx);
                let work = v
                    .presentation
                    .animation_worker
                    .as_ref()
                    .unwrap()
                    .evaluate_pending(&mut evaluator)
                    .unwrap();
                assert_eq!(work.identity.time, time);
                v.receive_animation_result(work, cx);
                let queued = v
                    .presentation
                    .requests
                    .as_ref()
                    .unwrap()
                    .take_pending()
                    .unwrap();
                let ViewportScene::Playback { frame, .. } = queued.scene else {
                    panic!("expected a render-only frame")
                };
                assert!(!frame.view().positions().is_empty());
                let pose = queued.animation.as_ref().unwrap();
                assert!(pose.geometry.is_none() && pose.drawable_frame.is_none());
                v.receive_viewport_frame(
                    crate::preview::Frame {
                        binding: Some(queued.binding),
                        trace_id: queued.trace_id,
                        revision: queued.revision,
                        canvas: queued.canvas,
                        animation: queued.animation,
                        stats: Default::default(),
                        image: Ok(crate::preview::test_image()),
                    },
                    cx,
                );
                assert_eq!(v.displayed_animation().unwrap().time, time);
            });
        }
        w.render_frame(cx);
        w.click("animation-play-pause", cx);
        h.view.update(cx, |v, cx| {
            assert!(!v.editor.animation().unwrap().playing);
            v.request_playback_frame(cx);
            let work = v
                .presentation
                .animation_worker
                .as_ref()
                .unwrap()
                .evaluate_pending(&mut evaluator)
                .unwrap();
            let result = work.result.unwrap();
            assert!(result.geometry.is_some() && result.scene.runtime_frame().is_some());
            assert_eq!(result.snapshot.time, 0.35);
        });
    });
}
