use super::*;
use crate::headless_tests::slide_number_input::{press, release, slide};
use gpui_kit::{point, px};
use std::{cell::Cell, rc::Rc, sync::Arc};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{Document, EditorCommand, PanelKind};

const X: &str = "54000000-0000-0000-0000-000000000001";
const Y: &str = "54000000-0000-0000-0000-000000000002";

#[gpui_kit::test]
fn parameter_name_opens_a_live_axis_and_keys_one_joint_cell(cx: &mut TestAppContext) {
    face_axis(false, "k", cx);
}

#[gpui_kit::test]
fn remapped_key_only_keys_the_focused_function_selection(cx: &mut TestAppContext) {
    face_axis(false, "alt-k", cx);
}

#[gpui_kit::test]
fn function_editor_face_axis_in_animation_layout(cx: &mut TestAppContext) {
    face_axis(true, "k", cx);
}

fn face_axis(animation_layout: bool, shortcut: &str, cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let binding = doc.skeletal_document().binding_order()[0].clone();
    doc.set_preview_parameter(Y, 15.).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let bounds = h.in_window(cx, |w, cx| {
        w.activate_window();
        if animation_layout {
            h.view.update(cx, |v, cx| {
                v.redraw(cx);
            });
            w.render_frame(cx);
            crate::workspace::choose_layout(w, "layout-default", cx);
            w.render_frame(cx);
        }
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{X}"), cx);
        w.render_frame(cx);
        w.click(format!("parameter-name-{Y}"), cx);
        w.render_frame(cx);
        assert_eq!(
            h.document(cx).parameter_timeline().unwrap().context.axis.id,
            Y
        );
        let tab_controls = [X, Y].map(|axis| {
            ["tab", "close"].map(|part| {
                let id = format!("function-{part}-parameter/{axis}");
                let bounds = w.find(id.clone()).bounds();
                (id, bounds)
            })
        });
        w.click(format!("function-tab-parameter/{X}"), cx);
        w.render_frame(cx);
        for (id, bounds) in tab_controls.into_iter().flatten() {
            assert_eq!(
                w.find(id.clone()).bounds(),
                bounds,
                "{id} moved on activation"
            );
        }
        assert_eq!(
            h.document(cx).parameter_timeline().unwrap().context.axis.id,
            X
        );
        use gpui_kit::{InputEvent as _, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent};
        let position = w
            .find(format!("function-tab-parameter/{Y}"))
            .bounds()
            .center();
        w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Middle,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        w.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Middle,
                position,
                modifiers: Modifiers::default(),
                click_count: 1,
            }
            .to_platform_input(),
            cx,
        );
        w.render_frame(cx);
        assert!(w.try_find(format!("function-tab-parameter/{Y}")).is_none());
        assert_eq!(
            h.document(cx).parameter_timeline().unwrap().context.axis.id,
            X
        );
        assert_eq!(w.find("edit-function").selected(), Some(true));
        w.click("edit-setup", cx);
        w.render_frame(cx);
        assert_eq!(w.find("edit-setup").selected(), Some(true));
        assert_eq!(
            h.editor(cx).edit_target(),
            zipzi_editor_core::EditTarget::Setup
        );
        w.click("edit-function", cx);
        w.render_frame(cx);
        assert_eq!(w.find("edit-function").selected(), Some(true));
        w.click("edit-setup", cx);
        w.render_frame(cx);
        assert_eq!(w.find("edit-setup").selected(), Some(true));
        w.click(format!("function-tab-parameter/{X}"), cx);
        w.render_frame(cx);
        assert_eq!(w.find("edit-function").selected(), Some(true));
        if animation_layout {
            let e = &h.view.read(cx).editor;
            assert_eq!(e.edit_target(), zipzi_editor_core::EditTarget::Character);
            assert_eq!(e.workspace(), zipzi_editor_core::LayoutTemplate::Animation);
        }
        let view = h.document(cx).parameter_timeline().expect("parameter axis");
        assert!(view.interpolated_slice(0));
        w.find("parameter-ruler").bounds()
    });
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
    h.in_window(cx, |w, cx| {
        press(w, pos(0.5), cx);
        slide(w, pos(0.25), false, cx);
        assert_eq!(h.document(cx).parameter_timeline().unwrap().cursor, -15.);
        w.press("escape", cx);
        release(w, pos(0.25), cx);
        assert_eq!(h.document(cx).parameter_timeline().unwrap().cursor, 0.);
        press(w, pos(0.5), cx);
    });
    for _ in 0..3 {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| w.render_frame(cx));
    }
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let mut last = None;
    for (f, value) in [(0.25, -15.), (0.625, 7.5), (0.75, 15.)] {
        h.in_window(cx, |w, cx| slide(w, pos(f), false, cx));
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
        h.in_window(cx, |w, cx| w.render_frame(cx));
    }
    assert_eq!(notifications.get(), 0);
    drop(observe);
    let before = h.in_window(cx, |w, cx| {
        release(w, pos(0.75), cx);
        w.render_frame(cx);
        let before = h.view.update(cx, |v, _| {
            v.editor.preview().unwrap().scene.runtime_frame.drawables[0].opacity
        });
        let key = format!("axis-key-{binding}");
        assert_ne!(w.find(key.clone()).disabled(), Some(true));
        if animation_layout {
            w.click(key.clone(), cx);
        } else {
            w.click(format!("axis-row-{binding}"), cx);
            w.render_frame(cx);
            assert_eq!(
                h.document(cx).parameter_timeline().unwrap().selected,
                Some(0)
            );
            if shortcut != "k" {
                use crate::headless_tests::shortcuts::{ignored_key_presses, set_keys};
                use zipzi_editor_core::CommandId::TimelineKeySelection;
                w.hover("canvas-body", cx);
                set_keys(cx, TimelineKeySelection, &[]);
                w.press("k", cx);
                set_keys(cx, TimelineKeySelection, &[shortcut]);
                h.view.update(cx, |view, cx| view.redraw(cx));
                w.render_frame(cx);
                w.press("k", cx);
                ignored_key_presses(w, cx, shortcut);
                assert_eq!(h.document(cx).history_lengths().0, 0);
                let label = w.find(key.clone()).label().unwrap().to_string();
                assert!(
                    label.contains(&crate::keybindings::display_binding(shortcut)),
                    "{label}"
                );
            }
            w.press(shortcut, cx);
        }
        w.render_frame(cx);
        assert!(w.try_find("grid-cell-dialog").is_none());
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        assert_ne!(w.find(key).disabled(), Some(true));
        w.press(shortcut, cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        before
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click(format!("parameter-name-{Y}"), cx);
        h.view.update(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            let p = doc.parameter_timeline().unwrap();
            assert_eq!(p.context.axis.id, Y);
            assert_eq!(p.rows[0].size, 16);
            assert_eq!(doc.history_lengths(), (1, 0));
            let opacity = v.editor.preview().unwrap().scene.runtime_frame.drawables[0].opacity;
            assert!((opacity - before).abs() < 1e-5);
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
    });
}

#[gpui_kit::test]
fn parameter_axis_completes_interpolated_slice_at_existing_axis_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.set_preview_parameter(Y, 15.).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let (binding, preview) = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{X}"), cx);
        w.render_frame(cx);
        let axis = h.document(cx).parameter_timeline().unwrap();
        assert!(axis.interpolated_slice(0));
        assert_eq!(axis.cursor, 0.);
        let binding = &axis.rows[0].binding;
        w.click(format!("axis-row-{binding}"), cx);
        w.render_frame(cx);
        assert!(w.try_find("grid-cell-key").is_none());
        w.press("k", cx);
        w.render_frame(cx);
        let axis = h.document(cx).parameter_timeline().unwrap();
        assert!(axis.has_keyform(0));
        assert_eq!(axis.rows[0].size, 12);
        assert_ne!(w.find(format!("axis-key-{binding}")).disabled(), Some(true));
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        let preview = axis.removal_at_cursor().unwrap();
        assert_eq!(preview.removed_count(), 4);
        assert_eq!(preview.changes()[0].after, 8);
        w.click(format!("axis-key-{binding}"), cx);
        w.render_frame(cx);
        assert!(w.find("grid-remove-confirm").visible());
        w.press("escape", cx);
        w.render_frame(cx);
        // The clicked sample (0) differs from the preview position.
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.locate_function_input(doc, -15.).unwrap();
            v.redraw(cx);
        });
        (binding.clone(), preview)
    });
    let remove = |cx: &mut TestAppContext| {
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.right_click(format!("axis-plot-{binding}"), cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.within("popup-menu").click(0usize, cx);
        });
        cx.run_until_parked();
    };
    remove(cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.find("grid-remove-confirm").visible());
        assert_eq!(h.document(cx).parameter_timeline().unwrap().cursor, 0.);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("grid-remove-confirm").is_none());
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
    });
    remove(cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(EditorCommand::SelectObjects(vec![]))
                .unwrap();
            let id = v.editor.active_id().unwrap();
            assert!(v.editor.remove_grid_sample(id, &preview).is_err());
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find("grid-remove-confirm").is_none());
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        w.click(format!("axis-row-{binding}"), cx);
        w.render_frame(cx);
    });
    remove(cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("grid-remove-confirm", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).parameter_timeline().unwrap().rows[0].size, 8);
        assert_eq!(h.document(cx).history_lengths(), (2, 0));
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        assert_eq!(
            h.document(cx).parameter_timeline().unwrap().rows[0].size,
            12
        );
    });
}

#[gpui_kit::test]
fn parameter_grid_selection_syncs_both_ways_and_keys_once(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, ParameterKeyformAction};
    let (mut doc, dir) =
        crate::test_fixture::sample_document_with_bound_and_unbound_layers().unwrap();
    let parameter = doc.parameters()[0].id.clone();
    let meshes: Vec<_> = doc
        .skeletal_document()
        .mesh_order()
        .iter()
        .map(|id| ObjectRef::new(ObjectKind::Mesh, id))
        .collect();
    doc.select_objects(meshes.clone()).unwrap();
    doc.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddEndpoints)
        .unwrap();
    doc.set_preview_parameter(&parameter, 0.5).unwrap();
    let history = doc.history_lengths();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{parameter}"), cx);
        w.render_frame(cx);
        let axis = h.document(cx).parameter_timeline().unwrap();
        assert_eq!(axis.rows.len(), 2);
        let row = |i: usize| format!("axis-row-{}", axis.rows[i].binding);
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(EditorCommand::SelectObjects(meshes.clone()))
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(w.find(row(0)).selected(), Some(true));
        assert_eq!(w.find(row(1)).selected(), Some(true));
        w.click(row(0), cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).workspace_selection(),
            &[axis.rows[0].target.clone()]
        );
        w.click_with_modifiers(
            row(1),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        w.render_frame(cx);
        assert_eq!(h.editor(cx).workspace_selection().len(), 2);
        w.press("k", cx);
        w.render_frame(cx);
        let doc = h.document(cx);
        let keyed = doc.parameter_timeline().unwrap();
        assert!(keyed.has_keyform(0) && keyed.has_keyform(1));
        assert_eq!(doc.history_lengths(), (history.0 + 1, 0));
        let visuals = doc.parameter_visuals();
        let key = visuals[&parameter]
            .keys
            .iter()
            .find(|k| k.value == 0.5)
            .unwrap();
        assert!(key.selected && !key.partial);
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let restored = h.document(cx).parameter_timeline().unwrap();
        assert!(!restored.has_keyform(0) && !restored.has_keyform(1));
        w.click(format!("axis-key-{}", axis.rows[0].binding), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(EditorCommand::SelectObjects(meshes))
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let visuals = h.document(cx).parameter_visuals();
        assert!(
            visuals[&parameter]
                .keys
                .iter()
                .any(|k| k.value == 0.5 && k.partial)
        );
        w.press("k", cx);
        w.render_frame(cx);
        let completed = h.document(cx).parameter_timeline().unwrap();
        assert!(completed.has_keyform(0) && completed.has_keyform(1));
    });
}

#[gpui_kit::test]
fn function_editor_tree_lock_disables_the_diamond_and_blocks_k(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.set_preview_parameter(Y, 15.).unwrap();
    doc.open_parameter_timeline(X).unwrap();
    let row = doc.parameter_timeline().unwrap().rows[0].clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{X}"), cx);
        w.render_frame(cx);
        h.view
            .update(cx, |v, cx| v.show_panel(PanelKind::PartsTree, w, cx));
        w.render_frame(cx);
        let visible = format!("parts-vis-{}", row.target.id);
        let lock = format!("parts-lock-{}", row.target.id);
        w.click(visible, cx);
        w.render_frame(cx);
        assert!(!h.document(cx).object_state(&row.target).visible());
        w.click(lock.clone(), cx);
        w.render_frame(cx);
        assert!(h.document(cx).object_state(&row.target).locked());
        let history = h.document(cx).history_lengths();
        assert_eq!(history, (2, 0));
        assert!(!h.document(cx).parameter_timeline().unwrap().has_keyform(0));
        assert_eq!(
            w.find(format!("axis-key-{}", row.binding)).disabled(),
            Some(true)
        );
        w.click(format!("axis-row-{}", row.binding), cx);
        w.render_frame(cx);
        w.press("k", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), history);
        w.click(lock, cx);
        w.render_frame(cx);
        assert_ne!(
            w.find(format!("axis-key-{}", row.binding)).disabled(),
            Some(true)
        );
    });
}

#[gpui_kit::test]
fn locked_parameter_axis_disables_the_diamond_and_blocks_k(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.set_preview_parameter(Y, 15.).unwrap();
    doc.open_parameter_timeline(X).unwrap();
    let row = doc.parameter_timeline().unwrap().rows[0].clone();
    doc.set_objects_locked(std::slice::from_ref(&row.target), true)
        .unwrap();
    let history = doc.history_lengths();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{X}"), cx);
        w.render_frame(cx);
        assert!(!h.document(cx).parameter_timeline().unwrap().has_keyform(0));
        assert_eq!(
            w.find(format!("axis-key-{}", row.binding)).disabled(),
            Some(true)
        );
        w.click(format!("axis-row-{}", row.binding), cx);
        w.render_frame(cx);
        w.press("k", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), history);
        let doc = h.document(cx);
        let candidates = doc.parameter_property_candidates(&doc.parameter_timeline().unwrap());
        let index = candidates
            .locked
            .iter()
            .position(|(name, target)| target == &row.target && name.contains("Opacity"))
            .unwrap();
        assert!(!candidates.scalars.iter().any(|p| p.target == row.target));
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-property", cx);
        w.render_frame(cx);
        w.click("track-search", cx);
        w.input("Opacity", cx);
        w.render_frame(cx);
        w.double_click(("locate-locked-property", index), cx);
        w.render_frame(cx);
        assert_eq!(h.view.read(cx).editor.workspace_selection(), &[row.target]);
        assert_eq!(h.document(cx).history_lengths(), history);
    });
}

fn happy_at_48(cx: &mut TestAppContext) -> crate::headless_tests::Harness {
    happy_fixture_at_48(
        cx,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
}

fn happy_fixture_at_48(cx: &mut TestAppContext, fixture: &[u8]) -> crate::headless_tests::Harness {
    use zipzi_editor_core::{AnimationPreviewMode, MotionSelection};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.zipzi");
    std::fs::write(&path, fixture).unwrap();
    let doc = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .select_motion(
                    id,
                    MotionSelection {
                        clip_id: HAPPY.into(),
                        entry: None,
                    },
                )
                .unwrap();
            v.editor
                .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                .unwrap();
            v.editor.seek_timeline(id, 48. / 30.).unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h
}

#[gpui_kit::test]
fn selecting_a_submotion_keeps_row_controls_in_place(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        let controls = [
            "function-label-blink",
            "function-menu-blink",
            "function-sample-blink",
            "function-key-blink",
        ];
        w.render_frame(cx);
        assert!(h.editor(cx).timeline_view().unwrap().focused_call.is_none());
        let before = controls.map(|id| w.find(id).bounds());
        w.click("function-label-blink", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx)
                .timeline_view()
                .unwrap()
                .focused_call
                .as_deref(),
            Some("blink")
        );
        w.find("function-inspector");
        assert!(w.try_find("object-properties").is_none());
        for (id, bounds) in controls.into_iter().zip(before) {
            assert_eq!(w.find(id).bounds(), bounds, "{id}");
        }
    });
}

#[gpui_kit::test]
fn call_inspector_opens_registered_motion(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        w.click("function-label-blink", cx);
        w.render_frame(cx);
        w.click("function-open-blink", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).current_function_name().as_deref(),
            Some("Blink")
        );
    });
}

#[gpui_kit::test]
fn call_inspector_releases_deleted_call(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        w.click("function-label-blink", cx);
        w.render_frame(cx);
        w.find("function-inspector");
        h.view.update(cx, |v, cx| {
            let editor = &mut v.editor;
            let plan = editor
                .document()
                .unwrap()
                .plan_function(zipzi_core::function::FunctionEdit::RemoveCall {
                    owner: editor
                        .timeline_projection()
                        .unwrap()
                        .context
                        .definition
                        .clone(),
                    call: "blink".into(),
                })
                .unwrap();
            editor
                .execute_function(editor.active_id().unwrap(), &plan)
                .unwrap();
            assert!(editor.timeline_view().unwrap().focused_call.is_none());
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find("object-properties");
        assert!(w.try_find("function-inspector").is_none());
    });
}

#[gpui_kit::test]
fn function_editor_toggles_sample_on_diamond_click(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.editor
                .seek_timeline(v.editor.active_id().unwrap(), 43. / 30.)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let marker = |frame: f32| format!("function-marker-blink-{}", (frame / 30.).to_bits());
        assert!(w.try_find(marker(43.)).is_none());
        w.click("function-label-blink", cx);
        w.render_frame(cx);
        for _ in 0..2 {
            w.press("k", cx);
            w.render_frame(cx);
            w.find(marker(43.));
            assert_eq!(h.document(cx).history_lengths(), (1, 0));
        }
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find(marker(43.)).is_none());
        w.click("function-key-blink", cx);
        w.render_frame(cx);
        w.find(marker(43.));
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        w.click("function-key-blink", cx);
        w.render_frame(cx);
        assert!(w.try_find(marker(43.)).is_none());
        w.find(marker(40.));
        w.find(marker(44.));
        assert_eq!(h.document(cx).history_lengths(), (2, 0));

        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find(marker(43.));
    });
}

#[gpui_kit::test]
fn function_editor_removes_only_the_current_submotion_key_and_holds_the_last_sample(
    cx: &mut TestAppContext,
) {
    use zipzi_core::function::Argument;

    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        let marker = |frame: f32| format!("function-marker-blink-{}", (frame / 30.).to_bits());
        for frame in [20., 30., 40., 44., 52., 48.] {
            w.render_frame(cx);
            assert_eq!(w.find(marker(frame)).selected(), Some(false));
            w.click(marker(frame), cx);
            w.render_frame(cx);
            assert_eq!(w.find(marker(frame)).selected(), Some(true));
            assert_eq!(h.editor(cx).animation().unwrap().edit_time, frame / 30.);
            w.click("function-key-blink", cx);
            w.render_frame(cx);
            assert!(w.try_find(marker(frame)).is_none(), "frame {frame}");
            assert!(h.editor(cx).call_key_selection().is_none());
        }
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (6, 0));
        let model = doc.skeletal_document();
        let projection = h.editor(cx).timeline_projection().unwrap();
        let mut calls = model.function_calls(&projection.clip_id);
        let blink = calls.find(|call| call.id == "blink").unwrap();
        assert!(matches!(&blink.arguments["time"], Argument::Constant { value, .. } if *value == 10. / 30.));
        w.find("function-label-blink");

        // A held sample can start a new local curve without changing the child.
        w.click("function-key-blink", cx);
        w.render_frame(cx);
        w.find(marker(48.));
        w.click("function-key-blink", cx);
        w.render_frame(cx);
        assert!(w.try_find(marker(48.)).is_none());
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find(marker(48.));
    });
}

#[gpui_kit::test]
fn function_editor_tree_controls_follow_preview_mode(cx: &mut TestAppContext) {
    use zipzi_editor_core::AnimationPreviewMode::{Editing, Result};
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        h.view
            .update(cx, |v, cx| v.show_panel(PanelKind::PartsTree, w, cx));
        w.render_frame(cx);
        let mesh = h.document(cx).skeletal_document().mesh_order()[0].clone();
        for mode in [Editing, Result, Editing] {
            h.view.update(cx, |v, cx| {
                v.editor
                    .set_animation_preview_mode(v.editor.active_id().unwrap(), mode)
                    .unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            for column in ["vis", "lock"] {
                assert_eq!(
                    w.find(format!("parts-{column}-{mesh}")).disabled() == Some(true),
                    mode == Result
                );
            }
        }
    });
}

