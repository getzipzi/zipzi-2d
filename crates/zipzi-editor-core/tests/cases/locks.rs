use super::support::{self, object};
use std::sync::Arc;
use zipzi_editor_core::*;

fn setup() -> anyhow::Result<(Editor, tempfile::TempDir)> {
    let (doc, dir) = support::sample_document_with_two_layers()?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    support::present_canvas(&mut editor)?;
    Ok((editor, dir))
}
#[test]
fn explicit_and_inherited_locks_survive_save_and_do_not_cross_hierarchies() -> anyhow::Result<()> {
    use zipzi_core::{RotationTransform, Transform, TransformData};
    let (mut doc, dir) = support::sample_document_with_parts()?;
    let saved = doc.save(&dir.path().join("hierarchy.zipzi"))?;
    let mut sdk = crate::support::open_fixture(&saved.path)?;
    let mesh = ObjectRef::new(
        ObjectKind::Mesh,
        sdk.snapshot().document().mesh_order()[1].clone(),
    );
    let part = object(ObjectKind::Part, 101);
    let other = object(ObjectKind::Part, 102);
    let deformer = object(ObjectKind::Deformer, 501);
    crate::support::publish_fixture(&mut sdk, "Cross-part fixture", |e| {
        crate::support::insert_transform(
            e,
            Transform {
                id: deformer.id.clone(),
                part_id: Some(part.id.clone().into()),
                data: TransformData::Rotation(RotationTransform::default()),
                ..Default::default()
            },
        )?;
        crate::support::organize_mesh(e, &mesh.id, &other.id)?;
        crate::support::reparent_local(e, &mesh.id, &deformer.id)
    })?;
    crate::support::save_fixture(&mut sdk, &saved.path)?;
    let mut doc = Document::open(&saved.path)?;
    doc.set_objects_locked(&[part.clone()], true)?;
    assert!(doc.object_state_index().is_locked(&deformer));
    assert!(
        !doc.object_state_index().is_locked(&mesh),
        "inherited Part lock must not propagate through a Deformer into another Part"
    );
    doc.skeletal_document()
        .builder()
        .authoring_unlocked(&mesh.id)?;
    doc.set_objects_locked(&[deformer.clone(), mesh.clone()], true)?;
    assert_eq!(doc.history_lengths(), (2, 0));
    let state = doc.object_state_index().state(&mesh).clone();
    assert!(state.explicit.locked);
    assert_eq!(state.locked_by, [deformer.clone()]);
    doc.set_objects_locked(&[mesh.clone()], false)?;
    assert!(doc.object_state_index().is_locked(&mesh));
    doc.set_objects_locked(&[part.clone()], false)?;
    assert!(doc.object_state_index().is_locked(&deformer));
    let saved = doc.save(&dir.path().join("locked.zipzi"))?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(
        reopened.object_state_index().state(&mesh),
        doc.object_state_index().state(&mesh)
    );
    doc.undo()?;
    assert!(doc.object_state_index().state(&part).explicit.locked);
    Ok(())
}
#[test]
fn deformer_locks_protect_descendants_and_preserve_their_explicit_locks() -> anyhow::Result<()> {
    let (mut doc, dir) = support::sample_document_with_scene_objects()?;
    let parent = object(ObjectKind::Deformer, 501);
    let child = object(ObjectKind::Deformer, 502);
    let mesh = ObjectRef::new(ObjectKind::Mesh, doc.layers()[1].id.clone());
    doc.set_objects_locked(&[parent.clone()], true)?;
    assert!(doc.ensure_editable(&[parent.clone()]).is_err());
    for descendant in [&child, &mesh] {
        let state = doc.object_state(descendant);
        assert!(!state.explicit.locked);
        assert_eq!(state.locked_by, [parent.clone()]);
        assert!(
            doc.ensure_editable(std::slice::from_ref(descendant))
                .is_err()
        );
    }
    let adjustment = DeformerAdjustment {
        translation: zipzi_editor_core::ModelVector { x: 3., y: 2. },
        angle: 0.,
        scale: 1.,
    };
    assert!(doc.adjust_deformer(&parent, adjustment).is_err());
    assert!(doc.adjust_deformer(&child, adjustment).is_err());
    doc.select_object(mesh.clone())?;
    assert!(doc.preview_name("Locked mesh").is_err());
    let plan =
        doc.plan_tree_deletion(PaletteProjection::Deformation, std::slice::from_ref(&mesh))?;
    let locks = plan.page(zipzi_contract::authoring::DeletionSection::Locks, 0, 1)?;
    assert!(matches!(
        &locks.rows[..],
        [zipzi_contract::authoring::DeletionRow::Lock { blocker }] if blocker.source_id == parent.id
    ));
    doc.set_objects_locked(&[child.clone()], true)?;
    doc.undo()?;
    let state = doc.object_state(&child);
    assert!(!state.explicit.locked);
    assert!(state.locked());
    doc.redo()?;
    doc.set_objects_locked(&[parent.clone()], false)?;
    assert!(!doc.object_state(&parent).locked());
    assert!(doc.object_state(&child).explicit.locked);
    assert_eq!(doc.object_state(&mesh).locked_by, [child.clone()]);
    let saved = doc.save(&dir.path().join("local-locks.zipzi"))?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(reopened.object_state(&mesh), doc.object_state(&mesh));
    doc.set_objects_locked(&[child], false)?;
    doc.preview_name("Editable mesh")?;
    doc.finish_edit()?;
    Ok(())
}

