use super::{Harness, document_fixture, setup_with_document};
use crate::authoring::{AuthoringContext, binding::Control};
use gpui_kit::{TestAppContext, px, size, test::TestWindowExt};
use zipzi_editor_core::{ObjectKind as K, ObjectRef as R, OrdinaryBindingAction as A, PanelKind};
fn setup(cx: &mut TestAppContext) -> Harness {
    let (mut d, assets) = document_fixture::sample_document().unwrap();
    d.create_parameter(zipzi_editor_core::ParameterDraft {
        name: "Drive".into(),
        runtime_id: "Drive".into(),
        minimum: 0.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    })
    .unwrap();
    let saved = d.save(&assets.path().join("binding-ui.zipzi")).unwrap();
    let mut d = zipzi_editor_core::Document::open(&saved.path).unwrap();
    d.navigate(R::new(K::Mesh, &d.layers()[0].id)).unwrap();
    let h = setup_with_document(cx, d, assets);
    cx.update(|cx| cx.set_reduce_motion(true));
    h.in_window(cx, |window, cx| {
        window.resize(size(px(1200.), px(1100.)));
        window.render_frame(cx);
    });
    h
}
fn click(h: &Harness, id: impl Into<gpui_kit::ElementId>, cx: &mut TestAppContext) {
    let id = id.into();
    h.in_window(cx, |window, cx| window.click(id, cx));
    cx.run_until_parked();
    super::settle_object_deletion(h, cx);
}
fn selected(h: &Harness, cx: &mut TestAppContext) -> R {
    h.view.read_with(cx, |v, _| {
        v.editor.active_inspection().unwrap().object().unwrap()
    })
}
fn run(h: &Harness, source: R, control: Control, cx: &mut TestAppContext) {
    h.update_view(cx, |v, window, cx| {
        let context = AuthoringContext::capture(&v.editor).unwrap();
        v.run_binding_control(context, source, control, window, cx);
    });
    cx.run_until_parked();
    super::settle_object_deletion(h, cx);
}
fn choose(h: &Harness, name: &str, cx: &mut TestAppContext) {
    h.in_window(cx, |window, cx| {
        window.within("binding-parameter").click("input", cx);
        window.input(name, cx);
    });
    cx.run_until_parked();
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(160));
    cx.run_until_parked();
    h.in_window(cx, |window, cx| window.press("enter", cx));
    cx.run_until_parked();
}
fn number(h: &Harness, value: &str, cx: &mut TestAppContext) {
    h.in_window(cx, |window, cx| {
        window.click("binding-value", cx);
        window.press("cmd-a", cx);
        window.input(value, cx);
    });
    cx.run_until_parked();
}
fn create(h: &Harness, cx: &mut TestAppContext) -> R {
    let mesh = selected(h, cx);
    run(h, mesh, Control::Create, cx);
    let b = selected(h, cx);
    assert_eq!(b.kind, K::MeshBinding);
    b
}
fn add_axis(h: &Harness, b: &R, cx: &mut TestAppContext) -> R {
    h.update_view(cx, |v, window, cx| {
        let doc = v.editor.document().unwrap();
        let plan = doc
            .plan_ordinary_binding(&A::AddAxis {
                binding: b.clone(),
                parameter: doc.parameters()[0].id.clone(),
            })
            .unwrap();
        let id = v.editor.active_id().unwrap();
        v.editor.execute_ordinary_binding(id, &plan).unwrap();
        v.show_object_properties(id, plan.selection.clone(), window, cx)
            .unwrap();
        v.redraw(cx);
    });
    cx.run_until_parked();
    let axis = selected(h, cx);
    assert_eq!(axis.kind, K::BindingAxis);
    axis
}
fn first_sample(h: &Harness, axis: &R, cx: &mut TestAppContext) -> R {
    h.view.read_with(cx, |v, _| {
        let b = v.editor.document().unwrap().ordinary_binding(axis).unwrap();
        R::new(
            K::BindingSample,
            &b.axes.iter().find(|a| a.id == axis.id).unwrap().samples[0].id,
        )
    })
}

#[gpui_kit::test]
fn properties_open_the_exact_sample_in_the_parameter_tab(cx: &mut TestAppContext) {
    let h = setup(cx);
    let b = create(&h, cx);
    let axis = add_axis(&h, &b, cx);
    let sample = first_sample(&h, &axis, cx);
    run(&h, sample.clone(), Control::Inspect, cx);
    click(&h, format!("binding-samples-{}", sample.id), cx);
    h.view.read_with(cx, |v, _| {
        let doc = v.editor.document().unwrap();
        let axis = doc.parameter_timeline().unwrap();
        assert_eq!(axis.rows[axis.selected.unwrap()].binding, b.id);
        assert_eq!(axis.cursor, 0.);
        assert_eq!(doc.history_lengths(), (2, 0));
    });
}

