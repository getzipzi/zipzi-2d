//! Exercise the real renderer on an archived nested call and its source.
use super::{Harness, common::save};
use gpui_kit::test::TestWindowExt;
use zipzi_editor_core::{
    AnimationPreviewMode, CommandId, Document, Editor, EditorCommand, TimelineChannelId,
};

pub(super) fn run(directory: &std::path::Path) -> anyhow::Result<()> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function_v2/blink-v54.zipzi");
    let document = Document::open(&file)?;
    let eye_id = document.skeletal_document().parameter_order()[0].clone();
    let eye = TimelineChannelId::Parameter(eye_id.clone());
    let mut h = Harness::with_size(1440., 922.)?;
    crate::i18n::activate(Some("zh-CN"));
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(document), cx);
            v.set_status_message(file.file_name().unwrap().to_string_lossy(), cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("workspace-animation", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 1usize), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                .unwrap();
            v.run_command(CommandId::FitView, w, cx);
        });
    })?;
    let mut canvas = Vec::new();
    for frame in [30, 40, 48] {
        h.cx.update_window(h.window, |_, w, cx| {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, frame as f32 / 30.).unwrap();
                assert_eq!(
                    v.editor.motion_field_value(&eye),
                    Some(if frame == 40 { 1. } else { 0. })
                );
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.find("function-label-blink");
        })?;
        let shot = h.capture()?;
        h.cx.update_window(h.window, |_, _, cx| {
            let view = h.view.read(cx);
            assert_eq!(
                view.displayed_animation().unwrap().parameters[&eye_id],
                if frame == 40 { 1. } else { 0. }
            );
        })?;
        save(&shot, directory, &format!("Happy-{frame}.png"))?;
        canvas.push(h.canvas_image(&shot)?);
    }
    anyhow::ensure!(
        canvas[0] != canvas[1] && canvas[1] != canvas[2],
        "the two blinks must close and reopen the eyes"
    );
    h.cx.update_window(h.window, |_, w, cx| {
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.function_breadcrumbs(), ["Happy", "Blink"]);
        assert_eq!(e.animation().unwrap().edit_time, 10. / 30.);
    })?;
    save(&h.capture()?, directory, "Blink-10.png")?;
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("function-back", cx);
        w.render_frame(cx);
        w.click("function-label-blink", cx);
        w.press("k", cx);
        w.render_frame(cx);
    })?;
    h.cx.run_until_parked();
    h.cx.update_window(h.window, |_, w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("5", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        assert_eq!(h.view.read(cx).editor.motion_field_value(&eye), Some(0.5));
    })?;
    let half = h.capture()?;
    let middle = h.canvas_image(&half)?;
    anyhow::ensure!(
        middle != canvas[1] && middle != canvas[2],
        "K must affect the presented pose"
    );
    save(&half, directory, "Happy-48-half.png")?;
    h.cx.update_window(h.window, |_, _, cx| {
        h.view.update(cx, |v, cx| {
            assert_eq!(v.displayed_animation().unwrap().parameters[&eye_id], 0.5);
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(v.editor.motion_field_value(&eye), Some(0.));
            v.redraw(cx);
        });
    })?;
    h.wait_for_frame()?;
    h.cx.update_window(h.window, |_, _, cx| {
        assert_eq!(
            h.view.read(cx).displayed_animation().unwrap().parameters[&eye_id],
            0.
        );
    })?;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function_v2_5/joy-v55.zipzi");
    let document = Document::open(&file)?;
    let joy = document.skeletal_document().parameter_order()[2].clone();
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            v.replace_editor(Editor::from_document(document), cx);
            v.show_panel(zipzi_editor_core::PanelKind::Parameters, w, cx);
            v.set_status_message("joy-v55.zipzi", cx);
            v.run_command(CommandId::FitView, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{joy}"), cx);
        w.render_frame(cx);
        w.find("control-key-apply-HappyFace");
    })?;
    let initial = h.capture()?;
    save(&initial, directory, "Joy-0.png")?;
    let initial = h.canvas_image(&initial)?;
    h.cx.update_window(h.window, |_, w, cx| {
        h.view.update(cx, |v, cx| {
            let mut input = v.editor.parameter_preview_input().unwrap();
            assert!(
                v.editor
                    .apply_parameter_preview_input(&mut input, vec![(joy, 1.)])
                    .unwrap()
            );
            v.complete_preview_edit(Ok(()), cx);
            let axis = v.editor.document().unwrap().parameter_timeline().unwrap();
            assert_eq!(axis.context.fixed[&eye_id], 0.6);
            v.redraw(cx);
        });
        w.render_frame(cx);
    })?;
    let smiling = h.capture()?;
    anyhow::ensure!(
        initial != h.canvas_image(&smiling)?,
        "Joy did not change the rendered character"
    );
    save(&smiling, directory, "Joy-1.png")?;
    Ok(())
}
