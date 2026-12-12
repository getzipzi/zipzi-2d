use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, InputEvent as _, ScrollDelta, ScrollWheelEvent, TestAppContext, point,
};

pub(super) fn advance_zoom(
    harness: &super::super::Harness,
    cx: &mut TestAppContext,
    milliseconds: u64,
) {
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(milliseconds));
    cx.update_window(harness.window, |_, window, cx| {
        window.simulate_next_frame(cx);
        window.render_frame(cx);
    })
    .unwrap();
}

pub(super) fn wheel(
    harness: &super::super::Harness,
    cx: &mut TestAppContext,
    position: gpui_kit::Point<gpui_kit::Pixels>,
    lines: f32,
) {
    cx.update_window(harness.window, |_, window, cx| {
        window.dispatch_event(
            ScrollWheelEvent {
                position,
                delta: ScrollDelta::Lines(point(0., lines)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
    })
    .unwrap();
}

pub(super) fn navigation_view(
    harness: &super::super::Harness,
    cx: &TestAppContext,
) -> zipzi_editor_core::ViewState {
    harness.view.read_with(cx, |view, _| view.editor.view())
}

pub(super) fn select_first_vertex(harness: &super::super::Harness, cx: &mut TestAppContext) {
    cx.update_window(harness.window, |_, window, cx| {
        let p = harness.view.read(cx).editor.overlay().vertices[0].position;
        window.click_at(
            "canvas-body",
            point(gpui_kit::px(p.x), gpui_kit::px(p.y)),
            cx,
        );
        window.render_frame(cx);
        assert!(!harness.view.read(cx).editor.canvas_components().is_empty());
    })
    .unwrap();
}

pub(in crate::headless_tests) fn present_canvas(
    harness: &super::super::Harness,
    cx: &mut TestAppContext,
) {
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            let frame = view.editor.preview().unwrap().canvas.unwrap();

            let image = crate::preview::test_image();
            assert!(view.editor.present_frame(frame.clone()));
            view.presentation
                .viewport_frames
                .entry(view.presentation.viewport_slots[0])
                .or_default()
                .modeling = Some(crate::preview::Presented {
                image,
                canvas: frame,
            });
            cx.notify();
        });
        window.render_frame(cx);
    })
    .unwrap();
}

pub(in crate::headless_tests) fn present_motion(
    view: &mut crate::EditorView,
    cx: &mut gpui_kit::Context<crate::EditorView>,
    evaluator: &mut zipzi_editor_core::AnimationEvaluator,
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
                drawing_model: content.model,
                drawable_frame: content.scene.runtime_frame.clone(),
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
