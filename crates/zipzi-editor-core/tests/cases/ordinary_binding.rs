use super::support;
use zipzi_editor_core::{
    Document, ObjectKind as K, ObjectRef as R, OrdinaryBindingAction as A, OrdinaryBindingPlan,
    ParameterKeyformAction,
};
use zipzi_sdk::{SceneContentTarget as T, SceneContentValue as V, ShapeTarget};
fn apply(d: &mut Document, a: A) -> anyhow::Result<OrdinaryBindingPlan> {
    let p = d.plan_ordinary_binding(&a)?;
    d.execute_ordinary_binding(&p)?;
    Ok(p)
}
fn fixture(
    (mut d, assets): (Document, tempfile::TempDir),
) -> anyhow::Result<(Document, tempfile::TempDir)> {
    d.create_parameter(zipzi_editor_core::ParameterDraft {
        name: "Drive".into(),
        runtime_id: "Drive".into(),
        minimum: 0.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    })?;
    let saved = d.save(&assets.path().join("with-parameter.zipzi"))?;
    let mut reopened = Document::open(&saved.path)?;
    reopened.navigate(R::new(K::Mesh, &reopened.layers()[0].id))?;
    Ok((reopened, assets))
}
#[test]
fn mesh_binding_workflow_edits_stored_shape_interpolates_and_roundtrips() -> anyhow::Result<()> {
    let (mut d, assets) = fixture(support::sample_document()?)?;
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let parameter = d.parameters()[0].id.clone();
    let p = apply(&mut d, A::Create(mesh.clone()))?;
    let binding = p.binding;
    assert!(d.ordinary_binding(&mesh).unwrap().axes.is_empty());
    let p = apply(
        &mut d,
        A::AddAxis {
            binding: binding.clone(),
            parameter: parameter.clone(),
        },
    )?;
    let axis = p.selection;
    let b = d.ordinary_binding(&binding).unwrap();
    assert_eq!(axis.id, b.axes[0].id);
    let last = b.axes[0].samples.last().unwrap().clone();
    let target = ShapeTarget::Ordinary {
        binding_id: binding.id.clone(),
        samples: vec![last.id.clone()],
    };
    let address = d.scene_content_address(
        &mesh.id,
        T::VertexPosition {
            vertex_id: 0,
            shape: target.clone(),
        },
    )?;
    let V::Point(base) = address.value.1 else {
        unreachable!()
    };
    let changed = zipzi_core::Vec2::new(base.x + 20., base.y + 10.);
    let p = d.plan_scene_content_patch(&address, V::Point(changed))?;
    d.execute_scene_content(&p)?;
    d.set_preview_parameter(&parameter, last.value)?;
    assert!(
        matches!(d.property_scope(&mesh), zipzi_editor_core::PropertyScope::MeshCell { samples, .. } if samples == vec![last.id.clone()])
    );
    let after = d.snapshot()?.viewport_frame.drawables.clone();
    d.set_preview_parameter(&parameter, b.axes[0].samples[0].value)?;
    assert_ne!(after, d.snapshot()?.viewport_frame.drawables);
    d.set_preview_parameter(&parameter, last.value)?;
    d.undo()?;
    assert_ne!(after, d.snapshot()?.viewport_frame.drawables);
    d.redo()?;
    assert_eq!(after, d.snapshot()?.viewport_frame.drawables);
    let saved = d.save(&assets.path().join("ordinary.zipzi"))?;
    let mut reopened = Document::open(&saved.path)?;
    reopened.set_preview_parameter(&parameter, last.value)?;
    assert_eq!(
        reopened.ordinary_binding(&mesh).unwrap().axes[0].id,
        axis.id
    );
    assert_eq!(after, reopened.snapshot()?.viewport_frame.drawables);
    Ok(())
}
#[test]
fn pending_axis_parameter_and_samples_use_stable_identity() -> anyhow::Result<()> {
    let (mut d, _) = fixture(support::sample_document()?)?;
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let parameter = d.parameters()[0].id.clone();
    let b = apply(&mut d, A::Create(mesh))?.binding;
    let axis = apply(
        &mut d,
        A::AddAxis {
            binding: b.clone(),
            parameter: String::new(),
        },
    )?
    .selection;
    assert!(d.ordinary_binding(&axis).unwrap().points.is_empty());
    apply(
        &mut d,
        A::SetParameter {
            axis: axis.clone(),
            parameter,
            reduction: None,
        },
    )?;
    let sample = apply(
        &mut d,
        A::InsertSample {
            axis: axis.clone(),
            value: 0.5,
        },
    )?
    .selection;
    apply(
        &mut d,
        A::MoveSample {
            sample: sample.clone(),
            value: 0.4,
        },
    )?;
    let info = d.ordinary_binding(&axis).unwrap();
    let shared = d.ordinary_binding(&axis).unwrap();
    assert_eq!(shared.axes.as_ptr(), info.axes.as_ptr());
    assert_eq!(shared.points.as_ptr(), info.points.as_ptr());
    assert_eq!(info.axes[0].id, axis.id);
    assert!(
        info.axes[0]
            .samples
            .iter()
            .any(|s| s.id == sample.id && s.value == 0.4)
    );
    let delete = d.plan_ordinary_binding(&A::DeleteSample(sample.clone()))?;
    assert!(delete.report.as_ref().unwrap().deleted.iter().any(|a| matches!(&a.element, zipzi_core::document::ConversionElement::Sample(id) if id == &sample.id)));
    d.execute_ordinary_binding(&delete)?;
    d.undo()?;
    assert!(d.object_index().get(&sample).is_some());
    assert!(d.execute_ordinary_binding(&delete).is_err());
    Ok(())
}
#[test]
fn reduction_is_explicit_and_binding_delete_preserves_target_and_parameter() -> anyhow::Result<()> {
    let (mut d, _) = support::sample_document_with_binding(true)?;
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let b = d.ordinary_binding(&mesh).unwrap();
    let axis = R::new(K::BindingAxis, &b.axes[0].id);
    assert!(
        d.plan_ordinary_binding(&A::RemoveAxis {
            axis: axis.clone(),
            reduction: None
        })
        .is_err()
    );
    apply(
        &mut d,
        A::RemoveAxis {
            axis,
            reduction: Some(0.),
        },
    )?;
    assert!(d.ordinary_binding(&mesh).unwrap().axes.is_empty());
    d.undo()?;
    let p = d.plan_ordinary_binding(&A::Delete(b.reference.clone()))?;
    assert!(!p.report.as_ref().unwrap().deleted.is_empty());
    d.execute_ordinary_binding(&p)?;
    assert!(d.ordinary_binding(&mesh).is_none());
    assert!(d.object_index().get(&mesh).is_some());
    assert!(
        d.parameters()
            .iter()
            .any(|p| p.id == b.axes[0].parameter_id)
    );
    d.undo()?;
    assert_eq!(d.ordinary_binding(&mesh).unwrap().reference, b.reference);
    assert!(d.execute_ordinary_binding(&p).is_err());
    d.redo()?;
    assert!(d.ordinary_binding(&mesh).is_none());
    Ok(())
}
#[test]
fn invalid_duplicate_keys_locks_and_stale_plans_do_not_mutate_history() -> anyhow::Result<()> {
    let (mut d, _) = support::sample_document_with_binding(true)?;
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let b = d.ordinary_binding(&mesh).unwrap();
    let axis = R::new(K::BindingAxis, &b.axes[0].id);
    let history = d.history_lengths();
    for value in [f32::NAN, f32::INFINITY, 0., 2.] {
        assert!(
            d.plan_ordinary_binding(&A::InsertSample {
                axis: axis.clone(),
                value
            })
            .is_err()
        );
    }
    assert!(d.plan_ordinary_binding(&A::Create(mesh.clone())).is_err());
    assert_eq!(d.history_lengths(), history);
    let p = d.plan_ordinary_binding(&A::InsertSample { axis, value: 0.5 })?;
    d.set_objects_locked(&[mesh], true)?;
    assert!(d.execute_ordinary_binding(&p).is_err());
    assert!(d.plan_ordinary_binding(&A::Delete(b.reference)).is_err());
    Ok(())
}