#[test]
fn slot_locks_protect_placeholders_and_members_without_locking_the_parent_bone()
-> anyhow::Result<()> {
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat");
    let assets = tempfile::tempdir()?;
    let path = assets.path().join("actor.json");
    std::fs::copy(fixtures.join("export/ordered-constraints.json"), &path)?;
    std::fs::copy(
        fixtures.join("dating/dating.atlas"),
        assets.path().join("actor.atlas"),
    )?;
    std::fs::copy(
        fixtures.join("dating/tile.png"),
        assets.path().join("tile.png"),
    )?;
    let (mut doc, _) = Document::import_spine(&path)?;
    let model = doc.skeletal_document();
    for slot in &model.rig().unwrap().slots {
        let bone = ObjectRef::new(ObjectKind::Bone, &slot.bone_id);
        let children: Vec<_> = slot
            .placeholders
            .iter()
            .map(|placeholder| ObjectRef::new(ObjectKind::Placeholder, &placeholder.id))
            .chain(slot.members.iter().map(|member| {
                let kind = if member.mesh_id().is_some() {
                    ObjectKind::Mesh
                } else {
                    ObjectKind::ControlShape
                };
                ObjectRef::new(kind, member.target_id())
            }))
            .collect();
        assert!(!children.is_empty());
        let slot = ObjectRef::new(ObjectKind::Slot, &slot.id);
        doc.set_objects_locked(std::slice::from_ref(&slot), true)?;
        let builder = doc.skeletal_document().builder();
        doc.ensure_editable(std::slice::from_ref(&bone))?;
        builder.authoring_unlocked(&bone.id)?;
        for child in &children {
            let state = doc.object_state(child);
            assert!(!state.explicit.locked);
            assert_eq!(state.locked_by, [slot.clone()]);
            let error = builder.authoring_unlocked(&child.id).unwrap_err();
            assert_eq!(error.code, "OBJECT_LOCKED");
            assert_eq!(error.message, slot.id);
        }
        doc.undo()?;
        assert!(
            children
                .iter()
                .all(|child| !doc.object_state(child).locked())
        );
        doc.redo()?;
        assert!(
            children
                .iter()
                .all(|child| doc.object_state(child).locked())
        );
        doc.set_objects_locked(std::slice::from_ref(&slot), false)?;
    }
    Ok(())
}

