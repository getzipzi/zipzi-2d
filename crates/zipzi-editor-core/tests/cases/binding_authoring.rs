use super::support;
use zipzi_contract::authoring::BindingAuthoringEdit as E;
use zipzi_contract::document::{
    BindingGridEdit as G, BindingGridTarget, ParameterRangeEdit, ParameterRangePolicy,
};
use zipzi_core::BindingAxisEditing;
use zipzi_editor_core::{ObjectKind, ObjectRef, PropertyScope};

#[test]
fn zero_axis_creation_projects_and_preserves_base_property_editing() -> anyhow::Result<()> {
    let (mut d, _source) = support::sample_document()?;
    let mesh_id = d.selected_id().unwrap().to_string();
    let object = ObjectRef::new(ObjectKind::Mesh, &mesh_id);
    let id = uuid::Uuid::new_v4().to_string();
    let plan = d.plan_binding_authoring(E::Grid(G::Create {
        id: id.clone(),
        target: BindingGridTarget::Mesh(mesh_id.clone()),
    }))?;
    let result = d.execute_binding_authoring(&plan)?;
    assert_eq!(
        result.suggested_selection,
        vec![ObjectRef::new(ObjectKind::MeshBinding, &id)]
    );
    assert!(
        d.object_index()
            .get(&ObjectRef::new(ObjectKind::MeshBinding, &id))
            .is_some()
    );
    assert!(matches!(d.property_scope(&object), PropertyScope::Object));
    d.undo()?;
    assert!(
        d.object_index()
            .get(&ObjectRef::new(ObjectKind::MeshBinding, &id))
            .is_none()
    );
    d.redo()?;
    assert!(
        d.object_index()
            .get(&ObjectRef::new(ObjectKind::MeshBinding, &id))
            .is_some()
    );
    let target = tempfile::tempdir()?;
    d.save(&target.path().join("project.zipzi"))?;
    Ok(())
}
#[test]
fn editor_consumes_joint_range_receipt_and_undo_restores_parameter_visuals() -> anyhow::Result<()> {
    let (mut d, _source) = support::sample_document_with_binding(true)?;
    let parameter = d.parameters().remove(0);
    let plan = d.plan_binding_authoring(E::ParameterRange(ParameterRangeEdit {
        parameter_id: parameter.id.clone(),
        minimum: 10.0,
        maximum: 20.0,
        default_value: 15.0,
        policy: ParameterRangePolicy::MapKeyValues,
    }))?;
    let result = d.execute_binding_authoring(&plan)?;
    assert!(result.receipt.kind != zipzi_sdk::PublicationKind::Unchanged);
    assert!(result.suggested_selection.is_empty());
    assert_eq!(
        d.parameter_visuals()[&parameter.id]
            .keys
            .iter()
            .map(|k| k.value)
            .collect::<Vec<_>>(),
        vec![10.0, 20.0]
    );
    d.undo()?;
    assert_eq!(
        d.parameter_visuals()[&parameter.id]
            .keys
            .iter()
            .map(|k| k.value)
            .collect::<Vec<_>>(),
        vec![0.0, 1.0]
    );
    d.redo()?;
    assert_eq!(
        d.parameter_visuals()[&parameter.id]
            .keys
            .iter()
            .map(|k| k.value)
            .collect::<Vec<_>>(),
        vec![10.0, 20.0]
    );
    Ok(())
}