#[test]
fn parameter_panel_shortcut_creates_extends_and_removes_an_axis_atomically() -> anyhow::Result<()> {
    let (mut d, _) = fixture(support::sample_document()?)?;
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let parameter = d.parameters()[0].id.clone();
    let history = d.history_lengths();

    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddCurrent)?;
    let binding = d.ordinary_binding(&mesh).unwrap();
    assert_eq!(binding.axes.len(), 1);
    assert_eq!(binding.axes[0].keys, vec![0.]);
    assert_eq!(d.history_lengths(), (history.0 + 1, 0));

    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddEndpoints)?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0., 1.]
    );
    d.edit_selected_parameter_keyforms(
        &parameter,
        ParameterKeyformAction::AddEndpointsAndMidpoint,
    )?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0., 0.5, 1.]
    );

    d.set_preview_parameter(&parameter, 0.25)?;
    let before_insertion = d.snapshot()?.viewport_frame.drawables.clone();
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddCurrent)?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0., 0.25, 0.5, 1.]
    );
    assert_eq!(before_insertion, d.snapshot()?.viewport_frame.drawables);
    let extended_history = d.history_lengths();
    assert!(
        d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddCurrent)
            .is_err()
    );
    assert_eq!(d.history_lengths(), extended_history);

    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::DeleteCurrent)?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0., 0.5, 1.]
    );
    let before_clear = d.snapshot()?.viewport_frame.drawables.clone();
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::DeleteAll)?;
    assert!(d.ordinary_binding(&mesh).unwrap().axes.is_empty());
    assert_eq!(before_clear, d.snapshot()?.viewport_frame.drawables);
    d.undo()?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0., 0.5, 1.]
    );

    d.set_preview_parameter(&parameter, 0.)?;
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::DeleteCurrent)?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0.5, 1.]
    );
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddCurrent)?;
    assert_eq!(
        d.ordinary_binding(&mesh).unwrap().axes[0].keys,
        vec![0., 0.5, 1.]
    );
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::DeleteCurrent)?;
    d.set_preview_parameter(&parameter, 0.5)?;
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::DeleteCurrent)?;
    d.set_preview_parameter(&parameter, 1.)?;
    let before_reduction = d.snapshot()?.viewport_frame.drawables.clone();
    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::DeleteCurrent)?;
    assert!(d.ordinary_binding(&mesh).is_none());
    assert_eq!(before_reduction, d.snapshot()?.viewport_frame.drawables);
    d.undo()?;
    assert_eq!(d.ordinary_binding(&mesh).unwrap().axes[0].keys, vec![1.]);
    Ok(())
}