#[gpui_kit::test]
fn motion_sample_drag_previews_only_this_mapping_and_publishes_once(cx: &mut TestAppContext) {
    use super::super::canvas::common::present_motion;
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let h = happy_at_48(cx);
    let mut evaluator = zipzi_editor_core::AnimationEvaluator::default();
    for cancel in [true, false] {
        let (origin, projection, eye) = h.in_window(cx, |w, cx| {
            h.view.update(cx, |v, cx| {
                present_motion(v, cx, &mut evaluator);
            });
            w.render_frame(cx);
            let origin = w.find("function-sample-blink").bounds().center();
            let lane = w.find("function-lane-blink").bounds();
            assert!(
                lane.size.height <= px(24.) && lane.contains(&origin),
                "{lane:?}"
            );
            let projection = h.editor(cx).timeline_projection().unwrap();
            let eye = h.document(cx).skeletal_document().parameter_order()[0].clone();
            press(w, origin, cx);
            (origin, projection, eye)
        });
        cx.run_until_parked();
        let notifications = Rc::new(Cell::new(0));
        let n = notifications.clone();
        let guard = cx.update(|cx| cx.observe(&h.view, move |_, _| n.set(n.get() + 1)));
        for (dx, angle) in [(-8., 16.2), (-24., 12.6), (-40., 9.)] {
            h.in_window(cx, |w, cx| {
                slide(w, origin + point(px(dx), px(0.)), false, cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
            h.view.update(cx, |v, cx| {
                assert!(v.editor.timeline_edit().is_some(), "{:?}", v.feedback.error);
                assert!(Arc::ptr_eq(
                    &projection,
                    &v.editor.timeline_projection().unwrap()
                ));
                let result = v
                    .editor
                    .call_curve_model()
                    .unwrap()
                    .sample_motion_calls(HAPPY, 48. / 30.)
                    .unwrap()[1]
                    .1
                    .scalar()
                    .unwrap();
                assert!((result - angle).abs() < 0.0001, "{result} expected {angle}");
                assert_eq!(v.editor.document().unwrap().history_lengths(), (0, 0));
                present_motion(v, cx, &mut evaluator);
                let shown = v.displayed_animation().unwrap().parameters[&eye];
                assert!(
                    (shown - (1. - angle / 18.)).abs() < 0.0001,
                    "{shown} {angle}"
                );
            });
        }
        drop(guard);
        assert_eq!(notifications.get(), 0);
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, origin - point(px(40.), px(0.)), cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.update(cx, |view, cx| {
            assert!(view.editor.timeline_edit().is_none());
            let doc = view.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (usize::from(!cancel), 0));
            let sample = |doc: &Document| {
                doc.skeletal_document()
                    .sample_motion_calls(HAPPY, 48. / 30.)
                    .unwrap()[1]
                    .1
                    .scalar()
            };
            assert_eq!(sample(doc), Some(if cancel { 18. } else { 9. }));
            if !cancel {
                view.editor.execute(EditorCommand::Undo).unwrap();
                assert_eq!(sample(view.editor.document().unwrap()), Some(18.));
                view.redraw(cx);
            }
        });
    }
}

#[gpui_kit::test]
fn function_editor_edits_detached_occurrence_in_its_own_tab(cx: &mut TestAppContext) {
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    const BLINK: &str = "54000000-0000-4000-8000-000000000003";
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("function-sample-blink", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-submit").is_none());
        w.press("cmd-a", cx);
        w.input("4", cx);
        w.press("escape", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
        w.render_frame(cx);
        w.click("function-label-blink", cx);
        w.press("k", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        // K stores the evaluated sample. Numeric editing is an explicit action.
        w.press("k", cx);
        w.render_frame(cx);
        w.click("function-sample-blink", cx);
        w.render_frame(cx);
        w.press("cmd-a", cx);
        w.input("5", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (1, 0));
        assert_eq!(
            doc.skeletal_document()
                .sample_motion_calls(HAPPY, 48. / 30.)
                .unwrap()[1]
                .1
                .scalar(),
            Some(9.)
        );
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).current_function_name().as_deref(),
            Some("Blink")
        );
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 5. / 30.);
        let play = w.find("animation-play-pause").bounds();
        let reset = w.find("function-return-sample").bounds();
        h.view.update(cx, |v, cx| {
            v.editor
                .seek_timeline(v.editor.active_id().unwrap(), 2. / 30.)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(w.find("animation-play-pause").bounds(), play);
        assert_eq!(w.find("function-return-sample").bounds(), reset);
        w.click("function-return-sample", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 5. / 30.);
        assert_eq!(w.find("animation-play-pause").bounds(), play);
        w.click("function-context", cx);
        w.render_frame(cx);
        let rows = w.within("popup-menu");
        let text = (0..2usize)
            .map(|i| rows.find(i).label().unwrap().to_string())
            .collect::<Vec<_>>();
        assert!(
            text.iter().any(|t| t.ends_with("9")) && text.iter().any(|t| t.ends_with("0.5")),
            "{text:?}"
        );
        w.press("escape", cx);
        w.render_frame(cx);
        w.click("function-back", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 48. / 30.);
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("function-menu-blink", cx);
        w.render_frame(cx);
        w.click(
            "function-independent-54000000-0000-4000-8000-000000000010",
            cx,
        );
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("21", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (1, 0));
            let model = doc.skeletal_document();
            assert_eq!(
                model.sample_motion_calls(HAPPY, 48. / 30.).unwrap()[1]
                    .1
                    .scalar(),
                Some(21.)
            );
            assert_eq!(
                model
                    .sample_motion_calls("440fc326-bb8d-4cb9-a885-becc3f56bca9", 20. / 30.)
                    .unwrap()[1]
                    .1
                    .scalar(),
                Some(18.)
            );
        });
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(
            w.try_find("popup-menu").is_none(),
            "independent edit menu remained open"
        );
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        assert!(
            w.try_find("popup-menu").is_none(),
            "the label opened the wiring menu"
        );
        let editor = &h.view.read(cx).editor;
        assert_eq!(
            editor.edit_target(),
            zipzi_editor_core::EditTarget::Definition
        );
        assert_eq!(editor.definition_view().unwrap().path, ["blink"]);
        let call = editor
            .definition_samples(false)
            .unwrap()
            .into_iter()
            .find(|(_, s)| s.scalar() == Some(21.))
            .unwrap()
            .1
            .path[0]
            .clone();
        w.click(format!("definition-key-{call}"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("23", cx);
        w.render_frame(cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let model = v.editor.document().unwrap().skeletal_document();
            assert_eq!(
                model.sample_motion_calls(HAPPY, 48. / 30.).unwrap()[1]
                    .1
                    .scalar(),
                Some(23.)
            );
            assert_eq!(
                model
                    .sample_motion_calls("440fc326-bb8d-4cb9-a885-becc3f56bca9", 20. / 30.)
                    .unwrap()[1]
                    .1
                    .scalar(),
                Some(18.)
            );
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(
                v.editor.edit_target(),
                zipzi_editor_core::EditTarget::Unavailable
            );
            let id = v.editor.active_id().unwrap();
            v.editor
                .activate_function_tab(id, &format!("motion/{HAPPY}"))
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-motion", cx);
        w.render_frame(cx);
        w.double_click(format!("function-add-{BLINK}"), cx);
        assert!(w.try_find("function-submit").is_none());
        w.render_frame(cx);
        let doc = h.document(cx);
        assert_eq!(
            doc.skeletal_document().function_applications(HAPPY).count(),
            4
        );
        assert_eq!(doc.history_lengths(), (1, 0));
    });
}

#[gpui_kit::test]
fn scrubbing_call_output_updates_presented_pose_without_rebuilding_tracks(cx: &mut TestAppContext) {
    use super::super::canvas::common::present_motion;
    use zipzi_editor_core::{AnimationEvaluator, AnimationPreviewMode, MotionSelection};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scrub.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    let mut evaluator = AnimationEvaluator::default();
    let (bounds, projection) = h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .select_motion(
                    id,
                    MotionSelection {
                        clip_id: HAPPY.into(),
                        entry: None,
                    },
                )
                .unwrap();
            v.editor
                .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                .unwrap();
            v.editor
                .update_timeline_view(id, |s| {
                    s.time_range = (0., 2.);
                    s.snap = true;
                })
                .unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            present_motion(v, cx, &mut evaluator);
        });
        w.render_frame(cx);
        (
            w.find("function-plot-blink").bounds(),
            h.editor(cx).timeline_projection().unwrap(),
        )
    });
    let pos = |n: f32| {
        point(
            bounds.left() + bounds.size.width * (n / 60.),
            bounds.center().y,
        )
    };
    h.in_window(cx, |w, cx| {
        press(w, pos(20.), cx);
        slide(w, pos(25.), false, cx);
        w.press("escape", cx);
        release(w, pos(25.), cx);
        assert!(!h.editor(cx).animation().unwrap().is_scrubbing());
        w.render_frame(cx);
        press(w, pos(21.), cx);
        assert!(h.editor(cx).animation().unwrap().is_scrubbing());
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let n = notifications.clone();
    let guard = cx.update(|cx| cx.observe(&h.view, move |_, _| n.set(n.get() + 1)));
    for (frame, open) in [(24., 0.6), (30., 0.), (38., 0.8)] {
        h.in_window(cx, |w, cx| slide(w, pos(frame), false, cx));
        cx.run_until_parked();
        h.view.update(cx, |v, cx| {
            assert!(
                (v.editor.animation().unwrap().edit_time - frame / 30.).abs() < 0.00001,
                "frame {frame}, got {:?}, bounds {bounds:?}, error {:?}",
                v.editor.animation().unwrap().edit_time * 30.,
                v.feedback.error
            );
            assert!(Arc::ptr_eq(
                &v.editor.timeline_projection().unwrap(),
                &projection
            ));
            present_motion(v, cx, &mut evaluator);
            let shown = v.displayed_animation().unwrap().parameters[&eye];
            assert!((shown - open).abs() < 0.001, "{shown} at {frame}");
        });
        h.in_window(cx, |w, cx| w.render_frame(cx));
    }
    assert_eq!(notifications.get(), 0);
    drop(guard);
    h.in_window(cx, |w, cx| {
        release(w, pos(40.), cx);
        let e = &h.view.read(cx).editor;
        assert!(!e.animation().unwrap().is_scrubbing());
        assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn character_function_and_mesh_extraction_are_editable_in_modeling(cx: &mut TestAppContext) {
    use zipzi_core::function::{CHARACTER_INSTANCE, FunctionDef};
    const LID: &str = "54000000-0000-4000-8000-000000000022";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("controls.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    doc.set_preview_parameter(&eye, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let (binding, call_id) = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("function-control-create", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-add-surface").is_none());
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (1, 0));
        let model = doc.skeletal_document();
        let turn = model
            .function_calls(CHARACTER_INSTANCE)
            .next()
            .unwrap()
            .function_id
            .clone();
        show_drivers(w, cx);
        w.click(format!("control-add-{turn}"), cx);
        w.render_frame(cx);
        w.click(format!("control-bone-{LID}"), cx);
        w.render_frame(cx);
        assert!(w.find("function-add-surface").visible());
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("13", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (2, 0));
        let model = doc.skeletal_document();
        let graph = model.function_program().unwrap().graph();
        let FunctionDef::Composite(c) = &graph.functions[&turn] else {
            panic!()
        };
        let curve = c.calls[0].function_id.clone();
        let FunctionDef::Curve(body) = &graph.functions[&curve] else {
            panic!()
        };
        assert_eq!((body.initial.time, body.initial.value), (0.5, 13.));
        let call = model
            .function_calls(CHARACTER_INSTANCE)
            .find(|c| c.function_id == turn)
            .unwrap()
            .id
            .clone();
        show_drivers(w, cx);
        w.click(format!("open-call-{call}"), cx);
        w.render_frame(cx);
        let plot = w.find(format!("scalar-plot-{curve}")).bounds();
        let start = w
            .find(format!("scalar-key-{curve}-{}", body.initial.id))
            .bounds()
            .center();
        w.drag(start, start + point(plot.size.width / 4., px(0.)), cx);
        w.render_frame(cx);
        let doc = h.document(cx);
        let model = doc.skeletal_document();
        let FunctionDef::Curve(body) = model.function_definition(&curve).unwrap() else {
            panic!()
        };
        assert!((body.initial.time - 0.75).abs() < 0.003 && body.initial.value == 13.);
        let p = doc.parameter_timeline().unwrap();
        w.click(format!("function-tab-parameter/{}", p.context.axis.id), cx);
        w.render_frame(cx);
        w.click(format!("axis-row-{}", p.rows[0].binding), cx);
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("function-extract", cx);
        w.render_frame(cx);
        assert!(w.find("function-add-surface").visible());
        w.click("function-submit", cx);
        w.render_frame(cx);
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (4, 0));
        let model = doc.skeletal_document();
        let call = model
            .function_calls(CHARACTER_INSTANCE)
            .find(|a| a.function_id != turn)
            .unwrap();
        show_drivers(w, cx);
        w.click(format!("function-port-{}-{eye}", call.id), cx);
        w.render_frame(cx);
        w.click("argument-choice-0", cx);
        w.render_frame(cx);
        (p.rows[0].binding.clone(), call.id.clone())
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (5, 0));
        assert!(
            !doc.parameter_timeline()
                .unwrap()
                .rows
                .iter()
                .any(|r| r.binding == binding)
        );
        assert!(
            doc.skeletal_document()
                .function_calls(CHARACTER_INSTANCE)
                .any(|c| c.id == call_id && c.arguments[&eye].input().is_none())
        );
    });
}

#[gpui_kit::test]
fn function_editor_character_call_opens_motion_without_switching_layout(cx: &mut TestAppContext) {
    use zipzi_editor_core::LayoutTemplate;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mapping.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    doc.set_preview_parameter(&eye, 0.25).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        let tools = [
            "timeline-view",
            "timeline-flow",
            "function-add",
            "timeline-fit",
        ];
        let axis_bounds = tools.map(|id| w.find(id).bounds());
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-motion", cx);
        w.render_frame(cx);
        w.click("track-search", cx);
        w.input("blink", cx);
        w.render_frame(cx);
        w.double_click("map-54000000-0000-4000-8000-000000000003-true", cx);
        w.render_frame(cx);

        w.render_frame(cx);
        let doc = h.document(cx);
        let mapping = doc
            .parameter_timeline()
            .unwrap()
            .mapped_motions(&doc.skeletal_document())
            .remove(0);
        let id = mapping.call;
        assert!((mapping.seconds - 0.25).abs() < 1e-6);
        let tab = h.editor(cx).function_tabs()[0].definition.clone();
        assert!(
            w.try_find(format!("map-key-{id}-{}", mapping.tracks[0].track))
                .is_none()
        );
        w.click(format!("map-toggle-{id}"), cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (2, 0));
        w.click(format!("map-toggle-{id}"), cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (3, 0));
        w.double_click(format!("map-name-{id}"), cx);
        w.render_frame(cx);
        let source = w.find("function-source-bar").bounds();
        assert!(source.bottom() <= w.find("timeline-header").bounds().top());
        for (id, mut expected) in tools.into_iter().zip(axis_bounds) {
            expected.origin.y += source.size.height;
            assert_eq!(
                w.find(id).bounds(),
                expected,
                "{id} shifted within the toolbar"
            );
        }
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.workspace(), LayoutTemplate::Modeling);
        assert_eq!(editor.edit_target(), zipzi_editor_core::EditTarget::Motion);
        assert!((editor.animation().unwrap().edit_time - 0.25).abs() < 1e-6);
        w.click("function-context-toggle", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let parent = v.editor.parent_preview().unwrap();
            assert_eq!(parent.parent_values[&eye], 0.25);
            assert_eq!(parent.path, [id.clone()]);
            let doc = v.editor.active_id().unwrap();
            v.editor.seek_timeline(doc, 0.).unwrap();
            super::super::canvas::common::present_motion(
                v,
                cx,
                &mut zipzi_editor_core::AnimationEvaluator::default(),
            );
            assert_eq!(v.displayed_animation().unwrap().parameters[&eye], 0.25);
        });
        w.click(format!("function-tab-{tab}"), cx);
        w.render_frame(cx);
        w.click("timeline-view", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.character_input_cursor(), Some(0.25));
        assert_eq!(editor.document().unwrap().history_lengths(), (3, 0));
        let model = editor.document().unwrap().skeletal_document();
        let Some(zipzi_core::function::FunctionDef::Curve(curve)) = model
            .function_program()
            .unwrap()
            .definition(&mapping.driver)
        else {
            panic!()
        };
        let key = &curve.initial;
        let origin = w
            .find(format!("scalar-key-{}-{}", mapping.driver, key.id))
            .bounds()
            .center();
        let pos = |y| origin + point(px(0.), px(y));
        let seconds = |v: &crate::EditorView| {
            let doc = v.editor.document().unwrap();
            doc.parameter_timeline()
                .unwrap()
                .mapped_motions(&doc.skeletal_document())[0]
                .seconds
        };
        for cancel in [true, false] {
            press(w, origin, cx);
            w.render_frame(cx);
            assert!(!h.document(cx).has_pending_edit());
            let notifications = Rc::new(Cell::new(0));
            let counter = notifications.clone();
            let observer = cx.observe(&h.view, move |_, _| counter.set(counter.get() + 1));
            let before = h.document(cx).object_index();
            let mut previous = 0.25;
            for y in [4., 8.] {
                slide(w, pos(y), false, cx);
                w.render_frame(cx);
                h.view.update(cx, |v, _| {
                    let value = seconds(v);
                    assert!(value < previous, "{value} >= {previous}");
                    previous = value;
                    let pose = v
                        .editor
                        .preview()
                        .unwrap()
                        .scene
                        .modeling_rig_pose
                        .clone()
                        .unwrap();
                    assert!(
                        (pose.locals[0].rotation - value * 54.).abs() < 0.0001,
                        "{} at {value}",
                        pose.locals[0].rotation
                    );
                    assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0));
                });
            }
            drop(observer);
            assert_eq!(notifications.get(), 0);
            assert!(Arc::ptr_eq(&before, &h.document(cx).object_index()));
            if cancel {
                w.press("escape", cx);
            }
            release(w, pos(10.), cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                assert!(!v.editor.document().unwrap().has_pending_edit());
                if !cancel {
                    assert!(seconds(v) < previous);
                    assert_eq!(v.editor.document().unwrap().history_lengths(), (4, 0));
                    v.editor.execute(EditorCommand::Undo).unwrap();
                    v.redraw(cx);
                }
                assert_eq!(seconds(v), 0.25);
            });
            w.render_frame(cx);
        }
    });
}

#[gpui_kit::test]
fn function_editor_creates_blink_calls_with_independent_mappings(cx: &mut TestAppContext) {
    use zipzi_core::function::FunctionEdit;
    use zipzi_editor_core::{AnimationPreviewMode, MotionSelection};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    const IDLE: &str = "440fc326-bb8d-4cb9-a885-becc3f56bca9";
    const BLINK: &str = "54000000-0000-4000-8000-000000000003";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("empty.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    for clip in [HAPPY, IDLE] {
        let model = doc.skeletal_document();
        let edits = model
            .function_calls(clip)
            .map(|a| FunctionEdit::RemoveCall {
                owner: model.motion_source(clip).unwrap().function_id.clone(),
                call: a.id.clone(),
            })
            .collect();
        let plan = doc.plan_functions(edits).unwrap();
        doc.execute_function(&plan).unwrap();
        assert!(
            doc.skeletal_document()
                .function_calls(clip)
                .next()
                .is_none()
        );
    }
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.redraw(cx);
        });
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    for (clip, points) in [
        (
            HAPPY,
            &[(20, 0), (30, 10), (40, 0), (44, 0), (48, 10), (52, 0)][..],
        ),
        (IDLE, &[(0, 0), (20, 10), (40, 0)][..]),
    ] {
        h.in_window(cx, |w, cx| {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor
                    .select_motion(
                        id,
                        MotionSelection {
                            clip_id: clip.into(),
                            entry: None,
                        },
                    )
                    .unwrap();
                v.editor
                    .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                    .unwrap();
                v.show_panel(PanelKind::FunctionEditor, w, cx);
                v.redraw(cx);
            });
            w.render_frame(cx);
        });
        cx.run_until_parked();
        let id = h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click("function-add", cx);
            w.render_frame(cx);
            w.click("track-add-motion", cx);
            w.render_frame(cx);
            w.double_click(format!("function-add-{BLINK}"), cx);
            assert!(w.try_find("function-submit").is_none());
            w.render_frame(cx);
            let model = h.document(cx).skeletal_document();
            model.function_calls(clip).next().unwrap().id.clone()
        });
        cx.run_until_parked();
        for &(frame, sample) in points {
            h.in_window(cx, |w, cx| {
                h.view.update(cx, |v, cx| {
                    v.editor
                        .seek_timeline(v.editor.active_id().unwrap(), frame as f32 / 30.)
                        .unwrap();
                    v.redraw(cx);
                });
                w.render_frame(cx);
                w.click(format!("function-sample-{id}"), cx);
                w.press("cmd-a", cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
            h.in_window(cx, |w, cx| {
                w.input(&sample.to_string(), cx);
                w.press("enter", cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
        }
    }
    h.in_window(cx, |_, cx| {
        let doc = h.document(cx);
        let model = doc.skeletal_document();
        assert_eq!(doc.history_lengths(), (13, 0));
        for (clip, frame, value) in [
            (HAPPY, 30, 18.),
            (HAPPY, 40, 0.),
            (HAPPY, 48, 18.),
            (IDLE, 10, 9.),
            (IDLE, 20, 18.),
        ] {
            let pose = model.sample_motion_calls(clip, frame as f32 / 30.).unwrap();
            assert_eq!(pose[1].1.scalar(), Some(value));
        }
    });
}

#[gpui_kit::test]
fn character_link_edits_shared_control_in_one_history_step(cx: &mut TestAppContext) {
    use zipzi_core::function::CHARACTER_INSTANCE;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drive.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let smile = doc.skeletal_document().parameter_order()[1].clone();
    doc.set_preview_parameter(&smile, 0.25).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{smile}"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("control-link", cx);
        w.render_frame(cx);
        assert!(w.find("function-choices").visible());
        w.click(format!("control-custom-{eye}"), cx);
        w.render_frame(cx);
        assert!(w.try_find("link-preview").is_some());
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("popup-menu").is_none());
        for (field, value) in [("link-min", "1"), ("link-max", "0"), ("link-weight", "0.5")] {
            w.click(field, cx);
            w.render_frame(cx);
            w.press("cmd-a", cx);
            w.input(value, cx);
            w.render_frame(cx);
        }
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (0, 0));
        assert!(
            doc.skeletal_document()
                .function_applications(CHARACTER_INSTANCE)
                .all(|a| a.target.control_id().is_none())
        );
        let timeline = h.view.read(cx).dock.as_ref().unwrap().timeline.read(cx);
        let (inputs, review) = timeline.mapping_review(cx);
        assert_eq!(review, Ok("1 → 0.875"), "{inputs:?}");
        w.click("link-apply", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            assert_eq!(
                v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value,
                0.875,
                "{:?}",
                v.feedback.error
            );
            assert_eq!(v.editor.document().unwrap().history_lengths(), (1, 0));
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("control-link", cx);
        w.render_frame(cx);
        assert!(w.find("function-choices").visible());
        w.click(format!("control-link-{eye}-Overwrite-true"), cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
    });
    cx.run_until_parked();
    let value = |cx: &mut gpui_kit::App| {
        h.view.update(cx, |v, _| {
            v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value
        })
    };
    let app = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .function_applications(CHARACTER_INSTANCE)
            .find(|a| a.target.control_id().is_some())
            .unwrap()
            .id
            .clone()
    });
    for (id, text, expected) in [
        (format!("control-key-{app}"), "0.5", 0.5),
        (format!("control-weight-{app}-false"), "0.5", 0.75),
        (format!("control-weight-{app}-true"), "0.25", 0.875),
    ] {
        let keyed = id.ends_with("-true");
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            w.click(id, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            if keyed {
                w.render_frame(cx);
                w.click(format!("control-weight-{app}-curve"), cx);
                w.render_frame(cx);
            }
            w.press("cmd-a", cx);
            w.input(text, cx);
            w.press("enter", cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert_eq!(value(cx), expected, "{:?}", h.view.read(cx).feedback.error);
        });
    }
    h.in_window(cx, |w, cx| {
        w.click(format!("control-remove-{app}"), cx);
        w.render_frame(cx);
        assert_eq!(value(cx), 1.);
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(value(cx), 0.875);
    });
}

