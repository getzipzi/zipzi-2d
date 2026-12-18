use super::super::{document_fixture, setup_function_document};
use gpui_kit::{TestAppContext, test::TestWindowExt};
use zipzi_contract::kernel_tasks::ClipSelectionMode;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{AnimationEvaluator, TimelineChannelId, TimelineRowId};

#[gpui_kit::test]
fn clip_preview_buttons_compare_restore_and_switch_motion(cx: &mut TestAppContext) {
    let (document, assets) = document_fixture::animation_document().unwrap();
    let h = setup_function_document(cx, document, assets);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 0usize), cx);
        let parameter = h.document(cx).parameters()[0].clone();
        let row = TimelineRowId::Channel(TimelineChannelId::Property(StateProperty::Parameter {
            parameter: parameter.id.clone(),
        }));
        let history = h.document(cx).history_lengths();
        h.view.update(cx, |v, cx| {
            v.editor
                .seek_timeline(v.editor.active_id().unwrap(), 0.5)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let mut sample = |cx: &mut gpui_kit::App| {
            h.view.update(cx, |v, cx| {
                super::super::canvas::common::present_motion(v, cx, &mut evaluator);
                v.editor
                    .animation()
                    .unwrap()
                    .presented
                    .as_ref()
                    .unwrap()
                    .parameters[&parameter.id]
            })
        };
        let original = sample(cx);
        assert_ne!(original, parameter.default_value);
        w.render_frame(cx);
        for key in ["solo", "mute"] {
            assert_eq!(
                w.find(format!("timeline-{key}-Parameters"))
                    .bounds()
                    .origin
                    .x,
                w.find(format!("timeline-{key}-{row:?}")).bounds().origin.x,
            );
        }
        w.click(format!("timeline-mute-{row:?}"), cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), parameter.default_value);
        w.render_frame(cx);
        w.click("timeline-clip-compare", cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), original);
        w.render_frame(cx);
        w.click("timeline-clip-compare", cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), parameter.default_value);
        w.render_frame(cx);
        w.click(format!("timeline-solo-{row:?}"), cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx)
                .animation()
                .unwrap()
                .clip_selection()
                .unwrap()
                .mode,
            ClipSelectionMode::Only
        );
        assert_eq!(sample(cx), original);
        w.render_frame(cx);
        w.click("timeline-clip-clear", cx);
        w.render_frame(cx);
        assert!(w.try_find("timeline-clip-clear").is_none());
        w.click("timeline-mute-Parameters", cx);
        w.render_frame(cx);
        assert_eq!(sample(cx), parameter.default_value);
        assert_eq!(h.document(cx).history_lengths(), history);
        w.render_frame(cx);
        w.click(("animation-motion", 1usize), cx);
        w.render_frame(cx);
        assert!(h.editor(cx).animation().unwrap().clip_selection().is_none());
    });
}

#[gpui_kit::test]
fn clip_preview_blink_call_matches_sdk_at_the_same_local_frame(cx: &mut TestAppContext) {
    use zipzi_editor_core::{Document, MotionSelection, PanelKind};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("blink.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let eye = &model.parameter_order()[0];
    let h = setup_function_document(cx, doc, dir);
    let mut evaluator = AnimationEvaluator::default();
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let d = v.editor.active_id().unwrap();
            v.editor
                .select_motion(
                    d,
                    MotionSelection {
                        clip_id: HAPPY.into(),
                        entry: None,
                    },
                )
                .unwrap();
            v.editor.seek_timeline(d, 1.).unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        for (button, mode) in [
            ("timeline-mute-call-blink", ClipSelectionMode::Exclude),
            ("timeline-solo-call-blink", ClipSelectionMode::Only),
        ] {
            w.click(button, cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                let selection = v.editor.animation().unwrap().clip_selection().unwrap();
                assert_eq!(selection.mode, mode);
                let mut sdk =
                    zipzi_animation::MotionEditingPreview::for_clip(&model, HAPPY, Some(selection))
                        .unwrap();
                let expected = sdk.sample_elapsed(HAPPY, 1.).unwrap();
                super::super::canvas::common::present_motion(v, cx, &mut evaluator);
                let shown = v.displayed_animation().unwrap();
                assert_eq!(shown.parameters, expected.parameters);
                assert_eq!(
                    shown.parameters[eye],
                    if mode == ClipSelectionMode::Only {
                        0.
                    } else {
                        1.
                    }
                );
            });
            w.render_frame(cx);
        }
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}