#[test]
fn parameter_panel_shortcut_batches_multiple_selected_targets_into_one_history_entry()
-> anyhow::Result<()> {
    let (mut d, _) = fixture(support::sample_document_with_scene_objects()?)?;
    let targets = vec![
        support::object(K::Deformer, 501),
        support::object(K::Deformer, 502),
    ];
    d.select_objects(targets.clone())?;
    let parameter = d.parameters()[0].id.clone();
    let history = d.history_lengths();

    d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddEndpoints)?;
    assert_eq!(d.history_lengths(), (history.0 + 1, 0));
    assert!(targets.iter().all(|target| {
        d.ordinary_binding(target)
            .is_some_and(|binding| binding.axes.len() == 1)
    }));

    d.undo()?;
    assert!(
        targets
            .iter()
            .all(|target| d.ordinary_binding(target).is_none())
    );
    Ok(())
}

#[test]
fn parameter_panel_shortcut_rolls_back_every_target_when_one_is_locked() -> anyhow::Result<()> {
    let (mut d, _) = fixture(support::sample_document_with_scene_objects()?)?;
    let targets = vec![
        support::object(K::Deformer, 501),
        support::object(K::Deformer, 502),
    ];
    d.select_objects(targets.clone())?;
    d.set_objects_locked(&[targets[1].clone()], true)?;
    let parameter = d.parameters()[0].id.clone();
    let history = d.history_lengths();

    assert!(
        d.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddCurrent)
            .is_err()
    );
    assert_eq!(d.history_lengths(), history);
    assert!(
        targets
            .iter()
            .all(|target| d.ordinary_binding(target).is_none())
    );
    Ok(())
}