#[gpui_kit::test]
fn mapped_blink_has_a_separate_public_eye_output(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("link.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let smile = doc.skeletal_document().parameter_order()[1].clone();
    doc.set_preview_parameter(&smile, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{smile}"), cx);
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-motion", cx);
        w.render_frame(cx);
        w.click("track-search", cx);
        w.input("blink →", cx);
        w.render_frame(cx);
        w.double_click(
            format!("map-54000000-0000-4000-8000-000000000003-{eye}-false"),
            cx,
        );
        w.render_frame(cx);

        w.render_frame(cx);
        let doc = h.document(cx);
        let timeline = doc.parameter_timeline().unwrap();
        assert_eq!(doc.history_lengths(), (1, 0));
        assert_eq!(timeline.context.fixed[&eye], 0.5);
        let mapped = timeline.mapped_motions(&doc.skeletal_document());
        assert_eq!(mapped[0].source.control.as_ref(), Some(&eye));
        assert!(mapped[0].tracks.is_empty());
        let app = timeline.controls.unwrap().contributions[0]
            .application
            .clone();
        show_drivers(w, cx);
        assert!(w.try_find(format!("control-result-{app}")).is_some());
        w.find(format!("control-weight-{app}-false"));
        w.click(format!("weight-source-{app}"), cx);
        w.render_frame(cx);
        w.click(format!("weight-half-{app}"), cx);
        w.render_frame(cx);
        w.click("output-apply", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |_, cx| {
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (2, 0));
        let controls = doc.parameter_timeline().unwrap().controls.unwrap();
        let row = &controls.contributions[0];
        assert_eq!((row.before, row.weight, row.after), (1., Some(0.5), 0.75));
        h.view.update(cx, |v, _| {
            assert_eq!(
                v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value,
                0.75
            );
            v.editor.execute(EditorCommand::Undo).unwrap();
        });
        h.view.update(cx, |v, _| {
            assert_eq!(
                v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value,
                0.5
            );
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(
                v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value,
                1.
            );
        });
    });
}

#[gpui_kit::test]
fn joy_drag_updates_both_links_and_cancels_without_baking_results(cx: &mut TestAppContext) {
    joy_axis(false, cx);
}

#[gpui_kit::test]
fn function_editor_joy_axis_in_animation_layout(cx: &mut TestAppContext) {
    joy_axis(true, cx);
}

fn joy_axis(animation_layout: bool, cx: &mut TestAppContext) {
    const JOY: &str = "55000000-0000-4000-8000-000000000001";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/controls/joy-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let smile = doc.skeletal_document().parameter_order()[1].clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    let bounds = h.in_window(cx, |w, cx| {
        w.activate_window();
        if animation_layout {
            h.view.update(cx, |v, cx| {
                v.redraw(cx);
            });
            w.render_frame(cx);
            crate::workspace::choose_layout(w, "layout-default", cx);
            w.render_frame(cx);
        }
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{JOY}"), cx);
        w.render_frame(cx);
        if animation_layout {
            let e = &h.view.read(cx).editor;
            assert_eq!(e.edit_target(), zipzi_editor_core::EditTarget::Character);
            assert_eq!(e.workspace(), zipzi_editor_core::LayoutTemplate::Animation);
        }
        assert!(w.try_find("inspector-drivers").is_none());
        show_drivers(w, cx);
        w.find("parameter-ruler").bounds()
    });
    let pos = |f: f32| point(bounds.left() + bounds.size.width * f, bounds.center().y);
    let rows = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .rows
    });
    h.in_window(cx, |w, cx| {
        press(w, pos(0.), cx);
        slide(w, pos(0.5), false, cx);
        w.press("escape", cx);
        release(w, pos(0.5), cx);
        let t = h.document(cx).parameter_timeline().unwrap();
        assert_eq!((t.cursor, t.context.fixed[&eye]), (0., 1.));
        press(w, pos(0.), cx);
    });
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    for (f, s, e) in [(0.25, 0.2, 0.9), (0.75, 0.6, 0.7)] {
        h.in_window(cx, |w, cx| {
            slide(w, pos(f), false, cx);
            w.render_frame(cx);
            assert!(w.try_find("control-key-apply-HappyFace").is_some());
        });
        cx.run_until_parked();
        h.view.update(cx, |v, cx| {
            let doc = v.editor.document().unwrap();
            let axis = doc.parameter_timeline().unwrap();
            assert_eq!(axis.cursor, f);
            assert_eq!(
                (axis.context.fixed[&smile], axis.context.fixed[&eye]),
                (s, e)
            );
            assert!(Arc::ptr_eq(&rows, &axis.rows));
            assert_eq!(doc.history_lengths(), (0, 0));
            let panel = v.dock.as_ref().unwrap().parameters.read(cx);
            assert_eq!(panel.linked_value_in_test(&eye), Some(e));
            assert_eq!(panel.linked_value_in_test(&smile), Some(s));
            assert_eq!(
                panel
                    .row_input_in_test(JOY)
                    .read(cx)
                    .value()
                    .parse::<f32>()
                    .unwrap(),
                f
            );
            let frame = &v.editor.preview().unwrap().scene.runtime_frame;
            assert_eq!(
                (frame.parameters[1].value, frame.parameters[0].value),
                (s, e)
            );
        });
    }
    assert_eq!(notifications.get(), 0);
    drop(observe);
    h.in_window(cx, |w, cx| {
        release(w, pos(0.75), cx);
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{smile}"), cx);
        w.render_frame(cx);
        let t = h.document(cx).parameter_timeline().unwrap();
        assert_eq!((t.input_cursor, t.cursor), (0., 0.6));
        let r = w.find("parameter-ruler").bounds();
        let center = r.center();
        press(w, center, cx);
        w.press("escape", cx);
        release(w, center, cx);
        let t = h.document(cx).parameter_timeline().unwrap();
        assert_eq!((t.input_cursor, t.cursor), (0., 0.6));
        assert_eq!(t.context.fixed[&eye], 0.7);
    });
}

#[gpui_kit::test]
fn function_editor_switches_targets_and_tabs_inside_either_layout(cx: &mut TestAppContext) {
    use zipzi_editor_core::{EditTarget, LayoutTemplate, MotionSelection, ViewportKind};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let h = super::super::setup_function_document(cx, Document::open(&path).unwrap(), dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("edit-setup", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::Setup);
        w.click("edit-function", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::ChooseFunction);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .select_motion(
                    id,
                    MotionSelection {
                        clip_id: HAPPY.into(),
                        entry: None,
                    },
                )
                .unwrap();
            v.editor.seek_timeline(id, 48. / 30.).unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.workspace(), LayoutTemplate::Modeling);
        assert_eq!(
            editor.primary_viewport_binding().unwrap().kind,
            ViewportKind::Animation
        );
        w.click("timeline-view", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-open-blink").is_none());
        assert!(w.try_find(format!("function-curve-pace/{HAPPY}")).is_none());
        assert!(
            w.find("function-menu-blink").bounds().right()
                <= w.find("function-sample-blink").bounds().left()
        );
        w.click("function-menu-blink", cx);
        w.render_frame(cx);
        w.within("popup-menu").hover(0usize, cx);
        w.render_frame(cx);
        w.click("function-interval-stepped", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("function-submit").is_none());
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (1, 0));
            let model = doc.skeletal_document();
            assert_eq!(
                model.sample_motion_calls(HAPPY, 50. / 30.).unwrap()[1]
                    .1
                    .scalar(),
                Some(18.)
            );
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find("popup-menu").is_none());
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
        w.double_click("function-plot-blink", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).function_tabs().len(), 1);
        assert!(w.try_find("function-submit").is_some());
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-cancel", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            v.editor
                .seek_timeline(v.editor.active_id().unwrap(), 48. / 30.)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("function-sample-blink", cx);
        w.press("cmd-a", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.input("3.25", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        let sample = |w: &mut gpui_kit::Window| {
            w.within("function-sample-blink")
                .find_by_label("Blink · Source frame")
        };
        assert_eq!(sample(w).value(), Some("3.2"));
        w.click("function-sample-blink", cx);
        w.render_frame(cx);
        assert_eq!(sample(w).value(), Some("3.25"));
        w.press("escape", cx);
        w.render_frame(cx);
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.function_tabs().len(), 2);
        assert_eq!(editor.animation().unwrap().edit_time, 3.25 / 30.);
        let row = editor
            .timeline_rows()
            .unwrap()
            .iter()
            .find(|r| {
                matches!(
                    r.channel,
                    Some(zipzi_editor_core::TimelineChannelId::Property(
                        StateProperty::Parameter { .. }
                    ))
                )
            })
            .unwrap();
        let label = format!("timeline-label-{:?}", row.id);
        w.click(label, cx);
        w.render_frame(cx);
        for _ in 0..2 {
            w.press("k", cx);
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths(), (2, 0));
        }
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    use crate::headless_tests::animation::toggle_preview_effect;
    let (parent, tabs) = h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.workspace(), LayoutTemplate::Animation);
        assert_eq!(editor.animation().unwrap().edit_time, 3.25 / 30.);
        let tabs = editor.function_tabs();
        w.click("function-context-toggle", cx);
        w.render_frame(cx);
        let parent = h.editor(cx).parent_preview().unwrap();
        assert!(w.try_find("edit-result").is_none());
        assert_eq!(w.find("edit-function").label(), Some("Read-only parent"));
        h.view.update(cx, |v, _| {
            let doc = v.editor.active_id().unwrap();
            assert!(v.editor.read_only_preview());
            assert!(!v.editor.motion_head_editable());
            assert!(v.editor.begin_timeline_edit(doc, "read only").is_err());
            assert!(v.editor.create_timeline_motion(doc).is_err());
            assert!(v.editor.execute(EditorCommand::Undo).is_err());
        });
        assert_eq!(parent.parent_values["time"], 48. / 30.);
        assert_eq!(parent.inputs["time"], 3.25 / 30.);
        toggle_preview_effect(w, "animation-preview-motion-fades", cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::Result);
        assert_eq!(w.find("edit-function").label(), Some("Read-only preview"));
        assert!(w.try_find("edit-result").is_none());
        h.view.update(cx, |v, cx| {
            let editor = &mut v.editor;
            let doc = editor.active_id().unwrap();
            assert_eq!(
                editor.animation().unwrap().motion.as_ref().unwrap().clip_id,
                HAPPY
            );
            assert_eq!(editor.animation().unwrap().edit_time, 48. / 30.);
            editor.seek_timeline(doc, 0.).unwrap();
            assert!(editor.begin_timeline_edit(doc, "read only").is_err());
            v.redraw(cx);
        });
        w.render_frame(cx);
        (parent, tabs)
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        toggle_preview_effect(w, "animation-preview-motion-fades", cx);
        assert_eq!(h.editor(cx).parent_preview().unwrap(), parent);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 3.25 / 30.);
        w.click(format!("function-tab-{}", tabs[0].definition), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 48. / 30.);
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor
                .select_workspace_objects(
                    doc,
                    vec![zipzi_editor_core::ObjectRef::new(
                        zipzi_editor_core::ObjectKind::Bone,
                        "54000000-0000-4000-8000-000000000022",
                    )],
                )
                .unwrap();
            v.show_panel(PanelKind::Properties, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find("inspector-function-sources").is_none());
        w.click(format!("function-tab-{}", tabs[1].definition), cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, 3.25 / 30.);
        for tab in tabs.iter().rev() {
            w.click(format!("function-close-{}", tab.definition), cx);
            w.render_frame(cx);
        }
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.edit_target(), EditTarget::ChooseFunction);
        assert_eq!(editor.document().unwrap().history_lengths(), (1, 1));
    });
}

#[gpui_kit::test]
fn function_editor_samples_an_unregistered_source_from_library_and_character(
    cx: &mut TestAppContext,
) {
    use zipzi_core::function::{
        CHARACTER_INSTANCE, ControlDomain, FunctionArgument, FunctionEdit, FunctionValue, Unit,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("definition.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let plan = doc
        .plan_functions(vec![
            FunctionEdit::Create {
                id: "turn".into(),
                name: "Turn".into(),
                domain: ControlDomain {
                    minimum: 0.,
                    maximum: 1.,
                    default_value: 0.,
                    decimal_places: 2,
                    repeat: false,
                },
                unit: Unit::Control,
            },
            FunctionEdit::BoneKey {
                channel: zipzi_core::skeleton::BoneChannel::Rotation,
                owner: "turn".into(),
                bone: "54000000-0000-4000-8000-000000000022".into(),
                coordinate: 0.,
                value: 7.,
            },
            FunctionEdit::AddCall {
                owner: CHARACTER_INSTANCE.into(),
                id: "ear".into(),
                function: "turn".into(),
                arguments: vec![FunctionArgument {
                    port: "x".into(),
                    value: FunctionValue::Input { input: eye.clone() },
                }],
            },
            FunctionEdit::ApplyPreset {
                owner: CHARACTER_INSTANCE.into(),
                call: "ear".into(),
                source_instance: None,
                presets: None,
            },
        ])
        .unwrap();
    doc.execute_function(&plan).unwrap();
    doc.set_preview_parameter(&eye, 0.25).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert!(w.try_find("edit-choose-function").is_none());
        w.click("edit-function", cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Functions, w, cx)
        });
        w.render_frame(cx);
        let index = h
            .document(cx)
            .asset_index()
            .rows
            .iter()
            .position(|r| r.key == zipzi_editor_core::AssetKey::Definition("turn".into()))
            .unwrap();
        w.click(("workbench-asset", index), cx);
        w.render_frame(cx);
        w.find("definition-editor");
        w.click("definition-input-x", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("0.25", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.definition_view().unwrap().values["x"], 0.25);
        let call = editor
            .definition_samples(false)
            .unwrap()
            .remove(0)
            .1
            .path
            .remove(0);
        w.click(format!("definition-key-{call}"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("15", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        show_drivers(w, cx);
        w.click("open-call-ear", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert_eq!(editor.function_tabs().len(), 2);
        assert_eq!(editor.definition_view().unwrap().path, ["ear"]);
        assert!(
            editor
                .definition_samples(true)
                .unwrap()
                .iter()
                .any(|(_, s)| s.scalar() == Some(15.))
        );
        assert!(editor.timeline_projection().is_none());
        assert_eq!(editor.document().unwrap().history_lengths(), (2, 0));
        let model = editor.document().unwrap().skeletal_document();
        let program = model.function_program().unwrap();
        let Some(zipzi_core::function::FunctionDef::Composite(body)) = program.definition("turn")
        else {
            panic!()
        };
        let source = &body.calls[0].function_id;
        let Some(zipzi_core::function::FunctionDef::Curve(curve)) = program.definition(source)
        else {
            panic!()
        };
        let origin = w
            .find(format!("scalar-key-{source}-{}", curve.segments[0].end.id))
            .bounds()
            .center();
        let pos = |y| origin + point(px(0.), px(y));
        let value = |v: &crate::EditorView| {
            v.editor
                .definition_samples(true)
                .unwrap()
                .into_iter()
                .find_map(|(_, s)| s.scalar())
                .unwrap()
        };
        for cancel in [true, false] {
            press(w, origin, cx);
            w.render_frame(cx);
            assert!(!h.document(cx).has_pending_edit());
            let notifications = Rc::new(Cell::new(0));
            let counter = notifications.clone();
            let observer = cx.observe(&h.view, move |_, _| counter.set(counter.get() + 1));
            let before = h.document(cx).object_index();
            let mut previous = 15.;
            for y in [4., 8.] {
                slide(w, pos(y), false, cx);
                w.render_frame(cx);
                h.view.update(cx, |v, cx| {
                    let now = value(v);
                    assert!(now < previous, "{now} >= {previous}");
                    previous = now;
                    assert_eq!(v.editor.document().unwrap().history_lengths(), (2, 0));
                    super::super::canvas::common::present_motion(
                        v,
                        cx,
                        &mut zipzi_editor_core::AnimationEvaluator::default(),
                    );
                });
            }
            drop(observer);
            assert_eq!(notifications.get(), 0);
            assert!(Arc::ptr_eq(&before, &h.document(cx).object_index()));
            if cancel {
                w.press("escape", cx);
            }
            release(w, pos(10.), cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                assert!(!v.editor.document().unwrap().has_pending_edit());
                if !cancel {
                    assert!(value(v) < previous);
                    assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0));
                    v.editor.execute(EditorCommand::Undo).unwrap();
                    v.redraw(cx);
                }
                assert_eq!(value(v), 15.);
            });
            w.render_frame(cx);
        }
        crate::keybindings::reset(cx).unwrap();
        let area = w.find(format!("scalar-plot-{source}")).bounds();
        w.click(format!("scalar-key-{source}-{}", curve.initial.id), cx);
        w.render_frame(cx);
        for expected in [2, 1] {
            crate::headless_tests::slide_number_input::press_with_modifiers(
                w,
                origin,
                gpui_kit::Modifiers {
                    shift: true,
                    ..Default::default()
                },
                cx,
            );
            release(w, origin, cx);
            w.render_frame(cx);
            assert_eq!(
                h.editor(cx).call_key_selection().unwrap().keys.len(),
                expected
            );
        }
        let start = point(origin.x - px(14.), origin.y - px(3.));
        let end = origin + point(px(14.), px(9.));
        for cancel in [true, false] {
            crate::headless_tests::slide_number_input::press_with_modifiers(
                w,
                start,
                gpui_kit::Modifiers {
                    platform: cfg!(target_os = "macos"),
                    control: !cfg!(target_os = "macos"),
                    ..Default::default()
                },
                cx,
            );
            slide(w, origin, false, cx);
            w.render_frame(cx);
            slide(w, end, false, cx);
            w.render_frame(cx);
            if cancel {
                w.press("escape", cx);
            }
            release(w, end, cx);
            w.render_frame(cx);
            let expected = if cancel {
                &curve.initial.id
            } else {
                &curve.segments[0].end.id
            };
            assert_eq!(
                h.editor(cx).call_key_selection().unwrap().keys,
                [expected.clone()],
                "cancel={cancel} origin={origin:?} area={area:?}"
            );
            assert_eq!(h.document(cx).history_lengths(), (2, 1));
        }
        let at = |x| point(area.left() + area.size.width * x, area.center().y);
        crate::headless_tests::slide_number_input::press_with_modifiers(
            w,
            at(0.15),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        slide(w, at(0.28), true, cx);
        w.render_frame(cx);
        release(w, at(0.35), cx);
        w.render_frame(cx);
        let count = |v: &crate::EditorView| v.editor.call_key_selection().unwrap().keys.len();
        assert_eq!(count(h.view.read(cx)), 1);
        w.press("secondary-c", cx);
        w.press("secondary-a", cx);
        w.render_frame(cx);
        assert_eq!(count(h.view.read(cx)), 2);
        w.press("secondary-left", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).definition_view().unwrap().values["x"], 0.);
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.set_function_input(doc, "x", 0.5, false).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.press("secondary-v", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (3, 0));
        w.press("backspace", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            assert_eq!(v.editor.document().unwrap().history_lengths(), (4, 0));
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        let actor = editor
            .function_tabs()
            .iter()
            .find(|t| !t.active)
            .unwrap()
            .definition
            .clone();
        w.click(format!("function-tab-{actor}"), cx);
        w.render_frame(cx);
    });
    for (choice, value, count) in [(0, "0.4", 3), (1, "0.7", 4)] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            show_drivers(w, cx);
            w.click("function-port-ear-x", cx);
            w.render_frame(cx);
            w.click(format!("argument-choice-{choice}"), cx);
            w.render_frame(cx);
            assert!(w.try_find("function-inline").is_some());
            assert!(w.try_find("function-dialog").is_none());
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.click("function-value", cx);
            w.press("cmd-a", cx);
            w.input(value, cx);
            if choice == 0 {
                w.press("enter", cx);
            } else {
                w.click("function-submit", cx);
            }
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            let doc = editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (count, 0));
            let invalid = FunctionEdit::SetArgument {
                owner: CHARACTER_INSTANCE.into(),
                call: "ear".into(),
                argument: FunctionArgument {
                    port: "x".into(),
                    value: FunctionValue::Output {
                        call: "ear".into(),
                        output: "missing".into(),
                    },
                },
            };
            assert!(doc.plan_function(invalid).is_err());
            assert_eq!(doc.history_lengths(), (count, 0));
            show_drivers(w, cx);
            w.double_click("control-name-ear", cx);
            w.render_frame(cx);
            let editor = &h.view.read(cx).editor;
            assert_eq!(
                editor.definition_view().unwrap().values["x"],
                value.parse::<f32>().unwrap()
            );
            let actor = editor
                .function_tabs()
                .iter()
                .find(|t| !t.active)
                .unwrap()
                .definition
                .clone();
            w.click(format!("function-tab-{actor}"), cx);
            w.render_frame(cx);
        });
    }
}

#[gpui_kit::test]
fn function_editor_dragging_a_mapping_previews_and_commits_one_draft(cx: &mut TestAppContext) {
    drag_argument_curve(cx, false);
}

#[gpui_kit::test]
fn function_editor_dragging_a_handle_previews_and_commits_one_draft(cx: &mut TestAppContext) {
    drag_argument_curve(cx, true);
}