#[test]
fn pending_axes_keep_stable_rows_and_properties_target_active_samples() -> anyhow::Result<()> {
    use zipzi_core::BindingAxis;
    use zipzi_sdk::{BindingGridEdit, GridOperation};
    let (mut d, _) = support::sample_document_with_binding(true)?;
    let target = ObjectRef::new(ObjectKind::Mesh, d.selected_id().unwrap());
    let index = d.object_index();
    let binding = index.bindings.iter().find(|b| b.target == target).unwrap();
    let binding_id = binding.reference.id.clone();
    let old_axis = binding.axes[0].clone();
    let pending = BindingAxis::new("", vec![0., 1.]);
    let plan = d.plan_binding_authoring(E::Grid(BindingGridEdit::Edit {
        owner: binding_id.clone(),
        operation: GridOperation::AddAxis {
            axis: pending.clone(),
        },
    }))?;
    d.execute_binding_authoring(&plan)?;
    let index_view = d.view();
    let index = index_view.object_index();
    let row = ObjectRef::new(ObjectKind::BindingAxis, &pending.id);
    assert_eq!(
        index_view.object_details_json(&row).unwrap()["fields"]["parameter_id"],
        ""
    );
    assert!(
        index
            .get(&ObjectRef::new(
                ObjectKind::BindingSample,
                &pending.samples[0].id
            ))
            .is_some()
    );
    d.set_preview_parameter(&old_axis.parameter_id, 0.)?;
    assert!(
        matches!(d.property_scope(&target), PropertyScope::MeshKeyform { samples, .. } if samples == vec![old_axis.samples[0].id.clone()])
    );
    let plan = d.plan_binding_authoring(E::Grid(BindingGridEdit::Edit {
        owner: binding_id.clone(),
        operation: GridOperation::ReorderAxes {
            axis_ids: vec![pending.id.clone(), old_axis.id.clone()],
        },
    }))?;
    d.execute_binding_authoring(&plan)?;
    assert!(
        matches!(d.property_scope(&target), PropertyScope::MeshKeyform { samples, .. } if samples == vec![old_axis.samples[0].id.clone()])
    );
    d.undo()?;
    d.undo()?;
    assert!(d.object_index().get(&row).is_none());
    d.redo()?;
    assert!(d.object_index().get(&row).is_some());
    Ok(())
}

#[test]
fn editor_binding_authoring_uses_modeling_context_and_rechecks_execution() -> anyhow::Result<()> {
    let (d, _source) = support::sample_document()?;
    let mesh = d.selected_id().unwrap().to_string();
    let mut editor = support::editor_from_document(d);
    let document = editor.active_id().unwrap();
    let intent = E::Grid(G::Create {
        id: uuid::Uuid::new_v4().to_string(),
        target: BindingGridTarget::Mesh(mesh),
    });
    let plan = editor.plan_binding_authoring(document, intent.clone())?;
    let history = editor.document().unwrap().history_lengths();
    editor.set_workspace(zipzi_editor_core::LayoutTemplate::Animation)?;
    editor.resume_function(editor.active_id().unwrap())?;
    assert!(editor.plan_binding_authoring(document, intent).is_err());
    assert!(editor.execute_binding_authoring(document, &plan).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    editor.enter_setup(editor.active_id().unwrap())?;
    editor.set_workspace(zipzi_editor_core::LayoutTemplate::Modeling)?;
    assert!(
        editor
            .execute_binding_authoring(document, &plan)?
            .receipt
            .kind
            != zipzi_sdk::PublicationKind::Unchanged
    );
    Ok(())
}

#[test]
fn cancelled_binding_plan_keeps_editor_projection_history_and_redo() -> anyhow::Result<()> {
    let (d, _) = support::sample_document_with_binding(true)?;
    let binding = d.object_index().bindings[0].reference.id.clone();
    let axis = d.object_index().bindings[0].axes[0].clone();
    let history = d.history_lengths();
    let source = d.object_index();
    let control = zipzi_sdk::ConversionControl::default();
    control.cancel();
    let refused = d.plan_binding_authoring_with_control(
        E::Grid(zipzi_sdk::BindingGridEdit::Edit {
            owner: binding.clone(),
            operation: zipzi_sdk::GridOperation::InsertSample {
                axis_id: axis.id,
                id: uuid::Uuid::new_v4().to_string(),
                value: 0.5,
            },
        }),
        &control,
    );
    assert_eq!(
        refused
            .unwrap_err()
            .downcast_ref::<zipzi_sdk::Status>()
            .unwrap()
            .code,
        "AUTHORING_CANCELLED"
    );
    assert_eq!(d.history_lengths(), history);
    assert!(std::sync::Arc::ptr_eq(&d.object_index(), &source));
    Ok(())
}