#[test]
fn part_nearby_samples_require_an_unambiguous_stored_form() -> anyhow::Result<()> {
    use zipzi_editor_core::PropertyScope;

    let (mut d, assets) = support::sample_document_with_scene_objects()?;
    let parameter = d.create_parameter(zipzi_editor_core::ParameterDraft {
        minimum: 0.,
        maximum: 1.,
        decimal_places: 7,
        ..Default::default()
    })?;
    let part = support::object(K::Part, 102);
    let binding = apply(&mut d, A::Create(part.clone()))?.binding;
    let axis = apply(
        &mut d,
        A::AddAxis {
            binding: binding.clone(),
            parameter: parameter.clone(),
        },
    )?
    .selection;
    let value = 0.0000005;
    let sample = apply(&mut d, A::InsertSample { axis, value })?.selection;
    let orders = |d: &Document| {
        let doc = d.skeletal_document();
        let zipzi_core::SceneTrack::Part { keyforms, .. } =
            &doc.scene_binding(&binding.id).unwrap().track
        else {
            panic!("expected Part binding");
        };
        keyforms.iter().map(|f| f.draw_order).collect::<Vec<_>>()
    };
    let edit = A::PartDrawOrder {
        binding: binding.clone(),
        value: 12.,
    };
    let expected = PropertyScope::DeformerKeyform {
        binding: binding.id.clone(),
        samples: vec![sample.id],
    };
    d.set_preview_parameter(&parameter, value)?;
    let scope = d.property_scope(&part);
    apply(&mut d, edit.clone())?;
    assert_eq!(orders(&d), [0., 12., 0.]);
    assert_eq!(scope, expected);
    d.undo()?;
    assert_eq!(orders(&d), [0., 0., 0.]);
    d.redo()?;
    assert_eq!(orders(&d), [0., 12., 0.]);

    let saved = d.save(&assets.path().join("nearby.zipzi"))?;
    let mut reopened = Document::open(&saved.path)?;
    reopened.set_preview_parameter(&parameter, value)?;
    assert_eq!(reopened.property_scope(&part), expected);
    assert_eq!(orders(&reopened), [0., 12., 0.]);
    let history = reopened.history_lengths();
    reopened.set_preview_parameter(&parameter, value / 2.)?;
    assert_eq!(reopened.property_scope(&part), PropertyScope::Interpolated);
    assert!(reopened.plan_ordinary_binding(&edit).is_err());
    assert_eq!(reopened.history_lengths(), history);
    Ok(())
}