fn drag_argument_curve(cx: &mut TestAppContext, handle: bool) {
    use super::super::canvas::common::present_motion;
    use zipzi_editor_core::{AnimationEvaluator, MotionSelection};
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scrub.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    let mut evaluator = AnimationEvaluator::default();
    let time = if handle { 46. / 30. } else { 48. / 30. };
    let history = usize::from(handle);
    let origin = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .select_motion(
                    id,
                    MotionSelection {
                        clip_id: HAPPY.into(),
                        entry: None,
                    },
                )
                .unwrap();
            v.editor
                .update_timeline_view(id, |s| {
                    s.time_range = (0., 2.);
                    s.snap = true;
                })
                .unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("timeline-view", cx);
        w.render_frame(cx);
        if handle {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, time).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.click("function-menu-blink", cx);
            w.render_frame(cx);
            w.within("popup-menu").hover(0usize, cx);
            w.render_frame(cx);
            w.click("function-interval-bezier", cx);
            w.render_frame(cx);
            assert!(w.try_find("function-submit").is_none());
            w.render_frame(cx);
            return w
                .find(format!("function-handle-pace/{HAPPY}-1"))
                .bounds()
                .center();
        }
        w.find(format!("function-marker-blink-{}", (48f32 / 30.).to_bits()))
            .bounds()
            .center()
    });
    let initial = h.view.read_with(cx, |v, _| {
        v.editor
            .document()
            .unwrap()
            .skeletal_document()
            .sample_motion_calls(HAPPY, time)
            .unwrap()[0]
            .1
            .scalar()
            .unwrap()
    });
    let pos = |dy| origin + point(px(0.), px(dy));
    for cancel in [true, false] {
        h.in_window(cx, |w, cx| {
            press(w, origin, cx);
            w.render_frame(cx);
            let e = &h.view.read(cx).editor;
            assert_eq!(e.animation().unwrap().edit_time, time);
            assert!(e.timeline_edit().is_none());
        });
        cx.run_until_parked();
        let projection = h
            .view
            .read_with(cx, |v, _| v.editor.timeline_projection().unwrap());
        let notifications = Rc::new(Cell::new(0));
        let observed = notifications.clone();
        let guard =
            cx.update(|cx| cx.observe(&h.view, move |_, _| observed.set(observed.get() + 1)));
        let mut previous = initial;
        for dy in [7., 15.] {
            h.in_window(cx, |w, cx| {
                slide(w, pos(dy), false, cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
            h.view.update(cx, |v, cx| {
                let view = v.editor.timeline_document_view().unwrap();
                let value = view.model().sample_motion_calls(HAPPY, time).unwrap()[0]
                    .1
                    .scalar()
                    .unwrap();
                assert!(value > previous, "{value} <= {previous}");
                previous = value;
                assert!(v.editor.timeline_edit().is_some());
                assert!(Arc::ptr_eq(
                    &projection,
                    &v.editor.timeline_projection().unwrap()
                ));
                assert_eq!(v.editor.document().unwrap().history_lengths(), (history, 0));
                present_motion(v, cx, &mut evaluator);
                assert_eq!(v.displayed_animation().unwrap().parameters[&eye], value);
            });
        }
        cx.run_until_parked();
        drop(guard);
        assert_eq!(notifications.get(), 0);
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, pos(18.), cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                assert!(v.editor.timeline_edit().is_none());
                let doc = v.editor.document().unwrap();
                assert_eq!(doc.history_lengths(), (history + usize::from(!cancel), 0));
                let value = doc
                    .skeletal_document()
                    .sample_motion_calls(HAPPY, time)
                    .unwrap()[0]
                    .1
                    .scalar()
                    .unwrap();
                if cancel {
                    assert_eq!(value, initial);
                } else {
                    assert!(value > previous);
                    v.editor.execute(EditorCommand::Undo).unwrap();
                    assert_eq!(
                        v.editor
                            .document()
                            .unwrap()
                            .skeletal_document()
                            .sample_motion_calls(HAPPY, time)
                            .unwrap()[0]
                            .1
                            .scalar(),
                        Some(initial)
                    );
                    v.redraw(cx);
                }
            });
        });
    }
    if !handle {
        use crate::headless_tests::slide_number_input::press_with_modifiers;
        use gpui_kit::Modifiers;
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let bounds = w.find("function-plot-blink").bounds();
            let at = |frame: f32| {
                point(
                    bounds.left() + bounds.size.width * (frame / 60.),
                    bounds.center().y,
                )
            };
            let select = |w: &mut gpui_kit::Window, cx: &mut gpui_kit::App| {
                press_with_modifiers(
                    w,
                    at(42.),
                    Modifiers {
                        shift: true,
                        ..Default::default()
                    },
                    cx,
                );
                slide(w, at(49.), true, cx);
                w.render_frame(cx);
                release(w, at(50.), cx);
                w.render_frame(cx);
            };
            select(w, cx);
            press(w, at(48.), cx);
            slide(w, at(49.), false, cx);
            w.render_frame(cx);
            release(w, at(50.), cx);
            w.render_frame(cx);
            let times = |v: &crate::EditorView| {
                let model = v.editor.document().unwrap().skeletal_document();
                let Some(zipzi_core::function::FunctionDef::Curve(curve)) = model
                    .function_program()
                    .unwrap()
                    .definition(&format!("pace/{HAPPY}"))
                else {
                    panic!()
                };
                curve
                    .segments
                    .iter()
                    .map(|s| (s.end.time * 30.).round() as u32)
                    .collect::<Vec<_>>()
            };
            h.view.update(cx, |v, cx| {
                assert_eq!(times(v), [30, 40, 46, 50, 52]);
                assert_eq!(v.editor.document().unwrap().history_lengths(), (1, 0));
                v.editor.execute(EditorCommand::Undo).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            select(w, cx);
            crate::keybindings::reset(cx).unwrap();
            assert_eq!(h.editor(cx).call_key_selection().unwrap().keys.len(), 2);
            w.press("secondary-a", cx);
            assert_eq!(h.editor(cx).call_key_selection().unwrap().keys.len(), 6);
            h.view.update(cx, |v, _| {
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, 48. / 30.).unwrap();
            });
            for (shortcut, frame) in [("secondary-left", 44.), ("secondary-right", 48.)] {
                w.press(shortcut, cx);
                let editor = &h.view.read(cx).editor;
                assert_eq!(editor.call_key_selection().unwrap().keys.len(), 1);
                assert_eq!(editor.animation().unwrap().edit_time, frame / 30.);
            }
            select(w, cx);
            w.press("secondary-c", cx);
            w.press("backspace", cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                assert_eq!(times(v), [30, 40, 52]);
                v.editor.execute(EditorCommand::Undo).unwrap();
                assert_eq!(times(v), [30, 40, 44, 48, 52]);
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, 2. / 30.).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            w.press("secondary-v", cx);
            w.render_frame(cx);
            h.view.update(cx, |v, cx| {
                assert_eq!(times(v), [6, 20, 30, 40, 44, 48, 52]);
                let id = v.editor.active_id().unwrap();
                let before = v.editor.document().unwrap().history_lengths();
                assert!(v.editor.paste_timeline(id, None).is_err());
                assert_eq!(v.editor.document().unwrap().history_lengths(), before);
                v.editor.execute(EditorCommand::Undo).unwrap();
                assert_eq!(times(v), [30, 40, 44, 48, 52]);
                v.redraw(cx);
            });
        });
    }
}

#[gpui_kit::test]
fn function_editor_ruler_scrubs_a_definition_and_keeps_its_view(cx: &mut TestAppContext) {
    use zipzi_core::function::{ControlDomain, FunctionEdit, Unit};
    use zipzi_editor_core::{AnimationEvaluator, TimelineDisplayMode};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ruler.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let rotation = |x| FunctionEdit::BoneKey {
        channel: zipzi_core::skeleton::BoneChannel::Rotation,
        owner: "turn".into(),
        bone: "54000000-0000-4000-8000-000000000022".into(),
        coordinate: x,
        value: x,
    };
    let plan = doc
        .plan_functions(vec![
            FunctionEdit::Create {
                id: "turn".into(),
                name: "Turn".into(),
                domain: ControlDomain {
                    minimum: -30.,
                    maximum: 30.,
                    default_value: 0.,
                    decimal_places: 1,
                    repeat: false,
                },
                unit: Unit::Control,
            },
            rotation(-30.),
            rotation(30.),
        ])
        .unwrap();
    doc.execute_function(&plan).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let bounds = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.open_function_definition(doc, "turn").unwrap();
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find("timeline-search");
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).function_projection().unwrap().view.mode,
            TimelineDisplayMode::Overview
        );
        w.click("timeline-view", cx);
        w.render_frame(cx);
        w.find("parameter-ruler").bounds()
    });
    cx.run_until_parked();
    let at = |f| point(bounds.left() + bounds.size.width * f, bounds.center().y);
    let mut evaluator = AnimationEvaluator::default();
    let before = h
        .view
        .read_with(cx, |v, _| v.editor.document().unwrap().object_index());
    for cancel in [true, false] {
        h.in_window(cx, |w, cx| {
            press(w, at(0.5), cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        let changes = Rc::new(Cell::new(0));
        let seen = changes.clone();
        let watch = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
        for (f, x) in [(0.25, -15.), (0.625, 7.5)] {
            h.in_window(cx, |w, cx| {
                slide(w, at(f), false, cx);
                w.render_frame(cx);
                h.view.update(cx, |v, cx| {
                    assert_eq!(v.editor.function_projection().unwrap().cursor, x);
                    assert!(
                        (v.editor.definition_samples(false).unwrap()[0]
                            .1
                            .scalar()
                            .unwrap()
                            - x)
                            .abs()
                            < 0.0001
                    );
                    assert!(Arc::ptr_eq(
                        &before,
                        &v.editor.document().unwrap().object_index()
                    ));
                    super::super::canvas::common::present_motion(v, cx, &mut evaluator);
                });
            });
            cx.run_until_parked();
        }
        drop(watch);
        assert_eq!(changes.get(), 0);
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, at(0.75), cx);
            w.render_frame(cx);
            let e = &h.view.read(cx).editor;
            assert_eq!(
                e.definition_view().unwrap().values["x"],
                if cancel { 0. } else { 15. }
            );
            assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
        });
    }
    h.in_window(cx, |w, cx| {
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        let model = e.document().unwrap().skeletal_document();
        let program = model.function_program().unwrap();
        let Some(zipzi_core::function::FunctionDef::Composite(body)) = program.definition("turn")
        else {
            panic!()
        };
        let source = body.calls[0].function_id.clone();
        let Some(zipzi_core::function::FunctionDef::Curve(curve)) = program.definition(&source)
        else {
            panic!()
        };
        let first = curve.initial.id.clone();
        w.click(format!("scalar-key-{source}-{first}"), cx);
        w.render_frame(cx);
        w.click("timeline-view", cx);
        w.render_frame(cx);
        assert_eq!(h.editor(cx).call_key_selection().unwrap().keys, [first]);
        w.click("timeline-view-overview", cx);
        w.render_frame(cx);
        w.click(format!("scalar-plot-{source}"), cx);
        w.render_frame(cx);
        assert!(h.editor(cx).call_key_selection().is_none());
        assert_eq!(
            h.editor(cx).focused_function_curve().unwrap().source,
            source
        );
        w.click("parameter-ruler", cx);
        w.render_frame(cx);
        for _ in 0..2 {
            w.press("k", cx);
            w.render_frame(cx);
            let e = &h.view.read(cx).editor;
            assert_eq!(e.document().unwrap().history_lengths(), (2, 0));
            let model = e.document().unwrap().skeletal_document();
            let Some(zipzi_core::function::FunctionDef::Curve(curve)) =
                model.function_program().unwrap().definition(&source)
            else {
                panic!()
            };
            assert_eq!(curve.segments.len(), 2);
            assert_eq!(curve.segments[0].end.time, 0.);
            assert_eq!(curve.segments[0].end.value, 0.);
        }
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(h.document(cx).history_lengths(), (1, 1));
    });
}

#[gpui_kit::test]
fn function_editor_opens_tabs_and_returns_from_source_without_writing(cx: &mut TestAppContext) {
    use zipzi_editor_core::EditTarget;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/blink-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| v.redraw(cx));
        w.render_frame(cx);
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(h.editor(cx).edit_target(), EditTarget::ChooseFunction);
        let center = w.find("function-editor").bounds().center();
        for (button, target) in [
            ("edit-setup", EditTarget::Setup),
            ("edit-function", EditTarget::ChooseFunction),
        ] {
            w.click(button, cx);
            w.render_frame(cx);
            assert_eq!(h.editor(cx).edit_target(), target);
            let hint = w.find("function-start-hint").bounds().center();
            assert!((hint.x - center.x).abs() <= px(1.));
            assert!((hint.y - w.find("function-start").bounds().center().y).abs() <= px(1.));
            for key in ["start-assets", "start-parameters", "start-new-motion"] {
                assert!(w.try_find(key).is_none());
            }
            assert!(w.find("function-start").visible());
            assert!(w.try_find("function-open").is_none());
        }
        h.view.update(cx, |v, cx| {
            v.run_command(zipzi_editor_core::CommandId::SearchAssets, w, cx)
        });
        w.render_frame(cx);
        w.render_frame(cx);
        let index = h.document(cx).asset_index();
        let row = |name: &str| {
            (
                "workbench-asset",
                index.rows.iter().position(|r| r.name == name).unwrap(),
            )
        };
        let happy = row("Happy");
        assert!(w.find(row("Blink")).visible());
        w.click(happy, cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).current_function_name().as_deref(),
            Some("Happy")
        );
        assert!(w.try_find("function-start-hint").is_none());
        assert!(w.try_find("function-sample-readout").is_none());
    });
    // Dock beside the inspector to exercise the compact navigation and actions.
    h.in_window(cx, |w, c| {
        use gpui_kit::component::dock::{DockPlacement, InsertTarget, PanelId};
        let dock = h.view.read(c).dock.as_ref().unwrap();
        let area = dock.area.clone();
        let panel = PanelId::from(dock.timeline.entity_id());
        let info = PanelId::from(dock.properties.entity_id());
        let node = area
            .read(c)
            .layout(DockPlacement::Center)
            .unwrap()
            .find_panel_node(info)
            .unwrap();
        area.update(c, |area, c| {
            area.move_panel(
                panel,
                InsertTarget::Tabs {
                    node,
                    ix: None,
                    activate: true,
                },
                w,
                c,
            )
        });
        w.render_frame(c);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.find("function-add").visible());
        assert!(w.try_find("function-source-bar").is_none());
        w.double_click("function-label-blink", cx);
        w.render_frame(cx);
        let tabs = h.editor(cx).function_tabs();
        assert_eq!(tabs.len(), 2);
        assert!(tabs[0].previous && !tabs[0].active && tabs[1].active);
        assert_eq!(tabs[1].name, "Blink");
        assert!(
            w.find("function-source-bar").bounds().bottom()
                <= w.find("timeline-header").bounds().top()
        );
        w.click("function-back", cx);
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).current_function_name().as_deref(),
            Some("Happy")
        );
        h.view
            .update(cx, |v, cx| v.show_panel(PanelKind::Parameters, w, cx));
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.find("parameter-ruler");
        assert!(w.try_find("function-input-readout").is_none());
        let editor = &h.view.read(cx).editor;
        let tab = editor
            .function_tabs()
            .into_iter()
            .find(|tab| tab.active)
            .unwrap();
        assert!(w.find(format!("function-tab-{}", tab.definition)).visible());
        assert_eq!(editor.edit_target(), EditTarget::Character);
        assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn stage_functions_edit_activation_keys_and_detach_one_rig(cx: &mut TestAppContext) {
    use zipzi_editor_core::AnimationPreviewMode;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("strands.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/playback/strands-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let base = doc.skeletal_document();
    let add = base.expression_order()[0].clone();
    let entry = base.expression(&add).unwrap().entries[0].id.clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    cx.update(|cx| cx.set_reduce_motion(true));
    h.in_window(cx, |w, cx| {
        w.resize(gpui_kit::size(px(1540.), px(1120.)));
        w.activate_window();
        w.render_frame(cx);
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click(("animation-motion", 0usize), cx);
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor
                .set_animation_preview_mode(id, AnimationPreviewMode::Editing)
                .unwrap();
            v.editor.select_expression(id, add.clone()).unwrap();
            v.editor.open_expression(id, &add).unwrap();
            v.editor
                .update_function_view(id, |view| view.search = "Add".into())
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(format!("expression-curve-{entry}"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("function-submit").is_none());
        let set = |w: &mut gpui_kit::Window, cx: &mut gpui_kit::App, field: &str, value: &str| {
            w.click(field.to_owned(), cx);
            w.press("cmd-a", cx);
            w.input(value, cx);
        };
        let history = h.document(cx).history_lengths();
        w.click("activation-new", cx);
        w.render_frame(cx);
        w.click("activation-add-cancel", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), history);
        w.click("activation-new", cx);
        w.render_frame(cx);
        set(w, cx, "activation-add-time", "0.5");
        set(w, cx, "activation-add-value", "0.3");
        w.click("activation-add-save", cx);
        w.render_frame(cx);
        w.click(("activation-key", 1usize), cx);
        w.render_frame(cx);
        set(w, cx, "activation-value", "0.8");
        w.click("activation-save", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            let model = v.editor.document().unwrap().skeletal_document();
            let curve = model.expression_curve(&add, &entry).unwrap();
            assert_eq!(curve.segments.len(), 2);
            assert_eq!(
                curve.segments[1].end.id,
                base.expression_curve(&add, &entry).unwrap().segments[0]
                    .end
                    .id
            );
            assert_eq!(curve.segments[1].end.value, 0.8);
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(
                v.editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .expression_curve(&add, &entry)
                    .unwrap()
                    .segments
                    .len(),
                2
            );
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.editor.enter_setup(v.editor.active_id().unwrap()).unwrap();
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Physics, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(("physics-group-row", 1usize), cx);
        w.render_frame(cx);
        w.click("physics-detach-rig", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        let model = v.editor.document().unwrap().skeletal_document();
        assert!(model.physics_links().is_empty());
        assert_eq!(model.physics(), base.physics());
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .native_stage_graph()
                .unwrap(),
            base.native_stage_graph().unwrap()
        );
    });
}

#[gpui_kit::test]
fn function_editor_asset_search_and_shared_source_open_the_entry_motion(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    let (happy, blink) = h.in_window(cx, |w, cx| {
        h.view
            .update(cx, |v, cx| v.show_panel(PanelKind::Assets, w, cx));
        w.render_frame(cx);
        w.click("assets-filter", cx);
        w.render_frame(cx);
        w.click("assets-filter", cx);
        let entries = h.document(cx).asset_index();
        let index = |name: &str| entries.rows.iter().position(|r| r.name == name).unwrap();
        let uses = |name: &str| {
            entries
                .direct_count(entries.rows[index(name)].definition.as_ref().unwrap())
                .unwrap()
        };
        assert_eq!(uses("Happy"), 0);
        assert_eq!(uses("Blink"), 2);
        (index("Happy"), index("Blink"))
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("assets-search", cx);
        w.input("Blink", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find(("workbench-asset", happy)).is_none());
        let viewport = w.find("assets-list").bounds();
        let label = w.find(("workbench-asset", blink)).bounds();
        w.click(("workbench-asset", blink), cx);
        w.render_frame(cx);
        assert_eq!(w.find(("workbench-asset", blink)).bounds(), label);
        assert_eq!(w.find("assets-list").bounds(), viewport);
        assert!(w.find("function-editor").visible());
        let e = &h.view.read(cx).editor;
        assert_eq!(e.current_function_name().as_deref(), Some("Blink"));
        assert!(e.motion_caller().is_none());
        assert!(!e.animation().unwrap().playing);
        assert!(w.try_find("function-back").is_none());
        assert!(w.find("function-uses").visible());
        w.click("function-uses", cx);
        w.render_frame(cx);
        w.render_frame(cx);
        w.click("motion-entry-30000000-0000-4000-8000-000000000099", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.current_function_name().as_deref(), Some("Happy"));
        assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.double_click(("workbench-asset", blink), cx);
        assert_eq!(
            h.editor(cx).current_function_name().as_deref(),
            Some("Blink")
        );
        assert!(h.editor(cx).animation().unwrap().playing);
        h.view
            .update(cx, |v, _| v.editor.advance_animation_clock(0.1));
        assert!(h.editor(cx).animation().unwrap().time > 0.);
        w.double_click(("workbench-asset", blink), cx);
        let animation = h.editor(cx).animation().unwrap();
        assert!(animation.playing);
        assert_eq!(animation.time, 0.);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn eye_axis_isolates_geometry_and_keys_at_the_visible_coordinate(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/playback/joy-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    doc.set_preview_parameter("55000000-0000-4000-8000-000000000001", 1.)
        .unwrap();
    doc.set_preview_parameter(&eye, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        let axis = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        let preview = |cx: &mut gpui_kit::App| {
            h.view.update(cx, |v, _| {
                v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value
            })
        };
        assert_eq!(axis(cx).cursor, 0.3);
        assert!(w.try_find("control-name-HappyFace").is_none());
        w.click(format!("axis-row-{}", axis(cx).rows[0].binding), cx);
        w.render_frame(cx);
        let b = w.find("parameter-ruler").bounds();
        let xy = |x: f32| point(b.left() + x * b.size.width, b.center().y);
        press(w, xy(0.3), cx);
        for v in [0.4, 0.6, 0.5] {
            slide(w, xy(v), false, cx);
            w.render_frame(cx);
            assert_eq!(preview(cx), v);
            assert_eq!(axis(cx).input_cursor, 0.5);
            assert_eq!(axis(cx).linked_cursor, 0.3);
        }
        release(w, xy(0.5), cx);
        assert_eq!(axis(cx).selected, Some(0));
        assert_eq!(axis(cx).cell(0).unwrap().coordinates()[0].value, 0.5);
        w.press("k", cx);
        w.render_frame(cx);
        assert!(w.try_find("grid-cell-dialog").is_none());
        assert_eq!(
            axis(cx).rows[0].axes[0].keys,
            [0., 0.5, 1.],
            "{:?}",
            h.view.read(cx).feedback.error
        );
        w.click("axis-linked", cx);
        w.render_frame(cx);
        assert!(
            axis(cx).linked_preview,
            "{:?}",
            h.view.read(cx).feedback.error
        );
        assert_eq!(preview(cx), 0.3);
        assert!(axis(cx).cell(0).is_none());
        assert_eq!(
            w.find(format!("axis-key-{}", axis(cx).rows[0].binding))
                .disabled(),
            Some(true)
        );
        assert!(axis(cx).linked_preview);
        w.click("axis-shape", cx);
        w.render_frame(cx);
        assert_eq!(axis(cx).cursor, 0.3);
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(axis(cx).rows[0].axes[0].keys, [0., 1.]);
    });
}

#[gpui_kit::test]
fn linked_driver_weight_drags_one_draft_and_cancels_without_baking(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/playback/joy-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    doc.set_preview_parameter("55000000-0000-4000-8000-000000000001", 1.)
        .unwrap();
    doc.set_preview_parameter(&eye, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let weight = h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        w.click("axis-linked", cx);
        w.render_frame(cx);
        let a = h.document(cx).parameter_timeline().unwrap();
        assert!(a.linked_preview);
        let id = &a
            .controls
            .as_ref()
            .unwrap()
            .contributions
            .iter()
            .find(|c| c.parameter == eye)
            .unwrap()
            .application;
        format!("control-weight-{id}-false")
    });
    let value = |cx: &mut TestAppContext| {
        h.view.update(cx, |v, _| {
            v.editor.preview().unwrap().scene.runtime_frame.parameters[0].value
        })
    };
    for cancel in [true, false] {
        cx.run_until_parked();
        let origin = h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            let pt = w.find(weight.clone()).bounds().center();
            press(w, pt, cx);
            pt
        });
        let pos = |dx: f32| origin - point(px(dx), px(0.));
        let notifications = Rc::new(Cell::new(0));
        let n = notifications.clone();
        let guard = cx.update(|cx| cx.observe(&h.view, move |_, _| n.set(n.get() + 1)));
        for (dx, e) in [(80., 0.32), (160., 0.34), (400., 0.40)] {
            h.in_window(cx, |w, cx| {
                slide(w, pos(dx), false, cx);
                w.render_frame(cx);
                let field = w.within(weight.clone());
                let surface = field.find("slide-number-surface");
                assert_eq!(surface.bounds().center(), origin);
                assert_eq!(surface.value().unwrap().split_once('.').unwrap().1.len(), 1);
            });
            cx.run_until_parked();
            let v = value(cx);
            assert!(
                (v - e).abs() < 1e-5,
                "{v} expected {e} {:?}",
                h.view
                    .read_with(cx, |v, _| format!("{:?}", v.feedback.error))
            );
            h.view.read_with(cx, |v, _| {
                let doc = v.editor.document().unwrap();
                assert_eq!(doc.history_lengths(), (0, 0));
                assert!(doc.has_pending_edit());
                assert_eq!(doc.parameter_timeline().unwrap().input_cursor, 0.5);
            });
        }
        assert_eq!(notifications.get(), 0);
        drop(guard);
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, pos(400.), cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        assert!((value(cx) - if cancel { 0.3 } else { 0.4 }).abs() < 1e-5);
        h.view.read_with(cx, |v, _| {
            assert_eq!(
                v.editor.document().unwrap().history_lengths(),
                (usize::from(!cancel), 0)
            )
        });
    }
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
    });
    assert_eq!(value(cx), 0.3);
}

#[gpui_kit::test]
fn connections_jump_to_blink_and_preserve_parent_view(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        let before = h.editor(cx).function_view_state().unwrap().clone();
        w.click("timeline-flow", cx);
        w.render_frame(cx);
        assert!(w.try_find("timeline-graph").is_none());
        w.click("flow-open-blink", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.current_function_name().as_deref(), Some("Blink"));
        assert!((e.animation().unwrap().edit_time * 30. - 10.).abs() < 0.001);
        assert!(w.try_find("flow-node-blink").is_none());
        w.click("function-back", cx);
        w.render_frame(cx);
        assert!(w.try_find("flow-node-blink").is_some());
        w.click("flow-back", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.current_function_name().as_deref(), Some("Happy"));
        assert!((e.animation().unwrap().edit_time * 30. - 48.).abs() < 0.001);
        assert_eq!(e.function_view_state(), Some(&before));
        assert!(w.try_find("function-sample-blink").is_some());
    });
}