#[gpui_kit::test]
fn properties_create_axis_samples_and_target_editing_form_a_workflow(cx: &mut TestAppContext) {
    let h = setup(cx);
    let b = create(&h, cx);
    let axis = add_axis(&h, &b, cx);
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let doc = v.editor.document().unwrap();
        assert_eq!(doc.history_lengths(), (2, 0));
        assert_eq!(doc.context().active_binding.as_ref(), Some(&b));
    });
    let sample = first_sample(&h, &axis, cx);
    run(&h, sample.clone(), Control::Inspect, cx);
    click(&h, format!("binding-move_sample-{}", sample.id), cx);
    number(&h, "0.4", cx);
    click(&h, "binding-review", cx);
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        let info = v
            .editor
            .document()
            .unwrap()
            .ordinary_binding(&sample)
            .unwrap();
        assert!(
            info.axes[0]
                .samples
                .iter()
                .any(|s| s.id == sample.id && s.value == 0.4)
        );
    });
    run(&h, b.clone(), Control::Target, cx);
    assert_eq!(selected(&h, cx).kind, K::Mesh);
    h.in_window(cx, |window, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Keyforms, None, window, cx)
        });
        window.render_frame(cx);
        assert!(window.try_find("binding-keyform-pad").is_some());
    });
}
#[gpui_kit::test]
fn reviewed_draft_edits_require_new_review_and_cancel_preserves_history(cx: &mut TestAppContext) {
    let h = setup(cx);
    let b = create(&h, cx);
    let axis = add_axis(&h, &b, cx);
    let sample = first_sample(&h, &axis, cx);
    run(&h, sample, Control::MoveSample, cx);
    number(&h, "0.5", cx);
    click(&h, "binding-review", cx);
    number(&h, "0.4", cx);
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (2, 0))
    });
    click(&h, "binding-review", cx);
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0))
    });
    run(&h, b, Control::Delete, cx);
    h.in_window(cx, |window, cx| window.press("enter", cx));
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0));
        assert_eq!(
            v.editor.document().unwrap().object_index().bindings.len(),
            1
        );
    });
}
#[gpui_kit::test]
fn binding_delete_reviews_owned_content_keeps_mesh_and_undo_restores_identity(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    let b = create(&h, cx);
    add_axis(&h, &b, cx);
    run(&h, b.clone(), Control::Delete, cx);
    click(&h, "tree-deletion-submit", cx);
    assert_eq!(selected(&h, cx).kind, K::Mesh);
    h.view.read_with(cx, |v, _| {
        assert!(
            v.editor
                .document()
                .unwrap()
                .object_index()
                .bindings
                .is_empty()
        )
    });
    h.update_view(cx, |v, window, cx| {
        v.run_command(zipzi_editor_core::CommandId::Undo, window, cx)
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(
            v.editor
                .document()
                .unwrap()
                .object_index()
                .binding(&b)
                .is_some()
        )
    });
}
#[gpui_kit::test]
fn structural_undo_invalidates_dialog_and_late_context_controls(cx: &mut TestAppContext) {
    let h = setup(cx);
    let b = create(&h, cx);
    let axis = add_axis(&h, &b, cx);
    let sample = first_sample(&h, &axis, cx);
    run(&h, sample, Control::MoveSample, cx);
    number(&h, "0.5", cx);
    click(&h, "binding-review", cx);
    h.update_view(cx, |v, _, cx| {
        v.editor
            .execute(zipzi_editor_core::EditorCommand::Undo)
            .unwrap();
        v.redraw(cx);
    });
    cx.run_until_parked();
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (1, 1))
    });
    click(&h, "binding-dialog-cancel", cx);
    run(&h, axis, Control::Samples, cx); // The removed axis cannot be reused.
    h.view
        .read_with(cx, |v, _| assert!(v.feedback.error.is_some()));
}
#[gpui_kit::test]
fn pending_axis_does_not_hide_existing_keyform_pad(cx: &mut TestAppContext) {
    let (mut d, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let b = d.ordinary_binding(&mesh).unwrap().reference;
    let plan = d
        .plan_ordinary_binding(&A::AddAxis {
            binding: b.clone(),
            parameter: String::new(),
        })
        .unwrap();
    d.execute_ordinary_binding(&plan).unwrap();
    d.open_binding(b).unwrap();
    let h = setup_with_document(cx, d, assets);
    h.in_window(cx, |window, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Keyforms, None, window, cx)
        });
        window.render_frame(cx);
        assert!(window.try_find("binding-keyform-pad").is_some());
        window.click("keyform-0", cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error)
    });
}