#[test]
fn scene_targets_create_correct_tracks_and_part_edits_capture_stored_form() -> anyhow::Result<()> {
    let (mut d, _) = fixture(support::sample_document_with_scene_objects()?)?;
    let parameter = d.parameters()[0].id.clone();
    for target in [
        support::object(K::Deformer, 501),
        support::object(K::Deformer, 502),
        support::object(K::Part, 102),
    ] {
        let b = apply(&mut d, A::Create(target.clone()))?.binding;
        apply(
            &mut d,
            A::AddAxis {
                binding: b.clone(),
                parameter: parameter.clone(),
            },
        )?;
        assert_eq!(d.ordinary_binding(&b).unwrap().target, target);
        if target.kind == K::Part {
            d.set_preview_parameter(&parameter, 0.)?;
            let plan = d.plan_ordinary_binding(&A::PartDrawOrder {
                binding: b.clone(),
                value: 12.,
            })?;
            d.set_preview_parameter(&parameter, 1.)?;
            assert!(d.execute_ordinary_binding(&plan).is_err());
            d.set_preview_parameter(&parameter, 0.)?;
            d.execute_ordinary_binding(&plan)?;
            let key = zipzi_editor_core::property::part::DRAW_ORDER.key;
            assert_eq!(d.property_values(&target)?[&key].number(), Some(12.));
            let base = d.skeletal_document().part(&target.id).unwrap().draw_order;
            d.select_object(target.clone())?;
            let mut editor = support::editor_from_document(d);
            let id = editor.active_id().unwrap();
            let change = A::PartDrawOrder {
                binding: b.clone(),
                value: 13.,
            };
            editor.enter_setup(id)?;
            assert!(
                editor
                    .document()
                    .unwrap()
                    .plan_ordinary_binding(&change)
                    .is_err()
            );
            editor.open_character_axis(id, &parameter)?;
            let edit = editor.document().unwrap().plan_ordinary_binding(&change)?;
            editor.enter_setup(id)?;
            assert!(editor.execute_ordinary_binding(id, &edit).is_err());
            editor.open_character_axis(id, &parameter)?;
            let edit = editor.document().unwrap().plan_ordinary_binding(&change)?;
            editor.execute_ordinary_binding(id, &edit)?;
            assert_eq!(
                editor.document().unwrap().ordinary_part_draw_order(&b)?,
                13.
            );
            editor.execute(zipzi_editor_core::EditorCommand::Undo)?;
            editor.execute(zipzi_editor_core::EditorCommand::SelectObject(
                target.clone(),
            ))?;
            let mut nudge = editor
                .begin_draw_order_nudge(10)?
                .expect("editable Part keyform");
            nudge.advance(&mut editor, 100)?;
            editor.finish_property_edit(&nudge.token)?;
            let doc = editor.document().unwrap();
            assert_eq!(doc.ordinary_part_draw_order(&b)?, 122.);
            assert_eq!(
                doc.skeletal_document().part(&target.id).unwrap().draw_order,
                base
            );
            editor.execute(zipzi_editor_core::EditorCommand::Undo)?;
            assert_eq!(
                editor.document().unwrap().ordinary_part_draw_order(&b)?,
                12.
            );
            editor.execute(zipzi_editor_core::EditorCommand::Redo)?;
            assert_eq!(
                editor.document().unwrap().ordinary_part_draw_order(&b)?,
                122.
            );
            return Ok(());
        }
    }
    Ok(())
}
#[test]
fn editor_context_rechecks_and_offscreen_coupled_delete_is_rejected() -> anyhow::Result<()> {
    let (mut d, _) = fixture(support::sample_document_with_scene_objects()?)?;
    let target = support::object(K::Part, 101);
    let b = apply(&mut d, A::Create(target))?.binding;
    assert!(d.plan_ordinary_binding(&A::Delete(b.clone())).is_err());
    let p = d.plan_ordinary_binding(&A::AddAxis {
        binding: b,
        parameter: d.parameters()[0].id.clone(),
    })?;
    let mut editor = support::editor_from_document(d);
    let document = editor.active_id().unwrap();
    editor.set_workspace(zipzi_editor_core::LayoutTemplate::Animation)?;
    editor.resume_function(editor.active_id().unwrap())?;
    assert!(editor.execute_ordinary_binding(document, &p).is_err());
    editor.set_workspace(zipzi_editor_core::LayoutTemplate::Modeling)?;
    editor.enter_setup(editor.active_id().unwrap())?;
    editor.execute_ordinary_binding(document, &p)?;
    Ok(())
}

#[test]
fn three_axis_stored_form_remains_editable_in_the_canvas_and_capture_can_cancel()
-> anyhow::Result<()> {
    use zipzi_editor_core::{CanvasInput, EditorCommand, ViewportMetrics, ViewportPoint};
    let (mut d, _) = support::sample_document_with_binding(true)?;
    let mesh = R::new(K::Mesh, d.selected_id().unwrap());
    let b = d.ordinary_binding(&mesh).unwrap().reference;
    let base = d.selected_vertex_positions();
    for name in ["Drive2", "Drive3"] {
        let parameter = d.create_parameter(zipzi_editor_core::ParameterDraft {
            name: name.into(),
            runtime_id: name.into(),
            minimum: 0.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })?;
        apply(
            &mut d,
            A::AddAxis {
                binding: b.clone(),
                parameter,
            },
        )?;
    }
    let capture = d.capture_ordinary_binding(&A::Delete(b.clone()))?;
    let control = zipzi_sdk::ConversionControl::default();
    control.cancel();
    assert!(capture.plan(&control).is_err());
    let mut editor = support::editor_from_document(d);
    editor.open_character_axis(
        editor.active_id().unwrap(),
        &editor.document().unwrap().parameters()[0].id,
    )?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    editor.execute(EditorCommand::OpenBinding(b))?;
    support::present_canvas(&mut editor)?;
    let overlay = editor.overlay();
    assert!(
        overlay.feedback.unavailable.is_none(),
        "{:?}",
        overlay.feedback.unavailable
    );
    let p = overlay.vertices[0].position;
    let history = editor.document().unwrap().history_lengths();
    support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: p,
            shift: false,
            alt: false,
        },
    )?;
    support::pointer_input(
        &mut editor,
        CanvasInput::Up {
            point: ViewportPoint {
                x: p.x + 12.,
                y: p.y,
            },
        },
    )?;
    assert_eq!(
        editor.document().unwrap().history_lengths(),
        (history.0 + 1, 0)
    );
    assert_eq!(editor.document().unwrap().selected_vertex_positions(), base);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(editor.document().unwrap().history_lengths(), (history.0, 1));
    Ok(())
}