#[gpui_kit::test]
fn connections_toggle_call_and_local_outputs_independently(cx: &mut TestAppContext) {
    use zipzi_editor_core::TimelineRowId;
    let h = happy_fixture_at_48(
        cx,
        include_bytes!("../../../../fixtures/function/controls/joy-v53.zipzi"),
    );
    h.in_window(cx, |w, cx| {
        let before = h.editor(cx).function_view_state().unwrap().clone();
        let projection = h.editor(cx).timeline_projection().unwrap();
        let model = h.document(cx).skeletal_document();
        let outputs = model
            .function_applications(&projection.clip_id)
            .map(|app| format!("flow-node-{}", app.id))
            .collect::<Vec<_>>();
        assert_eq!(outputs.len(), 2);
        let local = projection
            .rows
            .iter()
            .find_map(|row| match &row.id {
                TimelineRowId::Channel(id) => Some(format!("flow-node-{id:?}")),
                _ => None,
            })
            .unwrap();
        w.click("timeline-flow", cx);
        w.render_frame(cx);
        w.find("flow-node-blink");
        for id in &outputs {
            w.find(id.clone());
        }
        let initial_x = w.find("flow-node-blink").bounds().left();
        for frame in [3., 48.] {
            h.view.update(cx, |v, cx| {
                let id = v.editor.active_id().unwrap();
                v.editor.seek_timeline(id, frame / 30.).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            assert_eq!(w.find("flow-node-blink").bounds().left(), initial_x);
            w.find(outputs[0].clone());
        }
        assert!(w.try_find(local.clone()).is_none());
        w.click("flow-local", cx);
        w.render_frame(cx);
        w.find(local.clone());
        w.find(outputs[0].clone());
        w.click("flow-node-blink", cx);
        w.render_frame(cx);
        for id in &outputs {
            assert!(w.try_find(id.clone()).is_none());
        }
        w.find(local.clone());
        w.click("flow-open-blink", cx);
        w.render_frame(cx);
        w.click("function-back", cx);
        w.render_frame(cx);
        w.find(local);
        assert!(w.try_find(outputs[0].clone()).is_none());
        w.click("flow-back", cx);
        w.render_frame(cx);
        let mut restored = h.editor(cx).function_view_state().unwrap().clone();
        restored.connection_branches = None;
        assert_eq!(before, restored);
    });
}

#[gpui_kit::test]
fn connections_follow_joy_upstream_and_downstream(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/playback/joy-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let ids = doc.skeletal_document().parameter_order().to_vec();
    let (eye, smile, joy) = (&ids[0], &ids[1], &ids[2]);
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.editor.open_character_axis(id, joy).unwrap();
            let mut input = v.editor.parameter_preview_input().unwrap();
            v.editor
                .apply_parameter_preview_input(
                    &mut input,
                    vec![(joy.clone(), 1.), (eye.clone(), 0.5)],
                )
                .unwrap();
            v.complete_preview_edit(Ok(()), cx);
            v.show_panel(PanelKind::FunctionEditor, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("timeline-flow", cx);
        w.render_frame(cx);
        for id in [
            joy.as_str(),
            "use-HappyFace",
            smile.as_str(),
            "use-NarrowEyes",
            eye.as_str(),
        ] {
            assert!(
                w.try_find(format!("flow-node-{id}")).is_some(),
                "missing {id}"
            );
        }
        w.click(format!("flow-node-{smile}"), cx);
        w.render_frame(cx);
        assert_eq!(
            &h.editor(cx)
                .active_inspection()
                .unwrap()
                .object()
                .unwrap()
                .id,
            smile
        );
        for id in ["use-HappyFace", "use-NarrowEyes"] {
            w.click(format!("flow-open-{id}"), cx);
            w.render_frame(cx);
            let e = &h.view.read(cx).editor;
            assert_eq!(e.definition_view().unwrap().path.last().unwrap(), id);
            w.click("function-source-return", cx);
            w.render_frame(cx);
            assert!(w.try_find("flow-node-use-HappyFace").is_some());
        }
        w.click(format!("flow-open-{eye}"), cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(
            &e.document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .context
                .axis
                .id,
            eye
        );
        assert!(w.try_find("function-flow").is_none());
        w.click("timeline-flow", cx);
        w.render_frame(cx);
        assert!(w.try_find("flow-node-use-HappyFace").is_some());
    });
}

#[gpui_kit::test]
fn relations_search_and_pin_do_not_retarget_the_workbench(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            let motion = v
                .editor
                .animation()
                .unwrap()
                .motion
                .as_ref()
                .unwrap()
                .clip_id
                .clone();
            v.editor
                .inspect_animation_resource(
                    id,
                    zipzi_editor_core::ObjectRef::new(
                        zipzi_editor_core::ObjectKind::Motion,
                        motion,
                    ),
                )
                .unwrap();
            v.show_panel(PanelKind::Relations, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("relations-pin", cx);
        w.render_frame(cx);
        assert!(w.try_find("relation-out-0").is_some());
        w.click("relations-search", cx);
        w.input("no-such-object-699", cx);
        w.render_frame(cx);
        assert!(w.try_find("relation-out-0").is_none());
        w.press("cmd-a", cx);
        w.press("backspace", cx);
        w.render_frame(cx);
        assert!(w.try_find("relation-out-0").is_some());
        w.click("relations-out", cx);
        w.render_frame(cx);
        assert!(w.try_find("relation-out-0").is_none());
        w.click("relations-out", cx);
        w.render_frame(cx);
        w.click("relations-pin", cx);
        w.render_frame(cx);
        let e = &h.view.read(cx).editor;
        assert_eq!(e.current_function_name().as_deref(), Some("Happy"));
        assert!((e.animation().unwrap().edit_time * 30. - 48.).abs() < 0.001);
    });
}

#[gpui_kit::test]
fn motion_add_draw_order_uses_current_value_without_a_second_dialog(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        let doc = h.document(cx);
        let history = doc.history_lengths();
        let model = doc.skeletal_document();
        let member = model
            .slot_order()
            .first()
            .or_else(|| model.mesh_order().first())
            .unwrap()
            .clone();
        let clip = h
            .view
            .read(cx)
            .editor
            .timeline_projection()
            .unwrap()
            .clip_id
            .clone();
        let orders = |doc: &Document| {
            doc.skeletal_document()
                .motion(&clip)
                .unwrap()
                .skeletal
                .as_ref()
                .map(|motion| motion.channels.draw_order.keys.clone())
                .unwrap_or_default()
        };
        let before = orders(&doc);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-property", cx);
        w.render_frame(cx);
        w.double_click(format!("add-order-{member}"), cx);
        w.render_frame(cx);
        assert!(w.try_find("function-add-surface").is_none());
        assert!(w.try_find("function-name").is_none());
        let doc = h.document(cx);
        assert_eq!(
            doc.history_lengths().0,
            history.0 + 1,
            "{:?}",
            h.view.read(cx).feedback.error
        );
        let keys = orders(&doc);
        let key = keys
            .iter()
            .find(|key| (key.time - 1.6).abs() < 0.001)
            .unwrap();
        if let Some(slot) = model.slot(&member) {
            assert_eq!(key.values.get(&member), Some(&slot.draw_order));
        } else {
            let value = model
                .mesh(&member)
                .unwrap()
                .draw_order
                .unwrap_or_default()
                .round() as i32;
            assert_eq!(key.mesh_values.get(&member), Some(&value));
        }
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(orders(&h.document(cx)).len(), before.len());
    });
}

#[gpui_kit::test]
fn motion_add_search_keys_a_new_channel_and_undo(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    let (channel, history) = h.in_window(cx, |w, cx| {
        let e = &h.view.read(cx).editor;
        let p = e.timeline_projection().unwrap();
        let ch = p
            .channels
            .iter()
            .find(|ch| {
                ch.tracks.is_empty()
                    && ch.editable
                    && ch.id.has_scalar_value()
                    && e.motion_field_command(&ch.id, None).is_ok()
            })
            .unwrap();
        let history = e.document().unwrap().history_lengths();
        let button = w.find("function-add").bounds();
        w.click("function-add", cx);
        w.render_frame(cx);
        assert!(w.try_find("popup-menu").is_none());
        assert!(w.find("function-add-dialog").visible());
        assert_eq!(w.find("function-add").bounds(), button);
        w.click("track-search", cx);
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-add-dialog").is_none());
        assert_eq!(h.document(cx).history_lengths(), history);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click(
            if matches!(
                ch.id,
                zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter { .. })
            ) {
                "track-add-parameter"
            } else {
                "track-add-property"
            },
            cx,
        );
        w.render_frame(cx);
        (ch.id.clone(), history)
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("track-search", cx);
        w.input("no-match-111", cx);
        w.render_frame(cx);
        assert!(w.try_find(("add-track", 0usize)).is_none());
        w.press("cmd-a", cx);
        w.press("backspace", cx);
        w.render_frame(cx);
        assert_eq!(w.find("function-add-submit").disabled(), Some(true));
        let search = w.find("track-search").bounds();
        let first = w.find(("add-track", 0usize)).bounds();
        let body = w.find("function-add-dialog").bounds();
        let scale = crate::ui::compact::scale(cx);
        assert!(search.top() - body.top() < px(8. * scale));
        assert!(first.top() >= search.bottom() && first.top() - search.bottom() < px(16. * scale));
        assert!(first.size.height <= px(23. * scale));
        w.click(("add-track", 0usize), cx);
        w.render_frame(cx);
        assert_ne!(w.find("function-add-submit").disabled(), Some(true));
        assert_eq!(h.document(cx).history_lengths(), history);
        w.click("track-search", cx);
        w.input("no-match-222", cx);
        w.render_frame(cx);
        assert_eq!(w.find("function-add-submit").disabled(), Some(true));
        w.press("cmd-a", cx);
        w.press("backspace", cx);
        w.render_frame(cx);
        w.press("down", cx);
        w.render_frame(cx);
        assert_ne!(w.find("function-add-submit").disabled(), Some(true));
        w.press("enter", cx);
        w.render_frame(cx);
        assert!(w.try_find("function-add-dialog").is_none());
        h.view.update(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            assert_eq!(
                doc.history_lengths().0,
                history.0 + 1,
                "{:?}",
                v.feedback.error
            );
            let timeline = v.editor.timeline_projection().unwrap();
            assert!(!timeline.channel(&channel).unwrap().tracks.is_empty());
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert!(
                v.editor
                    .timeline_projection()
                    .unwrap()
                    .channel(&channel)
                    .unwrap()
                    .tracks
                    .is_empty()
            );
        });
    });
}

#[gpui_kit::test]
fn scalar_definition_adds_inputs_and_operators_without_losing_the_slice(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smile.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("edit-function", cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Functions, w, cx)
        });
        w.render_frame(cx);
        let index = h
            .document(cx)
            .asset_index()
            .rows
            .iter()
            .position(|r| r.key == zipzi_editor_core::AssetKey::Definition("SmileResponse".into()))
            .unwrap();
        w.click(("workbench-asset", index), cx);
        w.render_frame(cx);
        w.find("function-inspector");
        assert!(w.try_find("object-properties").is_none());
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            let model = v.editor.document().unwrap().skeletal_document();
            v.editor
                .select_animation_parameter(doc, model.parameter_order()[0].clone())
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find("object-properties");
        assert!(w.try_find("function-inspector").is_none());
        let tab = h
            .editor(cx)
            .function_tabs()
            .into_iter()
            .find(|tab| tab.active)
            .unwrap();
        w.click(format!("function-tab-{}", tab.definition), cx);
        w.render_frame(cx);
        w.find("function-inspector");
        assert!(w.try_find("object-properties").is_none());
        w.click("definition-axis-strength", cx);
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("definition-add-input", cx);
        w.render_frame(cx);
        w.click("input-type-Weight", cx);
        w.render_frame(cx);
        assert!(w.find("function-add-surface").visible());
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-name", cx);
        w.press("cmd-a", cx);
        w.input("Detail", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        let current = editor.definition_view().unwrap();
        assert_eq!(current.axis.as_deref(), Some("strength"));
        assert_eq!(current.inputs.len(), 3);
        assert_eq!(current.inputs[2].name, "Detail");
        let parameter = current.inputs[2].id.clone();
        let model = h.document(cx).skeletal_document();
        let call = model
            .function_calls("character")
            .find(|c| c.id == "use-SmileResponse")
            .unwrap();
        assert!(matches!(
            call.arguments[&parameter],
            zipzi_core::function::Argument::Constant { value: 0.5, .. }
        ));
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("definition-add-operation", cx);
        w.render_frame(cx);
        assert!(w.find("function-choices").visible());
        w.click("operation-Control-0", cx);
        w.render_frame(cx);
        assert!(w.find("function-add-surface").visible());
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-name", cx);
        w.press("cmd-a", cx);
        w.input("Lift", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        let editor = &h.view.read(cx).editor;
        assert!(
            editor
                .definition_samples(false)
                .unwrap()
                .iter()
                .any(|(id, _)| id == "Lift")
        );
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.editor.execute(EditorCommand::Undo).unwrap();
            assert_eq!(v.editor.definition_view().unwrap().inputs.len(), 2);
            assert_eq!(
                v.editor.definition_view().unwrap().axis.as_deref(),
                Some("strength")
            );
            v.editor.execute(EditorCommand::Redo).unwrap();
            assert_eq!(v.editor.definition_view().unwrap().inputs.len(), 3);
            v.redraw(cx);
        });
    });
}

#[gpui_kit::test]
fn assign_two_outputs_and_replace_one_source_in_a_single_undo(cx: &mut TestAppContext) {
    assign_two_outputs(false, cx);
}

#[gpui_kit::test]
fn assign_two_outputs_in_animation_layout(cx: &mut TestAppContext) {
    assign_two_outputs(true, cx);
}

fn show_drivers(w: &mut gpui_kit::Window, cx: &mut gpui_kit::App) {
    if w.try_find("inspector-drivers").is_none() {
        w.click("parameter-drivers", cx);
        w.render_frame(cx);
    }
}

fn reveal_driver(w: &mut gpui_kit::Window, id: &'static str, cx: &mut gpui_kit::App) {
    show_drivers(w, cx);
    let inspector = w.find("inspector-drivers").bounds();
    let bounds = w.find(id).bounds();
    if bounds.bottom() > inspector.bottom() {
        w.scroll(
            "inspector-drivers",
            gpui_kit::ScrollDelta::Pixels(point(
                px(0.),
                inspector.bottom() - bounds.bottom() - px(6.),
            )),
            cx,
        );
        w.render_frame(cx);
    }
}

fn assign_two_outputs(animation_layout: bool, cx: &mut TestAppContext) {
    use zipzi_core::{document::ExpressionBlend, function::*};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smile.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let id = |name: &str| model.parameter_by_runtime_id(name).unwrap().id.clone();
    let smile = id("Smile");
    let cheek = id("Cheek");
    let eye = id("EyeOpen");
    let plan = doc
        .plan_functions(vec![
            FunctionEdit::RemoveControl {
                id: "apply-Cheek".into(),
            },
            FunctionEdit::AddCall {
                owner: CHARACTER_INSTANCE.into(),
                id: "prior".into(),
                function: "NarrowEyes".into(),
                arguments: vec![FunctionArgument {
                    port: "x".into(),
                    value: FunctionValue::Input {
                        input: smile.clone(),
                    },
                }],
            },
            FunctionEdit::ApplyControl {
                id: "apply-NarrowEyes".into(),
                call: "prior".into(),
                output: "gain".into(),
                parameter: eye.clone(),
                blend: ExpressionBlend::Multiply,
                weight: FunctionValue::Constant {
                    unit: Unit::Weight,
                    value: 1.,
                },
            },
        ])
        .unwrap();
    doc.execute_function(&plan).unwrap();
    // A rewire preview compares both published and proposed effective values.
    // The incoming eye value (0.5) is distinct from both of them.
    doc.set_preview_parameter(&id("Joy"), 1.).unwrap();
    doc.set_preview_parameter(&eye, 0.5).unwrap();
    let replacement = doc
        .plan_function(FunctionEdit::ApplyControl {
            id: "apply-NarrowEyes".into(),
            call: "use-SmileResponse".into(),
            output: "eyeRatio".into(),
            parameter: eye.clone(),
            blend: ExpressionBlend::Multiply,
            weight: FunctionValue::Constant {
                unit: Unit::Weight,
                value: 1.,
            },
        })
        .unwrap();
    assert_eq!(
        doc.planned_control_values(&replacement, "apply-NarrowEyes")
            .unwrap(),
        (0.3, 0.4)
    );
    drop(replacement);
    let prior = doc.skeletal_document().function_data().unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        if animation_layout {
            h.view.update(cx, |v, cx| v.redraw(cx));
            w.render_frame(cx);
            crate::workspace::choose_layout(w, "layout-default", cx);
            w.render_frame(cx);
        }
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{smile}"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    for cancel in [true, false] {
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            reveal_driver(w, "assign-outputs-use-SmileResponse", cx);
            w.click("assign-outputs-use-SmileResponse", cx);
            w.render_frame(cx);
            w.within("popup-menu").hover(0usize, cx);
            w.render_frame(cx);
            w.click("replace-eyeRatio-apply-NarrowEyes", cx);
            w.render_frame(cx);
            w.find("output-preview");
            if cancel {
                w.click("output-cancel", cx);
                w.render_frame(cx);
            }
            assert_eq!(h.document(cx).history_lengths(), (1, 0));
            assert_eq!(
                h.document(cx).skeletal_document().function_data().unwrap(),
                prior
            );
        });
        cx.run_until_parked();
    }
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        reveal_driver(w, "assign-outputs-use-SmileResponse", cx);
        w.click("assign-outputs-use-SmileResponse", cx);
        w.render_frame(cx);
        w.within("popup-menu").hover(1usize, cx);
        w.render_frame(cx);
        w.click(format!("assign-cheek-{cheek}-Overwrite"), cx);
        w.render_frame(cx);
        w.click("output-apply", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |_, cx| {
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (2, 0));
        let mut args = Arguments::from([(eye.clone(), 0.5), (id("Joy"), 1.)]);
        let frame = doc
            .skeletal_document()
            .apply_character_controls(&mut args)
            .unwrap()
            .unwrap();
        assert_eq!(frame.contributions.len(), 3);
        assert_eq!((args[&eye], args[&cheek]), (0.4, 0.4));
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(
            h.document(cx).skeletal_document().function_data().unwrap(),
            prior
        );
    });
}

#[gpui_kit::test]
fn smile_strength_updates_both_outputs_from_one_draft(cx: &mut TestAppContext) {
    smile_strength(false, cx);
}

#[gpui_kit::test]
fn smile_strength_in_animation_layout(cx: &mut TestAppContext) {
    smile_strength(true, cx);
}

fn smile_strength(animation_layout: bool, cx: &mut TestAppContext) {
    use zipzi_core::function::{Argument, CHARACTER_INSTANCE, Unit};
    const FIELD: &str = "argument-weight-17-use-SmileResponse-strength";
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smile.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let id = |name: &str| model.parameter_by_runtime_id(name).unwrap().id.clone();
    let eye = id("EyeOpen");
    let cheek = id("Cheek");
    let smile = id("Smile");
    let index = |id: &String| {
        model
            .parameter_order()
            .iter()
            .position(|p| p == id)
            .unwrap()
    };
    doc.set_preview_parameter(&id("Joy"), 1.).unwrap();
    doc.set_preview_parameter(&eye, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        if animation_layout {
            h.view.update(cx, |v, cx| v.redraw(cx));
            w.render_frame(cx);
            crate::workspace::choose_layout(w, "layout-default", cx);
            w.render_frame(cx);
        }
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{smile}"), cx);
        w.render_frame(cx);
        w.click("axis-linked", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    let check = |cx: &mut TestAppContext, strength: f32, pending, count| {
        h.view.update(cx, |v, cx| {
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.has_pending_edit(), pending, "{:?}", v.feedback.error);
            assert_eq!(doc.history_lengths(), (count, 0));
            let model = doc.skeletal_document();
            let call = model
                .function_calls(CHARACTER_INSTANCE)
                .find(|c| c.id == "use-SmileResponse")
                .unwrap();
            assert_eq!(
                call.arguments["strength"],
                Argument::Constant {
                    unit: Unit::Weight,
                    value: strength
                }
            );
            let axis = doc.parameter_timeline().unwrap();
            assert_eq!((axis.input_cursor, axis.cursor), (0., 0.8));
            let frame = &v.editor.preview().unwrap().scene.runtime_frame;
            let panel = v.dock.as_ref().unwrap().parameters.read(cx);
            for (id, expected) in [(&eye, 0.5 - 0.2 * strength), (&cheek, 0.8 * strength)] {
                let presented = frame.parameters[index(id)].value;
                assert!(
                    (presented - expected).abs() < 1e-5,
                    "{id} {presented} expected {expected}"
                );
                assert_eq!(axis.context.fixed[id], presented);
                assert_eq!(panel.linked_value_in_test(id), Some(presented));
            }
            axis.rows
        })
    };
    for cancel in [true, false] {
        let rows = check(cx, 0.5, false, 0);
        let origin = h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            reveal_driver(w, FIELD, cx);
            let origin = w.find(FIELD).bounds().center();
            press(w, origin, cx);
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            origin
        });
        let pos = |dx| origin + point(px(dx), px(0.));
        let notifications = Rc::new(Cell::new(0));
        let n = notifications.clone();
        let guard = cx.update(|cx| cx.observe(&h.view, move |_, _| n.set(n.get() + 1)));
        for (dx, k) in [(200., 0.75), (400., 1.)] {
            h.in_window(cx, |w, cx| {
                slide(w, pos(dx), false, cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
            assert!(Arc::ptr_eq(&rows, &check(cx, k, true, 0)));
        }
        assert_eq!(notifications.get(), 0);
        drop(guard);
        h.in_window(cx, |w, cx| {
            if cancel {
                w.press("escape", cx);
            }
            release(w, pos(400.), cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        check(
            cx,
            if cancel { 0.5 } else { 1. },
            false,
            usize::from(!cancel),
        );
    }
    h.view
        .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
    h.view.read_with(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (0, 1));
        let axis = doc.parameter_timeline().unwrap();
        assert_eq!(
            (axis.context.fixed[&eye], axis.context.fixed[&cheek]),
            (0.4, 0.4)
        );
    });
}

#[gpui_kit::test]
fn property_driver_review_retimes_blink_without_replacing_the_pace_curve(cx: &mut TestAppContext) {
    const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
    let h = happy_at_48(cx);
    for (action, button, before, after, count) in [
        ("time-half-blink", "output-cancel", 18., 18., 0),
        ("time-half-blink", "output-apply", 18., 9., 1),
        ("time-restore-blink", "output-apply", 9., 18., 2),
    ] {
        let rotation = |doc: &Document| {
            doc.skeletal_document()
                .sample_motion_calls(HAPPY, 48. / 30.)
                .unwrap()[1]
                .1
                .scalar()
                .unwrap()
        };
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click("function-menu-blink", cx);
            w.render_frame(cx);
            w.click(action, cx);
            w.render_frame(cx);
            w.find("output-preview");
            assert_eq!(rotation(h.document(cx)), before);
            w.click(button, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let doc = h.document(cx);
            assert_eq!(doc.history_lengths(), (count, 0));
            assert_eq!(rotation(doc), after);
            if count == 1 {
                w.double_click("function-label-blink", cx);
                w.render_frame(cx);
                assert_eq!(h.editor(cx).animation().unwrap().edit_time, 5. / 30.);
                w.click("function-back", cx);
                w.render_frame(cx);
                assert_eq!(h.editor(cx).animation().unwrap().edit_time, 48. / 30.);
            }
        });
    }
}

#[gpui_kit::test]
fn half_speed_uses_the_whole_parent_clock_before_clamping_to_the_child(cx: &mut TestAppContext) {
    let h = happy_at_48(cx);
    for action in ["time-source-blink-0", "time-half-blink"] {
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click("function-menu-blink", cx);
            w.render_frame(cx);
            w.click(action, cx);
            w.render_frame(cx);
            w.click("output-apply", cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
    }
    h.view.read_with(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (2, 0));
        let state = doc.skeletal_document();
        let program = state.function_program().unwrap();
        let owner = "motion/30000000-0000-4000-8000-000000000099";
        for (parent, child) in [(8., 4.), (16., 8.), (20., 10.), (48., 10.)] {
            let args = program
                .arguments_at(
                    owner,
                    &[("time".into(), parent / 30.)].into(),
                    &["blink".into()],
                )
                .unwrap();
            assert!(
                (args["time"] * 30. - child).abs() < 1e-5,
                "{parent}: {args:?}"
            );
        }
    });
}

#[gpui_kit::test]
fn secondary_input_through_two_mappings_shows_both_control_results(cx: &mut TestAppContext) {
    use zipzi_core::function::{CHARACTER_INSTANCE, FunctionValue, Unit};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smile.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let joy = doc
        .skeletal_document()
        .parameter_by_runtime_id("Joy")
        .unwrap()
        .id
        .clone();
    for unit in [Unit::Control, Unit::Weight] {
        let state = doc.skeletal_document();
        let binding = state
            .function_program()
            .unwrap()
            .argument_binding(CHARACTER_INSTANCE, "use-SmileResponse", "strength")
            .unwrap();
        let source = if unit == Unit::Control {
            FunctionValue::Input { input: joy.clone() }
        } else {
            binding.current.clone()
        };
        let plan = doc
            .plan_functions(binding.remap(source, unit, [0., 1.], [0., 1.]))
            .unwrap();
        doc.execute_function(&plan).unwrap();
    }
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{joy}"), cx);
        w.render_frame(cx);
        show_drivers(w, cx);
        w.find("assign-outputs-use-SmileResponse");
        w.find("control-result-apply-NarrowEyes");
        w.find("control-result-apply-Cheek");
    });
}

