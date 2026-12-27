use super::setup_with_document;
use gpui_kit::{TestAppContext, test::TestWindowExt};
use zipzi_editor_core::{AnimationEvaluator, ControlLayer, Document, ViewportScene};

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
                for kind in [ControlLayer::Bones, ControlLayer::Warps] {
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
        let mut last = None;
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
                let snapshot = work.result.as_ref().unwrap().snapshot.clone();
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
                last = Some((snapshot, frame));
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
            let (snapshot, retained) = last.as_ref().unwrap();
            assert_eq!(&result.snapshot, snapshot);
            let frame = result.scene.runtime_frame().unwrap();
            let mut visible: Vec<_> = frame
                .drawables
                .iter()
                .filter(|d| d.enabled && d.renderable && d.opacity > 0.)
                .collect();
            visible.sort_by_key(|d| d.render_order);
            let draws = retained.view().draws();
            assert_eq!(draws.len(), visible.len());
            for (draw, authored) in draws.zip(visible) {
                assert_eq!(draw.id, authored.id);
                assert_eq!(draw.texture_id, authored.texture_asset_id);
                assert_eq!(draw.positions, authored.positions.as_slice());
                assert_eq!(draw.uvs, &*authored.uvs);
                assert_eq!(draw.indices, &*authored.indices);
            }
        });
    });
}