#[gpui_kit::test]
fn high_dimensional_binding_uses_stored_form_list_and_preserves_binding_selection(
    cx: &mut TestAppContext,
) {
    let (mut d, assets) = document_fixture::sample_document_with_binding(true).unwrap();
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let b = d.ordinary_binding(&mesh).unwrap().reference;
    for name in ["Extra2", "Extra3"] {
        let parameter = d
            .create_parameter(zipzi_editor_core::ParameterDraft {
                name: name.into(),
                runtime_id: name.into(),
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                ..Default::default()
            })
            .unwrap();
        let plan = d
            .plan_ordinary_binding(&A::AddAxis {
                binding: b.clone(),
                parameter,
            })
            .unwrap();
        d.execute_ordinary_binding(&plan).unwrap();
    }
    d.open_binding(b.clone()).unwrap();
    let h = super::setup_character_document(cx, d, assets);
    h.in_window(cx, |window, cx| {
        h.view.update(cx, |v, cx| {
            v.dock
                .as_ref()
                .unwrap()
                .show(PanelKind::Keyforms, None, window, cx)
        });
        window.render_frame(cx);
        assert!(window.try_find("binding-keyform-pad").is_none());
        window.click("stored-keyform-1", cx);
    });
    cx.run_until_parked();
    h.view.read_with(cx, |v, _| {
        assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
        let d = v.editor.document().unwrap();
        assert_eq!(d.context().active_binding.as_ref(), Some(&b));
        assert!(matches!(
            d.property_scope(&mesh),
            zipzi_editor_core::PropertyScope::MeshCell { .. }
        ));
    });
}

#[gpui_kit::test]
fn pending_axis_can_be_configured_invalid_values_rejected_and_reduction_reviewed(
    cx: &mut TestAppContext,
) {
    let h = setup(cx);
    let b = create(&h, cx);
    run(&h, b.clone(), Control::PendingAxis, cx);
    click(&h, "binding-review", cx);
    click(&h, "binding-dialog-submit", cx);
    let axis = selected(&h, cx);
    run(&h, axis.clone(), Control::Parameter, cx);
    choose(&h, "Drive", cx);
    click(&h, "binding-review", cx);
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert_eq!(d.history_lengths(), (3, 0));
        assert!(
            !d.ordinary_binding(&b).unwrap().axes[0]
                .parameter_id
                .is_empty()
        );
    });
    let sample = first_sample(&h, &axis, cx);
    run(&h, sample, Control::MoveSample, cx);
    number(&h, "NaN", cx);
    click(&h, "binding-review", cx);
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (3, 0))
    });
    click(&h, "binding-dialog-cancel", cx);
    run(&h, axis, Control::Samples, cx);
    click(&h, "function-add", cx);
    click(&h, "grid-add-shape", cx);
    click(&h, "sampling-resample", cx);
    click(&h, "sampling-apply", cx);
    h.view.read_with(cx, |v, _| {
        let d = v.editor.document().unwrap();
        assert!(d.ordinary_binding(&b).unwrap().axes.is_empty());
        assert_eq!(d.parameters().len(), 1);
        assert_eq!(d.history_lengths(), (4, 0));
    });
}

#[gpui_kit::test]
fn binding_creation_settles_inline_hex_text_but_cancels_unaccepted_popup_color(
    cx: &mut TestAppContext,
) {
    use zipzi_editor_core::{PropertyValue, property::mesh};
    for popup in [false, true] {
        let h = setup(cx);
        let object = selected(&h, cx);
        if popup {
            super::properties::show(&h, "property-color-multiply", cx);
            click(&h, "property-color-multiply", cx);
            h.in_window(cx, |window, cx| {
                window.click("color-picker-hex", cx);
                window.press("cmd-a", cx);
                window.input("#4080C0", cx);
            });
            cx.run_until_parked();
        } else {
            super::properties::fill(&h, "property-input-multiply", "#4080C0", cx);
        }
        run(&h, object.clone(), Control::Create, cx);
        h.view.read_with(cx, |v, _| {
            assert!(v.feedback.error.is_none(), "{:?}", v.feedback.error);
            let d = v.editor.document().unwrap();
            assert!(d.ordinary_binding(&object).is_some());
            assert_eq!(d.history_lengths(), (if popup { 1 } else { 2 }, 0));
            assert_eq!(
                d.property_values(&object).unwrap()[&mesh::MULTIPLY.key],
                PropertyValue::Color(if popup {
                    [1.; 3]
                } else {
                    [64. / 255., 128. / 255., 192. / 255.]
                })
            );
        });
    }
}

#[gpui_kit::test]
fn scrubbing_a_reviewed_binding_requires_a_new_review(cx: &mut TestAppContext) {
    use super::slide_number_input::{press, release, slide};
    let h = setup(cx);
    let b = create(&h, cx);
    let axis = add_axis(&h, &b, cx);
    let sample = first_sample(&h, &axis, cx);
    run(&h, sample, Control::MoveSample, cx);
    number(&h, "0.5", cx);
    click(&h, "binding-review", cx);
    h.in_window(cx, |w, cx| {
        w.blur(cx);
        w.render_frame(cx);
        let a = w
            .within("binding-value")
            .find("slide-number-input")
            .bounds()
            .center();
        let end = a + gpui_kit::point(gpui_kit::px(16.), gpui_kit::px(0.));
        press(w, a, cx);
        slide(w, end, false, cx);
        release(w, end, cx);
    });
    cx.run_until_parked();
    click(&h, "binding-dialog-submit", cx);
    h.view.read_with(cx, |v, _| {
        assert_eq!(v.editor.document().unwrap().history_lengths(), (2, 0))
    });
}