#[gpui_kit::test]
fn property_driver_weight_review_rejects_feedback_and_restores_an_explicit_base(
    cx: &mut TestAppContext,
) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smile.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let eye = model.parameter_by_runtime_id("EyeOpen").unwrap().id.clone();
    let joy = model.parameter_by_runtime_id("Joy").unwrap().id.clone();
    doc.set_preview_parameter(&joy, 0.5).unwrap();
    doc.set_preview_parameter(&eye, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        w.click("axis-linked", cx);
        w.render_frame(cx);
    });
    for (action, count, expected) in [
        (format!("weight-map-{eye}"), 0, 0.45),
        (format!("weight-map-{joy}"), 1, 0.475),
        ("weight-base-apply-NarrowEyes".into(), 2, 0.45),
    ] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            w.click("weight-source-apply-NarrowEyes", cx);
            w.render_frame(cx);
            w.click(action, cx);
            w.render_frame(cx);
            w.find("output-preview");
            w.click("output-apply", cx);
            w.render_frame(cx);
            if count == 0 {
                w.find("output-preview");
                w.click("output-cancel", cx);
                w.render_frame(cx);
            }
        });
        cx.run_until_parked();
        h.in_window(cx, |_, cx| {
            let doc = h.document(cx);
            assert_eq!(doc.history_lengths(), (count, 0));
            let axis = doc.parameter_timeline().unwrap();
            assert_eq!(axis.input_cursor, 0.5);
            assert!((axis.cursor - expected).abs() < 1e-5, "{}", axis.cursor);
        });
    }
}

fn weight_grid_view(cx: &mut TestAppContext) -> crate::headless_tests::Harness {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("grid.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/grid-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let eye = doc
        .skeletal_document()
        .parameter_by_runtime_id("EyeOpen")
        .unwrap()
        .id
        .clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{eye}"), cx);
        w.render_frame(cx);
        w.click("axis-linked", cx);
        w.render_frame(cx);
    });
    h
}

#[gpui_kit::test]
fn weight_grid_insert_y_and_edit_cell_by_sample_id(cx: &mut TestAppContext) {
    use zipzi_core::function::FunctionDef;
    let h = weight_grid_view(cx);
    let cells = |doc: &Document| {
        let state = doc.skeletal_document();
        let Some(FunctionDef::Table(grid)) = state.function_definition("eye-weight") else {
            panic!()
        };
        let layout = zipzi_core::function::GridLayout::new(&grid.axes);
        grid.scalar("value")
            .unwrap()
            .1
            .iter()
            .enumerate()
            .map(|(slot, &value)| zipzi_core::function::ScalarCell {
                samples: layout
                    .coordinates(slot)
                    .unwrap()
                    .map(|(_, s)| s.id.clone())
                    .collect(),
                value,
            })
            .collect::<Vec<_>>()
    };
    let before = cx.update(|cx| cells(h.document(cx)));
    let mut inserted = None;
    for (action, value, count, expected) in [
        (
            "weight-grid-insert-58000000-0000-4000-8000-000000000021",
            "0",
            1,
            0.3,
        ),
        ("weight-grid-cell-2", "0.5", 2, 0.5),
    ] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            w.click("weight-source-apply-NarrowEyes", cx);
            w.render_frame(cx);
            w.click(action, cx);
            w.render_frame(cx);
            w.click("function-value", cx);
            w.press("cmd-a", cx);
            w.input(value, cx);
            w.render_frame(cx);
            w.click("function-submit", cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let doc = h.document(cx);
            assert_eq!(doc.history_lengths(), (count, 0));
            let actual = cells(doc);
            assert_eq!(actual.len(), 6);
            assert_eq!(actual[2].value, expected);
            assert_eq!(&actual[4..], &before[2..]);
            assert_eq!(
                inserted.get_or_insert(actual[2].samples.clone()),
                &actual[2].samples
            );
        });
    }
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(cells(v.editor.document().unwrap())[2].value, 0.3);
        v.editor.execute(EditorCommand::Undo).unwrap();
    });
    assert_eq!(cx.update(|cx| cells(h.document(cx))), before);
}

#[gpui_kit::test]
fn weight_grid_review_axes_and_replace_source_atomically(cx: &mut TestAppContext) {
    use zipzi_core::function::{CHARACTER_INSTANCE, FunctionDef, FunctionValue};
    let h = weight_grid_view(cx);
    for (button, count) in [("output-cancel", 0), ("output-apply", 1)] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            w.click("weight-source-apply-NarrowEyes", cx);
            w.render_frame(cx);
            w.click("weight-grid-create", cx);
            w.render_frame(cx);
            for i in 0..2 {
                w.click(format!("weight-grid-axis-{i}"), cx);
                w.render_frame(cx);
                w.click(
                    format!(
                        "weight-grid-input-{i}-58000000-0000-4000-8000-0000000000{}0",
                        i + 1
                    ),
                    cx,
                );
                w.render_frame(cx);
            }
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            w.click(button, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| assert_eq!(h.document(cx).history_lengths(), (count, 0)));
    }
    let state = cx.update(|cx| h.document(cx).skeletal_document());
    let FunctionValue::Output { call, .. } = state
        .function_program()
        .unwrap()
        .weight_binding("apply-NarrowEyes")
        .unwrap()
        .current
    else {
        panic!()
    };
    assert_ne!(call, "eye-table");
    let c = state
        .function_calls(CHARACTER_INSTANCE)
        .find(|c| c.id == call)
        .unwrap();
    let Some(FunctionDef::Table(grid)) = state.function_definition(&c.function_id) else {
        panic!()
    };
    assert_eq!(grid.scalar("value").unwrap().1.len(), 4);
    for (axis, name) in grid.axes.iter().zip(["AngleX", "AngleY"]) {
        assert_eq!(
            c.arguments[&axis.id].input(),
            Some(state.parameter_by_runtime_id(name).unwrap().id.as_str())
        );
        assert_eq!(axis.samples[0].value, -30.);
        assert_eq!(axis.samples[1].value, 30.);
    }
    h.view
        .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
    assert!(
        cx.update(|cx| h.document(cx).skeletal_document())
            .function_definition(&c.function_id)
            .is_none()
    );
}

#[gpui_kit::test]
fn delta_mix_controls_one_binding_of_a_shared_table(cx: &mut TestAppContext) {
    use zipzi_core::BlendConstraintMix::{Minimum, Multiply};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/legacy/shared-table-v48.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.save(&dir.path().join("upgraded.zipzi")).unwrap();
    let model = doc.skeletal_document();
    let users = model.blend_binding_order();
    let first = &users[0];
    let second = &users[1];
    let table = &model.blend_binding(first).unwrap().key_table_id;
    assert_eq!(table, &model.blend_binding(second).unwrap().key_table_id);
    let axis = &model.blend_key_table(table).unwrap().parameter_id;
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{axis}"), cx);
        w.render_frame(cx);
        show_drivers(w, cx);
        w.click(format!("delta-mix-{second}"), cx);
        w.render_frame(cx);
        w.click(format!("delta-mode-{second}-Multiply"), cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (1, 0));
        let state = doc.skeletal_document();
        assert_eq!(state.blend_binding(first).unwrap().constraint_mix, Minimum);
        assert_eq!(
            state.blend_binding(second).unwrap().constraint_mix,
            Multiply
        );
        v.editor.execute(EditorCommand::Undo).unwrap();
        let restored = v.editor.document().unwrap().skeletal_document();
        assert_eq!(restored.blend_binding(second), model.blend_binding(second));
    });
}

#[gpui_kit::test]
fn constraint_input_can_be_the_first_call_on_an_imported_rig(cx: &mut TestAppContext) {
    use zipzi_core::skeleton::ConstraintChannel;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (mut doc, _) = Document::import_spine(&path).unwrap();
    let axis = doc.create_parameter(Default::default()).unwrap();
    let model = doc.skeletal_document();
    assert!(model.function_program().is_none());
    let spring = &model.skeletal_constraint_order()[0];
    let h = super::super::setup_function_document(cx, doc, tempfile::tempdir().unwrap());
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{axis}"), cx);
        w.render_frame(cx);
        assert!(
            w.try_find(format!("constraint-source-{spring}-Wind"))
                .is_none()
        );
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-constraint", cx);
        w.render_frame(cx);
        w.double_click(format!("constraint-source-{spring}-Wind"), cx);
        w.render_frame(cx);
        w.click(format!("constraint-map-{spring}-Wind"), cx);
        w.render_frame(cx);
        w.click("output-apply", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        h.view
            .update(cx, |v, cx| v.show_panel(PanelKind::Relations, w, cx));
        w.render_frame(cx);
        w.click("relations-search", cx);
        w.input(
            &crate::panels::timeline::constraint_channel_name(ConstraintChannel::Wind),
            cx,
        );
        w.render_frame(cx);
        w.find("relation-out-0");
    });
    h.view.update(cx, |v, _| {
        let state = v.editor.document().unwrap().skeletal_document();
        let values = zipzi_core::evaluation::sample_character_inputs(&state, |_| Some(0.25), None)
            .unwrap()
            .unwrap();
        assert_eq!(values.channels[spring][&ConstraintChannel::Wind], 0.25);
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert!(
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .function_program()
                .is_none()
        );
    });
}

#[gpui_kit::test]
fn constraint_input_picker_maps_slider_keys_and_restores_setup(cx: &mut TestAppContext) {
    use zipzi_core::skeleton::ConstraintChannel as C;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slider.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let state = doc.skeletal_document();
    let axis = &state.parameter_order()[0];
    let slider = &state.skeletal_constraint_order()[0];
    doc.set_preview_parameter(axis, 0.5).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{axis}"), cx);
        w.render_frame(cx);
    });
    let read = |doc: &Document| {
        zipzi_core::evaluation::sample_character_inputs(
            &doc.skeletal_document(),
            |_| Some(0.5),
            None,
        )
        .unwrap()
        .and_then(|m| m.channels.get(slider)?.get(&C::Time).copied())
    };
    for (action, count, expected) in [
        ("cancel", 0, Some(0.5)),
        ("restore", 1, None),
        ("map", 2, Some(0.5)),
        ("key", 3, Some(0.25)),
    ] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click("function-add", cx);
            w.render_frame(cx);
            w.click("track-add-constraint", cx);
            w.render_frame(cx);
            w.double_click(format!("constraint-source-{slider}-Time"), cx);
            w.render_frame(cx);
            let name = if action == "cancel" {
                "restore"
            } else {
                action
            };
            w.click(format!("constraint-{name}-{slider}-Time"), cx);
            w.render_frame(cx);
            if action == "key" {
                w.click("function-value", cx);
                w.press("cmd-a", cx);
                w.input("0.25", cx);
                w.render_frame(cx);
                w.click("function-submit", cx);
            } else {
                w.find("output-preview");
                w.click(
                    if action == "cancel" {
                        "output-cancel"
                    } else {
                        "output-apply"
                    },
                    cx,
                );
            }
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.view.read_with(cx, |v, _| {
            let doc = v.editor.document().unwrap();
            assert_eq!(doc.history_lengths(), (count, 0));
            use zipzi_editor_core::{ObjectKind, ObjectRef, ReferenceNode as N, ReferenceRole};
            let refs = doc.references();
            let parameter = N::Object(ObjectRef::new(ObjectKind::Parameter, axis));
            let constraint = N::Object(ObjectRef::new(ObjectKind::RigConstraint, slider));
            let bound = ReferenceRole::ConstraintInput(C::Time);
            assert_eq!(
                refs.outgoing(&parameter)
                    .iter()
                    .any(|r| r.node == constraint && r.roles.contains(&bound)),
                expected.is_some(),
                "{action}"
            );
            assert_eq!(
                refs.incoming(&constraint)
                    .iter()
                    .any(|r| r.node == parameter && r.roles.contains(&bound)),
                expected.is_some(),
                "{action}"
            );
            assert_eq!(read(doc), expected);
        });
    }
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(read(v.editor.document().unwrap()), Some(0.5));
    });
}

#[gpui_kit::test]
fn parameter_mapping_breath_blink_reset_and_undo(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("slider.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click("edit-setup", cx);
        w.render_frame(cx);
        w.within("canvas-zoom-toolbar")
            .click("physics-parameter-mapping", cx);
        w.render_frame(cx);
        assert!(w.find("object-property-breath_parameters").visible());
        w.click("auto-breath", cx);
        w.render_frame(cx);
    });
    for (key, n) in [("breath_period", "2"), ("breath_amplitude", "0.125")] {
        super::super::properties::fill(&h, &format!("property-input-{key}"), n, cx);
        h.in_window(cx, |w, cx| {
            w.press("enter", cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
    }
    h.view.update(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (2, 0));
        let model = doc.skeletal_document();
        assert_eq!(model.editor_state().breath_preset.unwrap().period, 2.);
        assert_eq!(model.breath_mapping().sample(|_| 0.5), 0.375);
        v.editor.execute(EditorCommand::Undo).unwrap();
        let model = v.editor.document().unwrap().skeletal_document();
        assert_eq!(model.breath_mapping().sample(|_| 0.5), 0.5);
    });
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("auto-blink", cx);
        w.render_frame(cx);
        assert!(w.try_find("property-input-breath_period").is_none());
    });
    super::super::properties::fill(&h, "property-input-blink_closing", "0.22", cx);
    h.in_window(cx, |w, cx| {
        w.press("enter", cx);
        w.render_frame(cx);
        assert_eq!(
            h.document(cx)
                .skeletal_document()
                .editor_state()
                .blink_timing
                .unwrap()
                .closing,
            0.22
        );
        super::super::properties::reveal(w, "auto-reset", cx);
        w.click("auto-reset", cx);
        w.render_frame(cx);
        let model = h.document(cx).skeletal_document();
        assert!(model.editor_state().blink_timing.is_none());
        assert_eq!(model.editor_state().breath_preset.unwrap().period, 2.);
    });
}

#[gpui_kit::test]
fn flow_wiring_drags_selects_disconnects_and_extracts(cx: &mut TestAppContext) {
    flow_wiring(false, cx);
}

#[gpui_kit::test]
fn flow_wiring_drags_in_animation_layout(cx: &mut TestAppContext) {
    flow_wiring(true, cx);
}