#[test]
fn offscreen_mapping_keeps_shared_and_neutral_slots_until_explicitly_detached() -> anyhow::Result<()>
{
    use zipzi_editor_core::{
        Editor, EditorCommand, SampleAction as Change, SampleState, SamplingAction,
    };
    let (d, dir) = fixture(support::sample_document_with_scene_objects()?)?;
    let axis = d.parameters()[0].id.clone();
    let part = support::object(K::Part, 101);
    let owner = support::object(K::Offscreen, 601);
    let mut e = support::editor_from_document(d);
    let doc = e.active_id().unwrap();
    e.open_character_axis(doc, &axis)?;
    e.execute(EditorCommand::SelectObject(part.clone()))?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let plan = |e: &Editor, action| {
        e.document()
            .unwrap()
            .plan_parameter_sample(view(e).source(), &owner, action)
    };
    let os = |e: &Editor| {
        e.document()
            .unwrap()
            .skeletal_document()
            .offscreen(&owner.id)
            .unwrap()
            .clone()
    };
    let create = e.document().unwrap().plan_parameter_sampling(
        view(&e).source(),
        &[part],
        SamplingAction::Endpoints,
    )?;
    e.execute_parameter_sampling(doc, &create)?;
    assert_eq!(view(&e).shared[0].owner, owner);
    e.locate_function_input(doc, 0.25)?;
    assert!(plan(&e, Change::MakeLocal).is_err());
    e.key_parameter_rows(doc, view(&e).source())?;
    assert_eq!(os(&e).part_keyform_indices, [-1, -1, -1]);
    assert!(os(&e).keyforms.is_empty());
    e.execute_parameter_sample(doc, &plan(&e, Change::MakeLocal)?)?;
    e.execute_parameter_sample(doc, &plan(&e, Change::Opacity(0.6))?)?;
    let stale = plan(&e, Change::Map(None))?;
    e.locate_function_input(doc, 1.)?;
    assert!(e.execute_parameter_sample(doc, &stale).is_err());
    e.execute_parameter_sample(doc, &plan(&e, Change::Map(Some(0)))?)?;
    e.locate_function_input(doc, 0.5)?;
    e.key_parameter_rows(doc, view(&e).source())?;
    assert_eq!(os(&e).part_keyform_indices, [-1, 0, 0, 0]);
    let local = plan(&e, Change::MakeLocal)?;
    assert!(matches!(
        local.before,
        SampleState::Offscreen { references: 3, .. }
    ));
    e.execute_parameter_sample(doc, &local)?;
    assert_eq!(os(&e).part_keyform_indices, [-1, 0, 1, 0]);
    assert_eq!(os(&e).keyforms[1], os(&e).keyforms[0]);
    e.execute_parameter_sample(doc, &plan(&e, Change::Opacity(0.3))?)?;
    assert_eq!(os(&e).keyforms[0].opacity, 0.6);
    e.execute_parameter_sample(doc, &plan(&e, Change::Map(None))?)?;
    assert_eq!(os(&e).part_keyform_indices, [-1, 0, -1, 0]);
    e.execute(EditorCommand::Undo)?;
    let task = e.prepare_save(doc, &dir.path().join("mapped.zipzi"), false)?;
    let saved = e.finish_save(&mut task.run())?;
    let reopened = Document::open(&saved.path)?;
    let expected = os(&e);
    assert_eq!(expected.part_keyform_indices, [-1, 0, 1, 0]);
    assert_eq!(expected.keyforms[1].opacity, 0.3);
    assert_eq!(
        reopened.skeletal_document().offscreen(&owner.id),
        Some(&expected)
    );
    Ok(())
}

