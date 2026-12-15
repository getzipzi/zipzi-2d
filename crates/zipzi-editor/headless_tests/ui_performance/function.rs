use super::*;
use crate::headless_tests::slide_number_input::{press, release, slide};
use gpui_kit::point;
use std::{cell::Cell, rc::Rc, sync::Arc};
use zipzi_editor_core::{Document, EditorCommand, PanelKind};

const X: &str = "54000000-0000-0000-0000-000000000001";
const Y: &str = "54000000-0000-0000-0000-000000000002";

#[gpui_kit::test]
fn parameter_name_opens_a_live_axis_and_keys_one_joint_cell(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function_v2/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let binding = doc.skeletal_document().binding_order()[0].clone();
    doc.set_preview_parameter(Y, 15.).unwrap();
    let h = setup_with_document(cx, doc, dir);
    let bounds = cx
        .update_window(h.window, |_, w, cx| {
            w.activate_window();
            h.view.update(cx, |v, cx| {
                v.show_panel(PanelKind::Parameters, w, cx);
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.double_click(format!("parameter-name-{X}"), cx);
            w.render_frame(cx);
            let view = h
                .view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .parameter_timeline()
                .expect("parameter axis");
            assert!(view.interpolated_slice(0));
            w.click(format!("axis-row-{binding}"), cx);
            w.render_frame(cx);
            w.find("parameter-ruler").bounds()
        })
        .unwrap();
    let pos = |f: f32| point(bounds.left() + bounds.size.width * f, bounds.center().y);
    h.view.update(cx, |v, _| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
        v.feedback.error = None;
        v.feedback.transient = None;
        v.feedback.message.clear();
        for frame in v.presentation.viewport_frames.values_mut() {
            frame.error = None;
        }
    });
    cx.update_window(h.window, |_, w, cx| {
        press(w, pos(0.5), cx);
        slide(w, pos(0.25), false, cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .cursor,
            -15.
        );
        w.press("escape", cx);
        release(w, pos(0.25), cx);
        assert_eq!(
            h.view
                .read(cx)
                .editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .cursor,
            0.
        );
        press(w, pos(0.5), cx);
    })
    .unwrap();
    for _ in 0..3 {
        cx.run_until_parked();
        cx.update_window(h.window, |_, w, cx| w.render_frame(cx))
            .unwrap();
    }
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let mut last = None;
    for (f, value) in [(0.25, -15.), (0.625, 7.5), (0.75, 15.)] {
        cx.update_window(h.window, |_, w, cx| slide(w, pos(f), false, cx))
            .unwrap();
        cx.run_until_parked();
        h.view.update(cx, |v, cx| {
            let doc = v.editor.document().unwrap();
            let p = doc.parameter_timeline().unwrap();
            assert_eq!(p.cursor, value);
            assert_eq!(p.context.fixed[Y], 15.);
            assert_eq!(doc.history_lengths(), (0, 0));
            let panel = v.dock.as_ref().unwrap().parameters.read(cx);
            assert_eq!(
                panel
                    .row_input_in_test(X)
                    .read(cx)
                    .value()
                    .parse::<f32>()
                    .unwrap(),
                value
            );
            let request = v
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("new pose");
            if let Some((revision, rows)) = last.take() {
                assert_ne!(request.revision, revision);
                assert!(Arc::ptr_eq(&p.rows, &rows));
            }
            last = Some((request.revision, p.rows));
            v.receive_viewport_frame(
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
        });
        cx.run_until_parked();
        cx.update_window(h.window, |_, w, cx| w.render_frame(cx))
            .unwrap();
    }
    assert_eq!(notifications.get(), 0);
    drop(observe);
    cx.update_window(h.window, |_, w, cx| {
        release(w, pos(0.75), cx);
        w.press("k", cx);
        w.render_frame(cx);
        w.click("grid-cell-cancel", cx);
        assert_eq!(
            h.view.read(cx).editor.document().unwrap().history_lengths(),
            (0, 0)
        );
        w.click("grid-cell-key", cx);
        w.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(h.window, |_, w, cx| {
        w.click("grid-cell-opacity", cx);
        w.press("cmd-a", cx);
        w.input("0.25", cx);
        w.click("grid-cell-submit", cx);
        w.render_frame(cx);
        w.click(format!("axis-switch-{Y}"), cx);
        h.view.update(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            let p = doc.parameter_timeline().unwrap();
            assert_eq!(p.context.axis.id, Y);
            assert_eq!(p.rows[0].size, 16);
            assert_eq!(doc.history_lengths(), (1, 0));
            let opacity = v.editor.preview().unwrap().scene.runtime_frame.drawables[0].opacity;
            assert_eq!(opacity, 0.25);
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(
                v.editor
                    .document()
                    .unwrap()
                    .parameter_timeline()
                    .unwrap()
                    .rows[0]
                    .size,
                9
            );
        });
    })
    .unwrap();
}