fn flow_wiring(animation_layout: bool, cx: &mut TestAppContext) {
    use zipzi_core::function::{FunctionDef, FunctionValue, Unit};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("smile.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let current = |doc: &Document| {
        doc.skeletal_document()
            .function_program()
            .unwrap()
            .argument_binding("SmileResponse", "cheek", "a")
            .unwrap()
            .current
    };
    let smile = FunctionValue::Input {
        input: "smile".into(),
    };
    h.in_window(cx, |w, cx| {
        w.activate_window();
        if animation_layout {
            h.view.update(cx, |v, cx| v.redraw(cx));
            w.render_frame(cx);
            crate::workspace::choose_layout(w, "layout-default", cx);
            w.render_frame(cx);
        }
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("edit-function", cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Functions, w, cx)
        });
        w.render_frame(cx);
        let index = h
            .document(cx)
            .asset_index()
            .rows
            .iter()
            .position(|r| r.key == zipzi_editor_core::AssetKey::Definition("SmileResponse".into()))
            .unwrap();
        w.click(("workbench-asset", index), cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click("timeline-flow", cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        assert!(
            h.view
                .read(cx)
                .editor
                .function_projection()
                .unwrap()
                .view
                .connections
        );
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let dest = w.find("flow-port-cheek-a").bounds().center();
        let weight = w.find("flow-input-strength").bounds().center();
        let start = w.find("flow-input-smile").bounds().center();
        for (source, valid, cancel) in [
            (start, true, true),
            (weight, false, false),
            (start, true, false),
        ] {
            w.render_frame(cx);
            press(w, source, cx);
            w.render_frame(cx);
            slide(w, source + point(px(5.), px(1.)), false, cx);
            w.render_frame(cx);
            assert!(cx.has_active_drag(), "{source:?} {valid} {cancel}");
            slide(w, dest, false, cx);
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            release(w, dest, cx);
            w.render_frame(cx);
            assert_eq!(w.try_find("output-preview").is_some(), valid);
            if cancel {
                w.click("output-cancel", cx);
                w.render_frame(cx);
                assert_eq!(h.document(cx).history_lengths(), (0, 0));
            }
        }
        w.click("output-apply", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(current(h.document(cx)), smile);
        w.click("flow-fixed-cheek-a", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("0.25", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        assert_eq!(
            current(h.document(cx)),
            FunctionValue::Constant {
                unit: Unit::Control,
                value: 0.25
            }
        );
        w.click("flow-source-menu-cheek-a", cx);
        w.render_frame(cx);
        w.press("down", cx);
        w.press("enter", cx);
        w.render_frame(cx);
        w.click("output-apply", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert_eq!(current(h.document(cx)), smile);
        h.view.update(cx, |v, cx| {
            for _ in 0..3 {
                v.editor.execute(EditorCommand::Undo).unwrap();
            }
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("flow-extract-narrow", cx);
        w.render_frame(cx);
        w.click("output-cancel", cx);
        w.render_frame(cx);
        w.click("flow-select-eyeRatio", cx);
        w.render_frame(cx);
        for button in ["flow-extract", "flow-upstream", "flow-extract"] {
            w.click(button, cx);
            w.render_frame(cx);
            assert!(w.try_find("output-preview").is_some());
        }
        w.click("output-apply", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let model = h.document(cx).skeletal_document();
        let Some(FunctionDef::Composite(outer)) = model.function_definition("SmileResponse") else {
            panic!()
        };
        assert_eq!(outer.calls.len(), 3);
        let Some(FunctionDef::Composite(inner)) =
            model.function_definition(&outer.calls[1].function_id)
        else {
            panic!()
        };
        assert_eq!(inner.calls.len(), 1);
        assert_eq!(inner.calls[0].id, "eyeRatio");
        assert!(inner.inputs.iter().all(|p| !p.domain.is_axis()));
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        if w.try_find("flow-upstream").is_some() {
            w.click("flow-select-eyeRatio", cx);
            w.render_frame(cx);
        }
        w.click("flow-extract", cx);
        w.render_frame(cx);
        w.click("output-apply", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let model = h.document(cx).skeletal_document();
        let Some(FunctionDef::Composite(body)) = model.function_definition("SmileResponse") else {
            panic!()
        };
        assert_eq!(body.calls.len(), 1);
        let call = &body.calls[0];
        w.click(format!("flow-enter-{}", call.id), cx);
        w.render_frame(cx);
        let view = h.view.read(cx).editor.definition_view().unwrap();
        assert_eq!(view.definition, call.function_id);
        assert_eq!(view.path, [call.id.clone()]);
        w.click("function-source-return", cx);
        w.render_frame(cx);
        assert_eq!(
            h.view.read(cx).editor.definition_view().unwrap().definition,
            "SmileResponse"
        );
        w.click("function-add-definition", cx);
        w.render_frame(cx);
        w.click(format!("add-definition-{}", call.function_id), cx);
        w.render_frame(cx);
        let model = h.document(cx).skeletal_document();
        let Some(FunctionDef::Composite(reused)) = model.function_definition("SmileResponse")
        else {
            panic!()
        };
        assert_eq!(reused.calls.len(), 2);
        assert_eq!(reused.calls[0].function_id, reused.calls[1].function_id);
        assert_ne!(reused.calls[0].arguments, reused.calls[1].arguments);
    });
}

#[gpui_kit::test]
fn value_only_definition_edits_raw_numbers_without_a_ruler(cx: &mut TestAppContext) {
    use zipzi_core::function::{Domain, FunctionEdit, Input, Unit};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("values.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/smile-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let plan = doc
        .plan_functions(vec![FunctionEdit::CreateComposite {
            id: "raw".into(),
            name: "Raw".into(),
            inputs: vec![Input {
                id: "amount".into(),
                name: "Amount".into(),
                domain: Domain::Value { unit: Unit::Ratio },
            }],
        }])
        .unwrap();
    doc.execute_function(&plan).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click("edit-function", cx);
        w.render_frame(cx);
        w.simulate_next_frame(cx);
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show_assets(zipzi_editor_core::AssetKind::Functions, w, cx)
        });
        w.render_frame(cx);
        let index = h
            .document(cx)
            .asset_index()
            .rows
            .iter()
            .position(|r| r.key == zipzi_editor_core::AssetKey::Definition("raw".into()))
            .unwrap();
        w.click(("workbench-asset", index), cx);
        w.render_frame(cx);
        assert!(
            h.view
                .read(cx)
                .editor
                .function_projection()
                .unwrap()
                .axis
                .is_none()
        );
        w.click("definition-input-amount", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-value", cx);
        w.press("cmd-a", cx);
        w.input("1.4", cx);
        w.click("function-submit", cx);
        w.render_frame(cx);
        assert_eq!(
            h.view.read(cx).editor.definition_view().unwrap().values["amount"],
            1.4
        );
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("definition-add-input", cx);
        w.render_frame(cx);
        w.click("input-value-Distance", cx);
        w.render_frame(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.click("function-submit", cx);
        w.render_frame(cx);
        h.view.update(cx, |v, _| {
            let e = &mut v.editor;
            let view = e.definition_view().unwrap();
            assert_eq!(
                view.inputs[1].domain,
                Domain::Value {
                    unit: Unit::Distance
                }
            );
            assert_eq!(view.values["amount"], 1.4);
            assert!(
                e.set_function_input(e.active_id().unwrap(), "amount", 0., true)
                    .is_err()
            );
            e.execute(EditorCommand::Undo).unwrap();
            let view = e.definition_view().unwrap();
            assert_eq!(view.inputs.len(), 1);
            assert_eq!(view.values["amount"], 1.4);
            assert!(view.axis.is_none());
        });
    });
}

#[gpui_kit::test]
fn expression_mapping_disconnects_one_entry_and_reconnects_both(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("happy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/properties/happy-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    let id = "60000000-0000-4000-8000-000000000010";
    let eye = "60000000-0000-4000-8000-000000000011";
    let cheek = "60000000-0000-4000-8000-000000000012";
    h.in_window(cx, |w, cx| {
        w.activate_window();
        crate::workspace::choose_layout(w, "layout-default", cx);
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.editor.select_expression(doc, id.into()).unwrap();
            v.editor
                .open_function_definition(doc, "SmileResponse")
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.find("function-inspector");
        assert!(w.try_find("object-properties").is_none());
        h.view.update(cx, |v, cx| {
            v.editor
                .open_expression(v.editor.active_id().unwrap(), id)
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(format!("expression-source-{eye}"), cx);
        w.render_frame(cx);
        w.click("expression-disconnect", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let model = h.document(cx).skeletal_document();
        let link = model.expression_calls(id).next().unwrap();
        assert!(!link.outputs.contains_key(eye));
        assert_eq!(link.outputs[cheek], "cheek");
        w.click(format!("expression-source-{cheek}"), cx);
        w.render_frame(cx);
        w.click("expression-function-SmileResponse", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.click(format!("expression-map-{eye}"), cx);
        w.render_frame(cx);
        w.click("expression-bind-apply", cx);
    });
    cx.run_until_parked();
    h.view.update(cx, |v, _| {
        let model = v.editor.document().unwrap().skeletal_document();
        assert_eq!(
            model.expression_calls(id).next().unwrap().outputs[eye],
            "eyeRatio"
        );
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            v.editor
                .document()
                .unwrap()
                .skeletal_document()
                .expression_calls(id)
                .next()
                .unwrap()
                .outputs
                .len(),
            1
        );
    });
}

#[gpui_kit::test]
fn weight_grid_move_delete_and_reorder_preview_the_published_slices(cx: &mut TestAppContext) {
    use zipzi_core::function::{FunctionDef, SampleTable};
    let h = weight_grid_view(cx);
    let grid = |doc: &Document| -> SampleTable {
        let model = doc.skeletal_document();
        let Some(FunctionDef::Table(grid)) = model.function_definition("eye-weight") else {
            panic!()
        };
        grid.clone()
    };
    let before = cx.update(|cx| grid(h.document(cx)));
    let x = before.axes[0].id.clone();
    let y = before.axes[1].id.clone();
    for (action, axis, input, button, count) in [
        ("insert", &x, Some("0"), "function-cancel", 0),
        ("insert", &x, Some("0"), "function-submit", 1),
        ("insert", &y, Some("0"), "function-submit", 2),
        ("reorder", &y, None, "output-cancel", 2),
        ("reorder", &y, None, "output-apply", 3),
        ("move", &x, Some("2 = 10"), "function-submit", 4),
        ("delete", &x, Some("2"), "function-submit", 5),
    ] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            w.click("weight-source-apply-NarrowEyes", cx);
            w.render_frame(cx);
            w.click(format!("weight-grid-{action}-{axis}"), cx);
            w.render_frame(cx);
            if let Some(value) = input {
                w.click(
                    if action == "insert" {
                        "function-value"
                    } else {
                        "function-name"
                    },
                    cx,
                );
                w.press("cmd-a", cx);
                w.input(value, cx);
                w.render_frame(cx);
            }
            w.click(button, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            let doc = h.document(cx);
            assert_eq!(doc.history_lengths(), (count, 0), "{action}");
            let g = grid(doc);
            if count == 0 {
                assert_eq!(g, before);
            }
            if count >= 3 {
                assert_eq!(g.axes[0].id, y);
                if count < 5 {
                    assert_eq!(g.scalar("value").unwrap().1[6], 0.2);
                    assert!((g.scalar("value").unwrap().1[4] - 0.4).abs() < 1e-6);
                    assert_eq!(
                        g.axes[1].samples[1].value,
                        if count == 4 { 10. } else { 0. }
                    );
                } else {
                    assert_eq!(g.scalar("value").unwrap().1.len(), 6);
                    assert_eq!(g.scalar("value").unwrap().1[3], 0.2);
                }
            }
        });
    }
    h.view.update(cx, |v, _| {
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(
            grid(v.editor.document().unwrap()).axes[1].samples[1].value,
            10.
        );
        v.editor.execute(EditorCommand::Redo).unwrap();
        assert_eq!(
            grid(v.editor.document().unwrap())
                .scalar("value")
                .unwrap()
                .1
                .len(),
            6
        );
    });
}

#[gpui_kit::test]
fn weight_grid_continued_edits_publish_one_draft(cx: &mut TestAppContext) {
    use zipzi_core::function::FunctionDef;
    let h = weight_grid_view(cx);
    let grid = |doc: &Document| {
        let model = doc.skeletal_document();
        let Some(FunctionDef::Table(grid)) = model.function_definition("eye-weight") else {
            panic!()
        };
        grid.clone()
    };
    let old = cx.update(|cx| grid(h.document(cx)));
    let x = &old.axes[0].id;
    let y = &old.axes[1].id;
    for confirm in [false, true] {
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            show_drivers(w, cx);
            w.click("weight-source-apply-NarrowEyes", cx);
            w.render_frame(cx);
            w.click(format!("weight-grid-insert-{x}"), cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        for action in [
            format!("weight-grid-insert-{y}"),
            format!("weight-grid-reorder-{y}"),
        ] {
            h.in_window(cx, |w, cx| {
                w.render_frame(cx);
                w.click("weight-grid-continue", cx);
                w.render_frame(cx);
                w.click(action, cx);
                w.render_frame(cx);
            });
            cx.run_until_parked();
        }
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert_eq!(grid(h.document(cx)), old);
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            w.click(
                if confirm {
                    "output-apply"
                } else {
                    "output-cancel"
                },
                cx,
            );
            w.render_frame(cx);
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert_eq!(h.document(cx).history_lengths(), (usize::from(confirm), 0));
            if !confirm {
                assert_eq!(grid(h.document(cx)), old);
            }
        });
    }
    h.view.update(cx, |v, _| {
        let new = grid(v.editor.document().unwrap());
        assert_eq!(&new.axes[0].id, y);
        let values = new.scalar("value").unwrap().1;
        assert_eq!(values.len(), 9);
        for (row, expected) in values
            .iter()
            .zip([0., 0.3, 0.6, 0.1, 0.4, 0.7, 0.2, 0.5, 0.8])
        {
            assert!((row - expected).abs() < 1e-6);
        }
        v.editor.execute(EditorCommand::Undo).unwrap();
        assert_eq!(grid(v.editor.document().unwrap()), old);
        v.editor.execute(EditorCommand::Redo).unwrap();
        assert_eq!(grid(v.editor.document().unwrap()), new);
    });
}

#[gpui_kit::test]
fn weight_grid_changing_linked_preview_discards_the_candidate(cx: &mut TestAppContext) {
    let h = weight_grid_view(cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        show_drivers(w, cx);
        w.click("weight-source-apply-NarrowEyes", cx);
        w.render_frame(cx);
        w.click(
            "weight-grid-insert-58000000-0000-4000-8000-000000000021",
            cx,
        );
        w.render_frame(cx);
        w.find("weight-grid-continue");
    });
    cx.run_until_parked();
    for mode in ["axis-shape", "axis-linked"] {
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            w.click(mode, cx);
            w.render_frame(cx);
        });
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            assert!(w.try_find("function-inline").is_none());
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
        });
    }
}

#[gpui_kit::test]
fn weight_grid_selection_change_invalidates_non_mesh_preview(cx: &mut TestAppContext) {
    let h = weight_grid_view(cx);
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        show_drivers(w, cx);
        w.click("weight-source-apply-NarrowEyes", cx);
        w.render_frame(cx);
        w.click(
            "weight-grid-insert-58000000-0000-4000-8000-000000000021",
            cx,
        );
        w.render_frame(cx);
        w.find("weight-grid-continue");
    });
    cx.run_until_parked();
    h.view.update(cx, |v, cx| {
        let doc = v.editor.document().unwrap();
        let before = doc.parameter_timeline().unwrap();
        assert!(before.selected.is_none());
        let model = doc.skeletal_document();
        let id = &model.parameter_by_runtime_id("AngleX").unwrap().id;
        let parameter =
            zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::Parameter, id);
        v.editor
            .select_workspace_objects(v.editor.active_id().unwrap(), vec![parameter])
            .unwrap();
        let after = v.editor.document().unwrap().parameter_timeline().unwrap();
        assert!(after.selected.is_none());
        assert_ne!(before.source(), after.source());
        v.redraw(cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("function-inline").is_none());
        let doc = h.document(cx);
        assert_eq!(doc.history_lengths(), (0, 0));
        let model = doc.skeletal_document();
        let Some(zipzi_core::function::FunctionDef::Table(grid)) =
            model.function_definition("eye-weight")
        else {
            panic!("missing weight grid")
        };
        assert_eq!(grid.scalar("value").unwrap().1.len(), 4);
    });
}

#[gpui_kit::test]
fn slot_mapping_preview_cancel_apply_and_undo(cx: &mut TestAppContext) {
    use zipzi_core::function::{CHARACTER_INSTANCE, StepTarget};
    use zipzi_editor_core::ObjectKind;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/sequence.json");
    let (mut doc, _) = Document::import_spine(&path).unwrap();
    let plan = doc
        .plan_parameter_object_creation(ObjectKind::Parameter, "EyeOpen".into(), &[])
        .unwrap();
    let axis = doc
        .execute_organization_authoring(&plan)
        .unwrap()
        .suggested_selection[0]
        .id
        .clone();
    let hide = doc
        .skeletal_document()
        .skeletal_motion_by_name("hide")
        .unwrap()
        .id
        .clone();
    let h = super::super::setup_function_document(cx, doc, tempfile::tempdir().unwrap());
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{axis}"), cx);
        w.render_frame(cx);
        let history = h.document(cx).history_lengths();
        for apply in [false, true] {
            w.click("function-add", cx);
            w.render_frame(cx);
            w.click("track-add-motion", cx);
            w.render_frame(cx);
            w.click("track-search", cx);
            w.input("hide", cx);
            w.render_frame(cx);
            w.click(format!("map-{hide}-false"), cx);
            w.render_frame(cx);
            assert!(w.find("function-add-surface").visible());
            w.click(("map-output", 0usize), cx);
            w.render_frame(cx);
            w.click(("map-output", 0usize), cx);
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths(), history);
            w.click(if apply { "map-confirm" } else { "map-cancel" }, cx);
            w.render_frame(cx);
            let doc = h.document(cx);
            assert_eq!(
                doc.skeletal_document()
                    .function_applications(CHARACTER_INSTANCE)
                    .any(|a| matches!(a.target.selection(), Some(StepTarget::Attachment { .. }))),
                apply
            );
            if !apply {
                assert_eq!(h.document(cx).history_lengths(), history);
            }
        }
        assert_eq!(h.document(cx).history_lengths().0, history.0 + 1);
        h.view
            .update(cx, |v, _| v.editor.execute(EditorCommand::Undo).unwrap());
        assert_eq!(h.document(cx).history_lengths().0, history.0);
    });
}

#[gpui_kit::test]
fn add_parameter_property_and_shift_key_with_grid(cx: &mut TestAppContext) {
    use zipzi_core::function::FunctionDef;
    use zipzi_editor_core::ParameterDraft;
    let (mut doc, dir) = crate::test_fixture::sample_document_with_binding(true).unwrap();
    let axis = doc.parameters()[0].id.clone();
    let smile = doc
        .create_parameter(ParameterDraft {
            name: "Smile".into(),
            runtime_id: "ParamSmile".into(),
            ..Default::default()
        })
        .unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{axis}"), cx);
        w.render_frame(cx);
        w.click("function-add", cx);
        w.render_frame(cx);
        assert!(w.find("track-search").visible());
        w.click("track-add-parameter", cx);
        w.render_frame(cx);
        w.click(("add-property", 0usize), cx);
        w.render_frame(cx);
        w.click("function-add-submit", cx);
        w.render_frame(cx);
        let view = h.document(cx).parameter_timeline().unwrap();
        assert_eq!(view.properties.len(), 1);
        let row = &view.properties[0];
        assert_eq!(
            row.property.channel,
            zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter {
                parameter: smile
            })
        );
        let property = format!("property-row-{}", row.application);
        let key = format!("property-key-{}", row.application);
        assert_eq!(w.find(property.clone()).selected(), Some(true));
        let key_count = |cx: &gpui_kit::App| {
            let model = h.document(cx).skeletal_document();
            let Some(FunctionDef::Curve(c)) =
                model.function_program().unwrap().definition(&row.source)
            else {
                panic!()
            };
            1 + c.segments.len()
        };
        assert_eq!(key_count(cx), 1);
        w.click(key.clone(), cx);
        w.render_frame(cx);
        w.click("grid-remove-cancel", cx);
        w.render_frame(cx);
        assert_eq!(key_count(cx), 1);
        w.click(key.clone(), cx);
        w.render_frame(cx);
        w.click("grid-remove-confirm", cx);
        w.render_frame(cx);
        assert!(
            h.document(cx)
                .parameter_timeline()
                .unwrap()
                .properties
                .is_empty()
        );
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.click(property.clone(), cx);
        w.render_frame(cx);
        let history = h.document(cx).history_lengths();
        w.click_with_modifiers(
            format!("axis-row-{}", view.rows[0].binding),
            gpui_kit::Modifiers {
                shift: true,
                ..Default::default()
            },
            cx,
        );
        w.render_frame(cx);
        h.view.update(cx, |v, cx| {
            v.editor
                .execute(EditorCommand::SetPreviewParameter {
                    parameter_id: axis.clone(),
                    value: 0.5,
                })
                .unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(
            h.document(cx)
                .parameter_timeline()
                .unwrap()
                .selected_ids()
                .len(),
            2
        );
        w.press("k", cx);
        w.render_frame(cx);
        assert!(h.document(cx).parameter_timeline().unwrap().has_keyform(0));
        assert_eq!(key_count(cx), 2);
        w.press("k", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (history.0 + 1, 0));
        w.click(key.clone(), cx);
        w.render_frame(cx);
        assert_eq!(key_count(cx), 1);
        assert!(h.document(cx).parameter_timeline().unwrap().has_keyform(0));
        w.click(key, cx);
        w.render_frame(cx);
        assert_eq!(key_count(cx), 2);
        w.click(property, cx);
        w.render_frame(cx);
        assert_eq!(
            h.document(cx).parameter_timeline().unwrap().selected_ids(),
            [row.id()]
        );
    });
}

#[gpui_kit::test]
fn parameter_picker_adds_bone_components_independently(cx: &mut TestAppContext) {
    use zipzi_core::{function::FunctionDef, skeleton::BoneChannel as B};
    use zipzi_editor_core::{ObjectKind, ObjectRef, TimelineChannelId};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("axis.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let bone = doc.skeletal_document().bone_order()[0].clone();
    let axis = doc.parameters()[0].id.clone();
    doc.select_object(ObjectRef::new(ObjectKind::Bone, &bone))
        .unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_parameter_axis(v.editor.active_id().unwrap(), &axis, w, cx)
        });
        w.render_frame(cx);
        let view = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        for c in [B::Rotation, B::X] {
            let channel = TimelineChannelId::Property(StateProperty::Bone {
                bone: bone.clone(),
                channel: c,
            });
            let index = h
                .document(cx)
                .parameter_property_candidates(&view(cx))
                .scalars
                .iter()
                .filter(|p| {
                    !matches!(
                        p.channel,
                        TimelineChannelId::Property(StateProperty::Parameter { .. })
                    )
                })
                .position(|p| p.channel == channel)
                .unwrap();
            w.click("function-add", cx);
            w.render_frame(cx);
            w.click("track-add-property", cx);
            w.render_frame(cx);
            w.click("track-search", cx);
            w.input(
                if c == B::Rotation {
                    "Rotation"
                } else {
                    "Position X"
                },
                cx,
            );
            w.render_frame(cx);
            w.double_click(("add-property", index), cx);
            w.render_frame(cx);
            let v = view(cx);
            let row = v
                .properties
                .iter()
                .find(|r| r.property.channel == channel)
                .unwrap();
            assert_eq!(v.selected_ids(), vec![row.id()]);
        }
        let v = view(cx);
        let next = v.value_at(if v.cursor == v.value_at(0.) { 1. } else { 0. });
        h.view.update(cx, |host, cx| {
            host.editor
                .locate_function_input(host.editor.active_id().unwrap(), next)
                .unwrap();
            host.redraw(cx);
        });
        w.render_frame(cx);
        w.press("k", cx);
        w.render_frame(cx);
        let model = h.document(cx).skeletal_document();
        for row in view(cx).properties.iter() {
            if let TimelineChannelId::Property(StateProperty::Bone { channel, .. }) =
                row.property.channel
            {
                let Some(FunctionDef::Curve(c)) =
                    model.function_program().unwrap().definition(&row.source)
                else {
                    panic!()
                };
                assert_eq!(c.segments.len(), usize::from(channel == B::X));
            }
        }
    });
}

#[gpui_kit::test]
fn parameter_picker_edits_independent_mesh_sources(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])
        .unwrap();
    let mesh = doc.skeletal_document().mesh_order()[0].clone();
    let axis = doc.parameters()[0].id.clone();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx,|w,cx|{
        w.activate_window();
        h.view.update(cx,|v,cx|v.show_parameter_axis(v.editor.active_id().unwrap(),&axis,w,cx));
        w.render_frame(cx);
        let view=|cx:&gpui_kit::App|h.document(cx).parameter_timeline().unwrap();
        let i=h.document(cx).parameter_property_candidates(&view(cx)).scalars.iter()
            .filter(|p|!matches!(p.channel,zipzi_editor_core::TimelineChannelId::Property(StateProperty::Parameter { .. })))
            .position(|p|matches!(&p.channel,zipzi_editor_core::TimelineChannelId::Property(StateProperty::MeshAppearance { mesh: mesh_id,channel:zipzi_core::document::MeshAppearanceChannel::Opacity }) if mesh_id==&mesh)).unwrap();
        for query in ["Opacity","Deform"]{
            w.click("function-add",cx);
            w.render_frame(cx);
            w.click("track-add-property",cx);
            w.render_frame(cx);
            w.click("track-search",cx);
            w.input(query,cx);
            w.render_frame(cx);
            if query=="Opacity"{w.double_click(("add-property",i),cx);}else{w.double_click(format!("add-deform-{mesh}"),cx);}
            w.render_frame(cx);
            if query=="Opacity"{
                let v = view(cx);
                let property = &v.properties[0];
                w.click(format!("property-result-{}", property.application),cx);
                w.render_frame(cx);
                w.click("function-value", cx);
                w.press("cmd-a", cx);
                w.input("0.25", cx);
                w.click("function-submit", cx);
                w.render_frame(cx);
                let state = h.document(cx).skeletal_document();
                let Some(zipzi_core::function::FunctionDef::Curve(c)) =
                    state.function_definition(&property.source) else {panic!()};
                assert_eq!((c.initial.time,c.initial.value),(15.,-0.5));
                assert_eq!(view(cx).rows[0].size,9);
                let frame=h.view.read(cx).editor.evaluated_frame().unwrap();
                let local=&frame.local_appearance[&mesh];
                assert_eq!((local.ordinary.opacity,local.character.opacity),(0.75,0.25));
            }
        }
        let v=view(cx);
        assert_eq!(v.properties.len(),1);
        assert_eq!(v.rows.len(),2);
        assert_eq!((v.rows[0].size,v.rows[1].size),(9,1));
        assert!(v.row_selected(1));
        w.click(format!("deform-disconnect-{}",v.rows[1].binding),cx);
        w.render_frame(cx);
        w.click("grid-remove-confirm",cx);
        w.render_frame(cx);
        assert_eq!(view(cx).rows.len(),1);
        assert_eq!(view(cx).properties.len(),1);
        let property=&v.properties[0];
        let history=h.document(cx).history_lengths();
        for button in ["grid-remove-cancel","grid-remove-confirm"]{
            w.click(format!("property-key-{}", property.application),cx);
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths(),history);
            w.click(button,cx);
            w.render_frame(cx);
        }
        assert!(view(cx).properties.is_empty());
        let opacity=|cx:&gpui_kit::App|h.view.read(cx).editor.evaluated_frame().unwrap()
            .drawables.iter().find(|d|d.id==mesh).unwrap().opacity;
        assert_eq!(opacity(cx),0.75);
        h.view.update(cx,|v,cx|{
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(opacity(cx),0.25);
        assert_eq!(view(cx).properties.len(),1);
    });
}

#[gpui_kit::test]
fn parameter_shared_table_requires_its_own_review(cx: &mut TestAppContext) {
    let (doc, dir) = super::super::document_fixture::rectangle_document(true).unwrap();
    let axis = doc
        .parameters()
        .into_iter()
        .find(|p| p.name == "Blend")
        .unwrap()
        .id;
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let doc = v.editor.active_id().unwrap();
            v.show_parameter_axis(doc, &axis, w, cx);
            v.editor.locate_function_input(doc, 0.5).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let view = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        let table = view(cx).shared[0].owner.id.clone();
        let initial = h.document(cx).history_lengths();
        w.click(format!("shared-row-{table}"), cx);
        w.render_frame(cx);
        assert_eq!(w.find(format!("shared-row-{table}")).selected(), Some(true));
        let visuals = h
            .view
            .read(cx)
            .editor
            .workspace_parameter_visuals()
            .unwrap();
        assert!(visuals[&axis].directly_related && visuals[&axis].matches_filter());
        assert!(visuals[&axis].keys.iter().all(|k| k.selected));
        w.press("k", cx);
        w.render_frame(cx);
        assert_eq!(view(cx).shared[0].keys, [0., 1.]);
        for button in ["grid-remove-cancel", "grid-remove-confirm"] {
            w.click(format!("shared-{table}-Insert"), cx);
            w.render_frame(cx);
            assert!(gpui_kit::component::WindowExt::has_active_dialog(w, cx));
            assert_eq!(h.document(cx).history_lengths(), initial);
            w.click(button, cx);
            w.render_frame(cx);
        }
        assert_eq!(view(cx).shared[0].keys, [0., 0.5, 1.]);
        assert_eq!(view(cx).shared[0].base, Some(0.));
        assert_eq!(h.document(cx).history_lengths().0, initial.0 + 1);
    });
}