#[test]
fn setup_baseform_mesh_switch_and_roundtrip() -> anyhow::Result<()> {
    use zipzi_editor_core::{Editor, EditorCommand, ModelVector, ViewportMetrics};
    let (mut doc, dir) = support::sample_document_with_binding(true)?;
    let mesh = doc.selected_id().unwrap().to_string();
    let axis = doc.parameters()[0].id.clone();
    let base = doc.scene_content_address(
        &mesh,
        T::VertexPosition {
            vertex_id: 0,
            shape: ShapeTarget::Base,
        },
    )?;
    let plan = doc.plan_scene_content_patch(&base, V::Point(zipzi_core::Vec2::new(120., 24.)))?;
    doc.execute_scene_content(&plan)?;
    let baseline = doc.skeletal_document();
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let x = |e: &mut Editor| -> anyhow::Result<f32> {
        Ok(support::present_canvas(e)?
            .geometry
            .mesh(&mesh)
            .unwrap()
            .vertices[0]
            .1
            .x)
    };
    assert_eq!(x(&mut e)?, 120.);
    e.nudge_selection(
        e.primary_viewport_binding().unwrap(),
        ModelVector { x: 3., y: 0. },
    )?;
    assert_eq!(x(&mut e)?, 123.);
    e.open_character_axis(id, &axis)?;
    assert_eq!(x(&mut e)?, 128.);
    e.enter_setup(id)?;
    assert_eq!(x(&mut e)?, 123.);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(x(&mut e)?, 120.);
    e.execute(EditorCommand::Redo)?;
    let save = e.prepare_save(id, &dir.path().join("setup-copy.zipzi"), false)?;
    let saved = e.finish_save(&mut save.run())?;
    let after = Document::open(&saved.path)?.skeletal_document();
    assert_eq!(after.mesh(&mesh).unwrap().base_positions[0].x, 123.);
    assert_eq!(
        after.binding_for_mesh(&mesh),
        baseline.binding_for_mesh(&mesh)
    );
    Ok(())
}

#[test]
fn setup_baseform_partial_groups_never_redirect_character_writes() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        EditorCommand, ParameterDraft, PropertyPatch, PropertyValue, SamplingAction,
        SceneObjectType as T, property,
    };
    for (kind, member, key) in [
        (T::Bone, "rotation", property::bone::MODEL_OPACITY.key),
        (T::Warp, "points", property::deformer::OPACITY.key),
    ] {
        let mut doc = Document::new_blank()?;
        let axis = doc.create_parameter(ParameterDraft {
            name: "Drive".into(),
            runtime_id: "Drive".into(),
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })?;
        let create = doc.plan_scene_object_creation(kind, "Target".into(), &[])?;
        let o = doc
            .execute_scene_object_creation(&create)?
            .suggested_selection[0]
            .clone();
        let mut e = support::editor_from_document(doc);
        let id = e.active_id().unwrap();
        e.open_character_axis(id, &axis)?;
        e.execute(EditorCommand::SelectObject(o.clone()))?;
        let d = e.document().unwrap();
        let rows = d
            .sampling_targets()
            .into_iter()
            .filter(|r| r.properties[0].shape_field() == Some(member))
            .collect::<Vec<_>>();
        assert_eq!(rows.len(), 1);
        let plan = d.plan_sampling_rows(
            d.parameter_timeline().unwrap().source(),
            &rows,
            SamplingAction::Three,
        )?;
        e.execute_parameter_sampling(id, &plan)?;
        let d = e.document().unwrap();
        let before = d.skeletal_document();
        let history = d.history_lengths();
        let mut patch = PropertyPatch {
            scope: d.property_scope(&o),
            expected: [(key, PropertyValue::Float(1.))].into(),
            changes: [(key, PropertyValue::Float(0.4))].into(),
        };
        assert_eq!(
            patch.scope.can_restore_original(o.kind),
            o.kind == K::Deformer
        );
        assert!(!patch.scope.field_editable(key));
        assert!(
            e.commit_properties(e.editing_context_token().unwrap(), o.clone(), patch.clone())
                .is_err()
        );
        assert_eq!(e.document().unwrap().history_lengths(), history);
        e.enter_setup(id)?;
        assert!(
            e.commit_properties(e.editing_context_token().unwrap(), o.clone(), patch.clone())
                .is_err()
        );
        patch.scope = e.document().unwrap().property_scope(&o);
        e.commit_properties(e.editing_context_token().unwrap(), o.clone(), patch)?;
        let d = e.document().unwrap();
        assert_eq!(d.property_values(&o)?[&key], PropertyValue::Float(0.4));
        assert!(
            d.skeletal_document()
                .bindings_for_scene(&o.id)
                .eq(before.bindings_for_scene(&o.id))
        );
    }
    Ok(())
}