#[test]
fn locked_selection_is_inspectable_but_direct_writes_and_structure_moves_fail() -> anyhow::Result<()>
{
    let (mut doc, _dir) = support::sample_document_with_parts()?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, doc.layers()[0].id.clone());
    let parent = object(ObjectKind::Part, 101);
    let destination = object(ObjectKind::Part, 102);
    doc.set_objects_locked(&[mesh.clone()], true)?;
    doc.select_objects(vec![mesh.clone()])?;
    assert!(doc.select_canvas_objects(vec![mesh.clone()]).is_err());
    assert!(doc.preview_name("changed").is_err());
    assert!(doc.preview_opacity(0.4).is_err());
    assert!(
        doc.move_organization(
            &mesh,
            OrganizationDestination::Part(Some(destination.id.clone()))
        )
        .is_err()
    );
    assert!(
        doc.move_organization(
            &parent,
            OrganizationDestination::Part(Some(destination.id.clone()))
        )
        .is_err()
    );
    assert!(
        doc.reorder_tree(false, &parent, &destination, ReorderPosition::Before)
            .is_err()
    );
    assert_eq!(doc.history_lengths(), (1, 0));
    doc.set_object_visible(
        &zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::Mesh, &mesh.id),
        false,
    )?;
    assert!(doc.object_state_index().is_locked(&mesh));
    doc.set_objects_locked(&[parent.clone()], true)?;
    assert!(
        doc.set_object_property(&parent, "name", serde_json::json!("changed"))
            .is_err()
    );
    Ok(())
}
#[test]
fn lock_undo_redo_reuse_frames_and_live_picking_skips_locked_top_surface() -> anyhow::Result<()> {
    let (mut editor, _dir) = setup()?;
    let first = editor.preview()?.canvas.unwrap();
    assert!(editor.present_frame(first.clone()));
    let top = ObjectRef::new(
        ObjectKind::Mesh,
        editor
            .layers()
            .into_iter()
            .find(|l| l.name == "Second")
            .unwrap()
            .id,
    );
    let lower = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    let evaluations = editor.evaluation_count();
    editor.execute(EditorCommand::SelectObject(top.clone()))?;
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![top.clone()],
        locked: true,
    })?;
    assert!(editor.preview_if_needed()?.is_none());
    assert_eq!(editor.overlay().vertices.len(), 4);
    assert!(editor.overlay().vertices.iter().all(|v| !v.editable));
    assert!(editor.overlay().handles.iter().all(|h| !h.editable));
    assert!(!editor.overlay().accent_lines.is_empty());
    let point = first.transform.to_viewport(ModelPoint { x: 128., y: 128. });
    let picks = editor.pick_candidates(point, Some(first.version));
    assert!(!picks.iter().any(|p| p.object == top));
    assert!(picks.iter().any(|p| p.object == lower));
    assert!(
        editor
            .execute(EditorCommand::SelectCanvasObjects(vec![top.clone()]))
            .is_err()
    );
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point,
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(&mut editor, CanvasInput::Up { point })?;
    assert_eq!(editor.document().unwrap().context().selection, Some(lower));
    editor.execute(EditorCommand::Undo)?;
    assert!(
        !editor
            .document()
            .unwrap()
            .object_state_index()
            .is_locked(&top)
    );
    editor.execute(EditorCommand::Redo)?;
    assert!(
        editor
            .document()
            .unwrap()
            .object_state_index()
            .is_locked(&top)
    );
    let after = editor.preview()?.canvas.unwrap();
    assert!(Arc::ptr_eq(&first.geometry, &after.geometry));
    assert_eq!(editor.evaluation_count(), evaluations);
    Ok(())
}
#[test]
fn locking_during_a_drag_cancels_unpublished_geometry_and_late_pointer_events() -> anyhow::Result<()>
{
    let (mut editor, _dir) = setup()?;
    let selected = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    let original = editor.document().unwrap().selected_vertex_positions();
    let point = editor.overlay().vertices[0].position;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point,
            shift: false,
            alt: false,
        },
    )?;
    let moved = ViewportPoint {
        x: point.x + 30.,
        y: point.y + 20.,
    };
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Move {
            point: moved,
            left_down: true,
        },
    )?;
    assert!(editor.document().unwrap().has_pending_edit());
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![selected],
        locked: true,
    })?;
    crate::support::pointer_input(&mut editor, CanvasInput::Up { point: moved })?;
    assert!(!editor.gesture_active());
    assert!(!editor.document().unwrap().has_pending_edit());
    assert_eq!(
        editor.document().unwrap().selected_vertex_positions(),
        original
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    Ok(())
}
#[test]
fn rectangle_selection_never_adds_locked_objects_or_components() -> anyhow::Result<()> {
    let (mut editor, _dir) = setup()?;
    let objects: Vec<_> = editor
        .layers()
        .iter()
        .map(|l| ObjectRef::new(ObjectKind::Mesh, &l.id))
        .collect();
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: objects.clone(),
        locked: true,
    })?;
    editor.execute(EditorCommand::SelectObjects(objects))?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Down {
            primary: false,
            point: ViewportPoint { x: 0., y: 0. },
            shift: false,
            alt: false,
        },
    )?;
    crate::support::pointer_input(
        &mut editor,
        CanvasInput::Up {
            point: ViewportPoint { x: 512., y: 512. },
        },
    )?;
    assert!(editor.document().unwrap().context().selections.is_empty());
    assert!(editor.overlay().vertices.is_empty());
    Ok(())
}

#[test]
fn parameter_preview_and_visibility_remain_available_on_locked_binding_targets()
-> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_binding(true)?;
    let target = doc.context().selection.clone().unwrap();
    let binding = doc.object_index().bindings[0].reference.clone();
    let parameter = doc.parameters()[0].id.clone();
    doc.set_objects_locked(&[target.clone()], true)?;
    assert!(doc.ensure_editable(&[binding.clone()]).is_err());
    doc.open_binding(binding.clone())?;
    doc.set_preview_parameter(&parameter, 0.5)?;
    assert_eq!(doc.parameters()[0].value, 0.5);
    doc.preview_keyform(&binding, 1)?;
    assert_eq!(doc.parameters()[0].value, 1.);
    doc.set_object_visible(
        &zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::Mesh, &target.id),
        false,
    )?;
    assert!(!doc.layers()[0].visible);
    assert!(doc.object_state_index().is_locked(&target));
    Ok(())
}

#[test]
fn rename_history_still_refreshes_canvas_labels_after_lock_history_optimization()
-> anyhow::Result<()> {
    let (mut editor, _dir) = setup()?;
    let object = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    let original = editor.document().unwrap().selected_layer().unwrap().name;
    editor.execute(EditorCommand::PreviewName("Renamed".into()))?;
    editor.execute(EditorCommand::FinishEdit)?;
    assert_eq!(
        editor
            .preview()?
            .canvas
            .unwrap()
            .geometry
            .index
            .name(&object),
        "Renamed"
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .preview()?
            .canvas
            .unwrap()
            .geometry
            .index
            .name(&object),
        original
    );
    Ok(())
}