#[gpui_kit::test]
fn parameter_rotation_override_requires_confirmation(cx: &mut TestAppContext) {
    use zipzi_core::{evaluation::sample_bone_base, function::FunctionDef, skeleton::BoneChannel};
    use zipzi_editor_core::{FunctionCurveEdit, ParameterDraft, TimelineChannelId};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("axis.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let first = doc.parameters()[0].id.clone();
    let second = doc.create_parameter(ParameterDraft::default()).unwrap();
    let channel = TimelineChannelId::Property(StateProperty::Bone {
        bone: doc.skeletal_document().bone_order()[0].clone(),
        channel: BoneChannel::Rotation,
    });
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            let id = v.editor.active_id().unwrap();
            v.show_parameter_axis(id, &first, w, cx);
            let view = v.editor.document().unwrap().parameter_timeline().unwrap();
            v.editor
                .add_parameter_property(id, view.source(), &channel)
                .unwrap();
            let doc = v.editor.document().unwrap();
            let view = doc.parameter_timeline().unwrap();
            let row = view
                .properties
                .iter()
                .find(|p| p.property.channel == channel)
                .unwrap();
            let model = doc.skeletal_document();
            let Some(FunctionDef::Curve(curve)) = model.function_definition(&row.source) else {
                panic!()
            };
            v.editor
                .edit_function_curve(
                    id,
                    &row.source,
                    &curve.initial.id,
                    FunctionCurveEdit::Move {
                        coordinate: view.cursor,
                        value: 25.,
                    },
                )
                .unwrap();
            v.show_parameter_axis(id, &second, w, cx);
            let source = v
                .editor
                .document()
                .unwrap()
                .parameter_timeline()
                .unwrap()
                .source();
            assert!(
                v.editor
                    .add_parameter_property(id, source, &channel)
                    .is_err()
            );
        });
        w.render_frame(cx);
        let rotation = |cx: &gpui_kit::App| {
            sample_bone_base(&h.document(cx).skeletal_document(), |_| None).unwrap()[0].rotation
        };
        let doc = h.document(cx);
        let history = doc.history_lengths();
        let index = doc
            .parameter_property_candidates(&doc.parameter_timeline().unwrap())
            .scalars
            .iter()
            .filter(|p| {
                !matches!(
                    p.channel,
                    TimelineChannelId::Property(StateProperty::Parameter { .. })
                )
            })
            .position(|p| p.channel == channel && p.overrides_rotation)
            .unwrap();
        for button in ["function-cancel", "function-submit"] {
            w.click("function-add", cx);
            w.render_frame(cx);
            w.click("track-add-property", cx);
            w.render_frame(cx);
            w.click("track-search", cx);
            w.input("Rotation", cx);
            w.render_frame(cx);
            w.click(("add-property", index), cx);
            w.render_frame(cx);
            assert!(w.find("track-search").visible());
            assert!(w.find("function-add-surface").visible());
            if button == "function-cancel" {
                w.click("track-search", cx);
                w.press("cmd-a", cx);
                w.input("no-match-zzzz", cx);
                w.render_frame(cx);
                w.render_frame(cx);
                assert!(w.try_find("function-submit").is_none());
                w.press("cmd-a", cx);
                w.input("Rotation", cx);
                w.render_frame(cx);
                w.double_click(("add-property", index), cx);
                w.render_frame(cx);
            }
            assert_eq!(rotation(cx), 25.);
            assert_eq!(h.document(cx).history_lengths(), history);
            w.click("function-value", cx);
            w.press("cmd-a", cx);
            w.input("12", cx);
            w.render_frame(cx);
            w.click(button, cx);
            w.render_frame(cx);
        }
        assert_eq!(rotation(cx), 12.);
        assert_eq!(h.document(cx).history_lengths().0, history.0 + 1);
        use gpui_kit::{Focusable, component::WindowExt};
        assert!(!w.has_active_dialog(cx), "still modal");
        assert!(!w.has_focused_input(cx), "still input");
        let focus = h
            .view
            .read(cx)
            .dock
            .as_ref()
            .unwrap()
            .timeline
            .read(cx)
            .focus_handle(cx);
        assert!(focus.is_focused(w), "timeline unfocused");
        w.press("cmd-z", cx);
        w.render_frame(cx);
        assert_eq!(rotation(cx), 25.);
    });
}

#[gpui_kit::test]
fn joint_picker_uses_inputs_without_an_ordinary_binding(cx: &mut TestAppContext) {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OrdinaryBindingAction, TimelineChannelId};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let model = doc.skeletal_document();
    let mesh = model.mesh_order()[0].clone();
    let binding = ObjectRef::new(ObjectKind::MeshBinding, &model.binding_order()[0]);
    let remove = doc
        .plan_ordinary_binding(&OrdinaryBindingAction::Delete(binding))
        .unwrap();
    doc.execute_ordinary_binding(&remove).unwrap();
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])
        .unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_parameter_axis(v.editor.active_id().unwrap(), X, w, cx)
        });
        w.render_frame(cx);
        let view = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        let index = h
            .document(cx)
            .parameter_property_candidates(&view(cx))
            .scalars
            .iter()
            .filter(|p| {
                !matches!(
                    p.channel,
                    TimelineChannelId::Property(StateProperty::Parameter { .. })
                )
            })
            .position(|p| {
                matches!(
                    p.channel,
                    TimelineChannelId::Property(StateProperty::MeshAppearance {
                        channel: zipzi_core::document::MeshAppearanceChannel::Opacity,
                        ..
                    })
                )
            })
            .unwrap();
        for query in ["Opacity", "Deform"] {
            let before = h.document(cx).history_lengths().0;
            assert!(view(cx).rows.is_empty());
            w.click("function-add", cx);
            w.render_frame(cx);
            w.click("track-add-joint", cx);
            w.render_frame(cx);
            w.click("track-search", cx);
            w.input(query, cx);
            w.render_frame(cx);
            if query == "Opacity" {
                w.double_click(("add-property", index), cx);
            } else {
                w.double_click(format!("add-deform-{mesh}"), cx);
            }
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths().0, before);
            if query == "Opacity" {
                w.click("joint-back", cx);
                w.render_frame(cx);
                assert!(w.try_find(format!("add-deform-{mesh}")).is_none());
                w.click(("add-property", index), cx);
                w.render_frame(cx);
                w.click("function-add-submit", cx);
                w.render_frame(cx);
            }
            w.double_click(format!("joint-axis-{Y}"), cx);
            w.render_frame(cx);
            let v = view(cx);
            assert_eq!(v.rows.len(), 1);
            assert_eq!(v.rows[0].size, 9);
            assert!(v.row_selected(0));
            assert_eq!(h.document(cx).history_lengths().0, before + 1);
            h.view.update(cx, |v, cx| {
                v.editor.execute(EditorCommand::Undo).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            assert!(view(cx).rows.is_empty());
        }
    });
}

#[gpui_kit::test]
fn face_shape_expansion_isolates_and_keys_only_opacity(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])
        .unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_parameter_axis(v.editor.active_id().unwrap(), X, w, cx)
        });
        w.render_frame(cx);
        let axis = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        let before = axis(cx);
        let binding = &before.rows[0].binding;
        let opacity = &before.rows[0].members[0];
        assert_eq!(opacity.label, "Opacity");
        w.click(format!("shape-expand-{binding}"), cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
        w.click(format!("shape-isolate-{}", opacity.application), cx);
        w.render_frame(cx);
        let split = axis(cx);
        assert_eq!(split.rows[0].members.len(), 8);
        assert_eq!(split.rows[1].binding, opacity.application);
        assert!(split.row_selected(1));
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        w.press("k", cx);
        w.render_frame(cx);
        let after = axis(cx);
        assert_eq!((after.rows[0].size, after.rows[1].size), (9, 16));
        assert_eq!(h.document(cx).history_lengths(), (2, 0));
        for count in [1, 0] {
            h.view.update(cx, |v, cx| {
                v.editor.execute(EditorCommand::Undo).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths().0, count);
        }
        assert_eq!(axis(cx).rows, before.rows);
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Redo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        let restored = axis(cx);
        assert_eq!(restored.rows[0].axes, restored.rows[1].axes);
        assert!(!restored.rows[1].extracted);
        w.click(format!("column-rejoin-{}", opacity.application), cx);
        w.render_frame(cx);
        assert_eq!(axis(cx).rows.len(), 1);
        assert_eq!(axis(cx).rows[0].members.len(), 9);
        assert_eq!(h.document(cx).history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn face_shared_layout_reviews_all_members_before_joint_key(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shared.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-shared-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])
        .unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_parameter_axis(v.editor.active_id().unwrap(), X, w, cx)
        });
        w.render_frame(cx);
        let axis = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        let before = axis(cx);
        let row = &before.rows[0];
        assert_eq!(row.members.iter().filter(|m| m.shared).count(), 2);
        for button in ["grid-remove-cancel", "grid-remove-confirm"] {
            w.click(format!("axis-key-{}", row.binding), cx);
            w.render_frame(cx);
            assert_eq!(axis(cx).rows[0].size, 9);
            assert_eq!(h.document(cx).history_lengths(), (0, 0));
            w.click(button, cx);
            w.render_frame(cx);
        }
        assert_eq!(axis(cx).rows[0].size, 16);
        assert_eq!(h.document(cx).history_lengths(), (1, 0));
        h.view.update(cx, |v, cx| {
            v.editor.execute(EditorCommand::Undo).unwrap();
            v.redraw(cx);
        });
        w.render_frame(cx);
        assert_eq!(axis(cx).rows, before.rows);
    });
}

#[gpui_kit::test]
fn function_assets_search_preserves_cursor_and_cannot_open_a_hidden_result(
    cx: &mut TestAppContext,
) {
    let h = happy_at_48(cx);
    h.in_window(cx, |w, cx| {
        let before = h.editor(cx).animation().unwrap().edit_time;
        h.view.update(cx, |v, cx| {
            v.run_command(zipzi_editor_core::CommandId::SearchAssets, w, cx)
        });
        w.render_frame(cx);
        let index = h.document(cx).asset_index();
        let row = |name: &str| {
            (
                "workbench-asset",
                index.rows.iter().position(|row| row.name == name).unwrap(),
            )
        };
        w.click(row("Happy"), cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, before);
        w.render_frame(cx);
        w.click("assets-search", cx);
        w.input("Blink", cx);
        w.render_frame(cx);
        assert!(w.try_find(row("Happy")).is_none());
        assert!(w.find("assets-current").visible());
        w.press("enter", cx);
        assert_eq!(h.editor(cx).animation().unwrap().edit_time, before);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        let assets = h.view.read(cx).dock.as_ref().unwrap().assets.clone();
        assert!(
            assets.read(cx).search_active(w, cx),
            "search lost focus on Enter"
        );
        w.press("escape", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        let index = h.document(cx).asset_index();
        let happy = index
            .rows
            .iter()
            .position(|row| row.name == "Happy")
            .unwrap();
        assert!(w.find(("workbench-asset", happy)).visible());
        // A command should accept typing immediately. Escape must also
        // work before Enter and when there are no result rows to focus.
        let previous = w.focused(cx);
        h.view.update(cx, |v, cx| {
            v.run_command(zipzi_editor_core::CommandId::SearchAssets, w, cx)
        });
        w.render_frame(cx);
        w.input("no-such-asset", cx);
        w.render_frame(cx);
        assert!(w.try_find(("workbench-asset", happy)).is_none());
        w.press("escape", cx);
        w.render_frame(cx);
        assert!(w.find(("workbench-asset", happy)).visible());
        assert!(w.focused(cx) == previous);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn function_assets_usage_link_opens_a_mapping_without_previewing_it(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("happy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/properties/happy-v53.zipzi"),
    )
    .unwrap();
    let doc = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        w.resize(gpui_kit::size(px(1500.), px(1450.)));
        crate::workspace::choose_layout(w, "layout-default", cx);
        w.render_frame(cx);
        w.click("assets-filter", cx);
        w.render_frame(cx);
        w.click("assets-none", cx);
        w.render_frame(cx);
        w.click("assets-kind-Functions", cx);
        w.render_frame(cx);
        let expression = h
            .document(cx)
            .asset_index()
            .rows
            .iter()
            .position(|r| matches!(r.key, zipzi_editor_core::AssetKey::Expression(_)))
            .unwrap();
        assert!(w.try_find(("workbench-asset", expression)).is_none());
        assert!(w.find("assets-list").visible());
        assert!(w.find("assets-create").visible());
        w.click("assets-kind-Expressions", cx);
        w.render_frame(cx);
        w.find(("workbench-asset", expression));
        w.find(("animation-expression", 0usize));
        w.click("assets-filter", cx);
        w.render_frame(cx);
        let index = h.document(cx).asset_index();
        let i = index
            .rows
            .iter()
            .position(|r| r.key == zipzi_editor_core::AssetKey::Definition("NarrowEyes".into()))
            .unwrap();
        w.click(("workbench-asset", i), cx);
        w.render_frame(cx);
        assert!(w.try_find(("asset-uses", i)).is_none());
        h.view
            .update(cx, |v, cx| v.show_panel(PanelKind::Relations, w, cx));
        w.render_frame(cx);
        assert_eq!(
            h.editor(cx).current_function_name().as_deref(),
            Some("NarrowEyes")
        );
        w.find("relation-in-0");
        assert!(w.try_find("relation-in-0-1").is_none());
        w.click("expand-in-0", cx);
        w.render_frame(cx);
        w.find("relation-in-0-0");
        w.find("relation-in-0-1");
        w.click("relations-search", cx);
        w.input("Happy reprise", cx);
        w.render_frame(cx);
        assert!(w.try_find("relation-in-0-0").is_none());
        w.find("relation-in-0-1");
        w.press("cmd-a", cx);
        w.press("backspace", cx);
        w.render_frame(cx);
        w.click("relation-in-0-1", cx);
        w.render_frame(cx);
        let e = h.editor(cx);
        assert!(e.expression_target().is_some());
        assert!(e.animation().unwrap().preview_expression().is_none());
        assert!(e.can_return_to_function_source());
        assert_eq!(
            e.function_view_state().unwrap().focused_call.as_deref(),
            Some("face")
        );
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn onion_parameter_toolbar_and_pins(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("face.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/calls/face-v53.zipzi"),
    )
    .unwrap();
    let document = Document::open(&path).unwrap();
    let h = super::super::setup_function_document(cx, document, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_panel(PanelKind::Parameters, w, cx);
            v.redraw(cx);
        });
        w.render_frame(cx);
        w.double_click(format!("parameter-name-{X}"), cx);
        w.render_frame(cx);
        w.click("onion-toggle", cx);
        w.render_frame(cx);
        let editor = h.editor(cx);
        let plan = editor
            .onion_markers(&editor.function_projection().unwrap())
            .unwrap();
        assert_eq!(plan.axis, zipzi_editor_core::OnionAxis::Parameter(X.into()));
        assert_eq!(plan.samples.len(), 2);
        w.click("onion-markers", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.pins(&plan.axis).len(), 1);
    });
    let axis = zipzi_editor_core::OnionAxis::Parameter(X.into());
    let old = cx.update(|cx| h.document(cx).onion.pins(&axis)[0]);
    let from = h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        w.find("onion-markers").bounds().center()
    });
    let to = from + point(px(42.), px(0.));
    let base = h.view.update(cx, |v, _| {
        v.presentation._frames = None;
        v.presentation.requests = Some(crate::preview::RequestSender::deferred());
        v.editor.preview().unwrap().scene
    });
    let mut cache = zipzi_editor_core::OnionCache::default();
    let original = cache.layers(base.onion.as_ref().unwrap());
    assert_eq!(original.len(), 2);
    h.in_window(cx, |w, cx| press(w, from, cx));
    cx.run_until_parked();
    let notifications = Rc::new(Cell::new(0));
    let seen = notifications.clone();
    let observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let mut previous = old;
    let rows = cx.update(|cx| h.document(cx).parameter_timeline().unwrap().rows.clone());
    for x in [12., 27., 42.] {
        h.in_window(cx, |w, cx| slide(w, from + point(px(x), px(0.)), false, cx));
        cx.run_until_parked();
        h.view.update(cx, |v, cx| {
            let request = v
                .presentation
                .requests
                .as_ref()
                .unwrap()
                .take_pending()
                .expect("reference preview");
            let zipzi_editor_core::ViewportScene::Full(scene) = request.scene else {
                panic!()
            };
            assert!(Arc::ptr_eq(&base.runtime_frame, &scene.runtime_frame));
            assert!(Arc::ptr_eq(&base.viewport_frame, &scene.viewport_frame));
            let layers = cache.layers(scene.onion.as_ref().unwrap());
            assert!(
                layers
                    .iter()
                    .any(|l| Arc::ptr_eq(&l.frame, &original[0].frame))
            );
            let pin = layers.iter().find(|l| l.sample.fixed).unwrap();
            assert!(pin.sample.position > previous);
            previous = pin.sample.position;
            assert!(
                pin.frame
                    .parameters
                    .iter()
                    .any(|p| p.id == X && p.value == previous)
            );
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
        h.in_window(cx, |w, cx| {
            assert_eq!(h.document(cx).onion.pins(&axis), &[old]);
            assert!(Arc::ptr_eq(
                &rows,
                &h.document(cx).parameter_timeline().unwrap().rows
            ));
            w.render_frame(cx);
            w.find(format!("onion-pin-{}", previous.to_bits())).bounds();
        });
    }
    assert_eq!(notifications.get(), 0);
    drop(observe);
    h.in_window(cx, |w, cx| {
        w.press("escape", cx);
        release(w, to, cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.pins(&axis), &[old]);
        w.find(format!("onion-pin-{}", old.to_bits())).bounds();
        press(w, from, cx);
        slide(w, to, false, cx);
        release(w, to, cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.pins(&axis), &[previous]);
        w.double_click(format!("onion-pin-{}", previous.to_bits()), cx);
        w.render_frame(cx);
        assert!(h.document(cx).onion.pins(&axis).is_empty());
        w.click("onion-settings", cx);
        w.render_frame(cx);
        assert!(w.try_find("onion-wrap").is_none());
        w.click("onion-interval", cx);
        w.render_frame(cx);
        w.click("onion-step-c", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.settings.parameter.interval, 20);
        assert_eq!(h.document(cx).onion.settings.time.interval, 1);
        w.click("onion-keys", cx);
        w.render_frame(cx);
        w.click("before-up", cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).onion.settings.parameter.counts, [2, 1]);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });

    let track = h.in_window(cx, |w, cx| {
        w.click("onion-color-0", cx);
        w.render_frame(cx);
        let track = w.find("color-picker-sv").bounds();
        press(w, track.center(), cx);
        track
    });
    cx.run_until_parked();
    let changes = Rc::new(Cell::new(0));
    let seen = changes.clone();
    let _observe = cx.update(|cx| cx.observe(&h.view, move |_, _| seen.set(seen.get() + 1)));
    let mut color = 0xff5252;
    let at = |f| point(track.left() + track.size.width * f, track.center().y);
    for f in [0.2, 0.35, 0.65] {
        h.in_window(cx, |w, cx| slide(w, at(f), false, cx));
        cx.run_until_parked();
        h.in_window(cx, |w, cx| {
            w.render_frame(cx);
            let next = h.document(cx).onion.settings.colors[0];
            assert_ne!(color, next);
            color = next;
            h.view.update(cx, |v, cx| {
                let request = v
                    .presentation
                    .requests
                    .as_ref()
                    .unwrap()
                    .take_pending()
                    .unwrap();
                let zipzi_editor_core::ViewportScene::Full(scene) = request.scene else {
                    panic!()
                };
                assert!(Arc::ptr_eq(&base.viewport_frame, &scene.viewport_frame));
                let layers = cache.layers(scene.onion.as_ref().unwrap());
                assert!(layers.iter().any(|l| l.sample.color == color));
                assert!(
                    layers
                        .iter()
                        .all(|l| original.iter().any(|old| Arc::ptr_eq(&old.frame, &l.frame)))
                );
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
        });
    }
    assert_eq!(changes.get(), 0);
    h.in_window(cx, |w, cx| {
        release(w, at(0.65), cx);
        w.press("escape", cx);
    });
    cx.run_until_parked();
    h.in_window(cx, |w, cx| {
        w.render_frame(cx);
        assert!(w.try_find("color-picker-panel").is_none());
        assert_eq!(h.document(cx).onion.settings.colors, [0xff5252, 0x448aff]);
        assert_eq!(h.document(cx).history_lengths(), (0, 0));
    });
}

#[gpui_kit::test]
fn joint_picker_creates_and_disconnects_an_independent_bone_component(cx: &mut TestAppContext) {
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_editor_core::{ObjectKind, ObjectRef, ParameterDraft};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("axis.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )
    .unwrap();
    let mut doc = Document::open(&path).unwrap();
    let bone = doc.skeletal_document().bone_order()[0].clone();
    let axis = doc.parameters()[0].id.clone();
    let second = doc
        .create_parameter(ParameterDraft {
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
        .unwrap();
    doc.set_preview_parameters(&[(axis.clone(), 0.5)]).unwrap();
    doc.select_object(ObjectRef::new(ObjectKind::Bone, &bone))
        .unwrap();
    let h = super::super::setup_function_document(cx, doc, dir);
    h.in_window(cx, |w, cx| {
        w.activate_window();
        h.view.update(cx, |v, cx| {
            v.show_parameter_axis(v.editor.active_id().unwrap(), &axis, w, cx)
        });
        w.render_frame(cx);
        let view = |cx: &gpui_kit::App| h.document(cx).parameter_timeline().unwrap();
        let history = h.document(cx).history_lengths().0;
        let before = view(cx).rows.len();
        w.click("function-add", cx);
        w.render_frame(cx);
        w.click("track-add-joint", cx);
        w.render_frame(cx);
        w.click("track-search", cx);
        w.input("Position X", cx);
        w.render_frame(cx);
        w.double_click(format!("joint-shape-{bone}-x"), cx);
        w.render_frame(cx);
        assert_eq!(h.document(cx).history_lengths().0, history);
        w.double_click(format!("joint-axis-{second}"), cx);
        w.render_frame(cx);
        let created = view(cx);
        assert_eq!(created.rows.len(), before + 1);
        let column = StateProperty::Bone {
            bone: bone.clone(),
            channel: BoneChannel::X,
        };
        let index = created
            .rows
            .iter()
            .position(|r| r.members.iter().any(|m| m.property == column))
            .unwrap();
        let row = &created.rows[index];
        assert!(created.row_selected(index));
        assert_eq!(row.members.len(), 1);
        assert_eq!(row.size, 9);
        assert_eq!(h.document(cx).history_lengths().0, history + 1);
        w.click(format!("shape-expand-{}", row.binding), cx);
        w.render_frame(cx);
        let app = &row.members[0].application;
        for button in ["grid-remove-cancel", "grid-remove-confirm"] {
            w.click(format!("shape-disconnect-{app}"), cx);
            w.render_frame(cx);
            assert_eq!(h.document(cx).history_lengths().0, history + 1);
            w.click(button, cx);
            w.render_frame(cx);
        }
        assert_eq!(view(cx).rows.len(), before);
        assert_eq!(h.document(cx).history_lengths().0, history + 2);
        for n in [before + 1, before] {
            h.view.update(cx, |v, cx| {
                v.editor.execute(EditorCommand::Undo).unwrap();
                v.redraw(cx);
            });
            w.render_frame(cx);
            assert_eq!(view(cx).rows.len(), n);
        }
    });
}
