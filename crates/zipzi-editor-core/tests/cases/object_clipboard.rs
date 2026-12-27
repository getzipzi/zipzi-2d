use super::support::{self, object};
use zipzi_core::{document::HierarchyProjection, state::PasteDestination as Target};
use zipzi_editor_core::{
    Document, Editor, EditorCommand as C, ObjectKind as K, ObjectRef as O, SceneObjectType as T,
};

fn paste(e: &mut Editor, target: Target) -> anyhow::Result<Vec<O>> {
    let d = e.active_id().unwrap();
    let plan = e.plan_object_paste(d, target, "Copy")?;
    Ok(e.execute_object_paste(d, &plan)?.suggested_selection)
}

fn create(doc: &mut Document, kind: T, parent: &[O]) -> anyhow::Result<O> {
    let plan = doc.plan_scene_object_creation(kind, "Item".into(), parent)?;
    Ok(doc
        .execute_scene_object_creation(&plan)?
        .suggested_selection[0]
        .clone())
}

#[test]
fn noncontiguous_selection_is_a_single_ordered_batch_and_history_restores_primary()
-> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let mut rows = vec![];
    for _ in 0..4 {
        rows.push(create(&mut doc, T::Mesh, std::slice::from_ref(&part))?);
    }
    let model = doc.skeletal_document();
    let tree = model.hierarchy_layout(HierarchyProjection::Part);
    rows.sort_by_key(|r| tree.rank(&r.id));
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    let before = e.document().unwrap().history_lengths().0;
    assert_eq!(
        e.copy_objects(d, &[rows[2].clone(), rows[0].clone(), rows[2].clone()])?,
        2
    );
    let prior = vec![rows[1].clone(), rows[3].clone()];
    e.execute(C::SelectObjects(prior.clone()))?;
    let first = paste(&mut e, Target::Original)?;
    assert_eq!(e.workspace_selection(), first);
    assert_eq!(
        e.document().unwrap().context().selection.as_ref(),
        first.last()
    );
    assert_eq!(e.document().unwrap().history_lengths(), (before + 1, 0));
    let second = paste(&mut e, Target::Original)?;
    let model = e.document().unwrap().skeletal_document();
    let tree = model.hierarchy_layout(HierarchyProjection::Part);
    let expected = [
        &rows[0], &rows[1], &rows[2], &first[1], &first[0], &second[1], &second[0], &rows[3],
    ]
    .map(|o| o.id.as_str());
    assert_eq!(tree.siblings(&rows[0].id).unwrap(), expected);
    assert_ne!(
        model.mesh(&first[0].id).unwrap().runtime_id,
        model.mesh(&second[0].id).unwrap().runtime_id
    );
    e.execute(C::Undo)?;
    assert_eq!(e.workspace_selection(), first);
    e.execute(C::Undo)?;
    assert_eq!(e.workspace_selection(), prior);
    e.execute(C::Redo)?;
    assert_eq!(e.workspace_selection(), first);
    e.execute(C::Redo)?;
    assert_eq!(e.workspace_selection(), second);
    e.execute(C::Undo)?;
    let replacement = paste(&mut e, Target::Original)?;
    assert_ne!(replacement, second);
    let m = e.document().unwrap().skeletal_document();
    let tree = m.hierarchy_layout(HierarchyProjection::Part);
    assert_eq!(
        tree.rank(&replacement[1].id).unwrap(),
        tree.rank(&first[0].id).unwrap() + 1
    );
    Ok(())
}

#[test]
fn part_closure_deduplicates_and_reconnects_references_across_roots() -> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_scene_objects()?;
    let original = doc.skeletal_document();
    let part = object(K::Part, 103);
    let target = object(K::Part, 102);
    let mesh = |part: &O| {
        O::new(
            K::Mesh,
            original
                .mesh_order()
                .iter()
                .find(|id| original.mesh(id).unwrap().part_id == part.id)
                .unwrap(),
        )
    };
    let child = mesh(&part);
    let outside = mesh(&object(K::Part, 101));
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    let host = e.runtime_host();
    let session = e.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Mask", |cmd| {
        let mut m = original.mesh(&outside.id).unwrap().clone();
        m.masks.push(child.id.clone());
        cmd.replace_mesh(m)
    })?;
    e.sync_runtime()?;
    e.copy_objects(d, &[child.clone(), part.clone(), outside.clone()])?;
    let plan = e.plan_object_paste(d, Target::Original, "Copy")?;
    let map = &plan.effects().copied_ids;
    assert_eq!(plan.effects().created, 4);
    e.execute_object_paste(d, &plan)?;
    assert_eq!(e.workspace_selection().len(), 3);
    let view = e.document().unwrap().view();
    let m = view.model();
    let copy = m.mesh(&map[&child.id]).unwrap();
    assert_eq!(copy.part_id, map[&part.id]);
    assert_eq!(copy.parent(), map[&object(K::Deformer, 502).id]);
    let other = m.mesh(&map[&outside.id]).unwrap();
    assert_eq!(other.part_id, object(K::Part, 101).id);
    assert_eq!(other.masks, [copy.id.clone()]);
    assert_eq!(other.parent(), object(K::Deformer, 501).id);
    let result = paste(&mut e, Target::Part(target.id.clone()))?;
    let m = e.document().unwrap().skeletal_document();
    assert_eq!(m.part(&result[1].id).unwrap().parent_id, target.id);
    assert_eq!(m.mesh(&result[0].id).unwrap().part_id, result[1].id);
    assert_eq!(m.mesh(&result[2].id).unwrap().part_id, target.id);
    assert_eq!(m.mesh(&result[2].id).unwrap().masks, [result[0].id.clone()]);
    Ok(())
}

#[test]
fn frozen_geometry_survives_source_deletion_and_duplicate_does_not_replace_clipboard()
-> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_two_layers()?;
    let model = doc.skeletal_document();
    let original = model.mesh(&model.mesh_order()[0]).unwrap();
    let other = O::new(K::Mesh, &model.mesh_order()[1]);
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[O::new(K::Mesh, &original.id)])?;
    let duplicate = e.plan_object_duplicate(d, &[other], "Copy")?;
    e.execute_object_paste(d, &duplicate)?;
    let host = e.runtime_host();
    let session = e.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Delete original", |cmd| {
        cmd.edit_scene(
            zipzi_sdk::SceneEdit::Delete {
                ids: vec![original.id.clone()],
                scope: zipzi_sdk::SceneCopyScope::Selected,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    })?;
    e.sync_runtime()?;
    let copies = paste(&mut e, Target::Original)?;
    let m = e.document().unwrap().skeletal_document();
    let copy = m.mesh(&copies[0].id).unwrap();
    assert_eq!(copy.base_positions, original.base_positions);
    assert_eq!(copy.texture_asset_id, original.texture_asset_id);
    assert_eq!(copy.name, format!("{} Copy", original.name));
    assert!(m.mesh(&original.id).is_none());
    Ok(())
}

#[test]
fn failed_copy_stale_preview_and_locked_paste_do_not_consume_history_or_clipboard()
-> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_scene_objects()?;
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    let source = object(K::Part, 102);
    let other = object(K::Part, 101);
    let child = object(K::Deformer, 502);
    e.copy_objects(d, std::slice::from_ref(&source))?;
    let stale = e.plan_object_paste(d, Target::Original, "Copy")?;
    e.execute(C::SetObjectsLocked {
        objects: vec![child.clone(), other.clone()],
        locked: true,
    })?;
    assert!(e.execute_object_paste(d, &stale).is_err());
    e.execute(C::SelectObject(child.clone()))?;
    let history = e.document().unwrap().history_lengths();
    assert!(e.copy_objects(d, &[other.clone(), source.clone()]).is_err());
    assert!(
        e.plan_object_paste(d, Target::Part(other.id.clone()), "Copy")
            .is_err()
    );
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert_eq!(e.workspace_selection(), [child]);
    e.execute(C::Undo)?;
    let history = e.document().unwrap().history_lengths();
    assert!(
        e.plan_object_paste(d, Target::Part(uuid::Uuid::new_v4().to_string()), "Copy")
            .is_err()
    );
    assert_eq!(e.document().unwrap().history_lengths(), history);
    let copies = paste(&mut e, Target::Original)?;
    assert_eq!(copies.len(), 1);
    assert_eq!(
        e.document().unwrap().object_index().name(&copies[0]),
        "Body Copy"
    );
    let another = e.new_document()?;
    assert_eq!(e.object_clipboard_count(), 0);
    assert!(
        e.plan_object_paste(another, Target::Original, "Copy")
            .is_err()
    );
    e.close_document(another, true)?;
    assert_eq!(e.object_clipboard_count(), 1);
    Ok(())
}

#[test]
fn weighted_mesh_paste_checks_the_live_owner_but_allows_locked_influences() -> anyhow::Result<()> {
    use zipzi_contract::kernel_commands::MeshBindTarget;

    let (mut doc, _assets) = support::rectangle_document(false)?;
    let model = doc.skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let part = O::new(K::Part, &mesh.part_id);
    let owner = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let driver = create(&mut doc, T::Bone, &[part])?;
    let mut editor = support::editor_from_document(doc);
    let d = editor.active_id().unwrap();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Attach weighted mesh", |commands| {
        commands.bind_meshes(
            vec![mesh.id.clone()],
            MeshBindTarget::Weighted {
                bones: vec![driver.id.clone()],
            },
            Default::default(),
            Default::default(),
            &Default::default(),
        )?;
        commands.set_mesh_attachment(&mesh.id, &owner.id, Default::default())
    })?;
    editor.sync_runtime()?;
    editor.copy_objects(d, &[O::new(K::Mesh, &mesh.id)])?;
    for bone in [&driver, &owner] {
        editor.execute(C::SetObjectsLocked {
            objects: vec![bone.clone()],
            locked: true,
        })?;
    }
    let history = editor.document().unwrap().history_lengths();
    assert!(
        editor
            .plan_object_paste(d, Target::Original, "Copy")
            .is_err()
    );
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    editor.execute(C::Undo)?;
    let copies = paste(&mut editor, Target::Original)?;
    let model = editor.document().unwrap().skeletal_document();
    assert_eq!(
        model.mesh_attachment(&copies[0].id),
        Some(owner.id.as_str())
    );
    assert_eq!(
        model.mesh(&copies[0].id).unwrap().skinning,
        model.mesh(&mesh.id).unwrap().skinning
    );
    Ok(())
}

#[test]
fn parameters_merge_membership_once_and_keep_independent_runtime_ids() -> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_parameter_groups()?;
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    let group = object(K::ParameterGroup, 101);
    let inside = object(K::Parameter, 3);
    let outside = object(K::Parameter, 2);
    e.copy_objects(d, &[inside.clone(), group, outside.clone()])?;
    let plan = e.plan_object_paste(d, Target::Original, "Copy")?;
    let map = &plan.effects().copied_ids;
    e.execute_object_paste(d, &plan)?;
    let m = e.document().unwrap().skeletal_document();
    assert_eq!(m.parameter_order().len(), 9);
    assert_eq!(
        m.organization_owner(&map[&inside.id]),
        Some(map[&object(K::ParameterGroup, 102).id].as_str())
    );
    assert_eq!(
        m.organization_owner(&map[&outside.id]),
        m.organization_owner(&outside.id)
    );
    assert_ne!(
        m.parameter(&map[&inside.id]).unwrap().runtime_id,
        m.parameter(&inside.id).unwrap().runtime_id
    );
    assert_eq!(e.workspace_selection().len(), 3);
    let target = object(K::ParameterGroup, 104);
    let result = paste(&mut e, Target::ParameterGroup(target.id.clone()))?;
    let m = e.document().unwrap().skeletal_document();
    assert_eq!(
        m.organization_owner(&result[1].id),
        Some(target.id.as_str())
    );
    assert_eq!(
        m.organization_owner(&result[2].id),
        Some(target.id.as_str())
    );
    Ok(())
}

#[test]
fn bone_copy_does_not_expand_chain_and_slot_restores_skin_links_on_redo() -> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let arm = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let elbow = create(&mut doc, T::Bone, std::slice::from_ref(&arm))?;
    let hand = create(&mut doc, T::Bone, std::slice::from_ref(&elbow))?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&hand))?;
    let sword = create(&mut doc, T::Mesh, std::slice::from_ref(&slot))?;
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[arm.clone(), hand.clone()])?;
    let copies = paste(&mut e, Target::Original)?;
    let model = e.document().unwrap().skeletal_document();
    assert_eq!(model.bone_order().len(), 5);
    assert_eq!(
        model.bone(&copies[1].id).unwrap().parent_bone(),
        Some(elbow.id.as_str())
    );
    assert_eq!(model.slot_order().len(), 1);
    let skin = &model.skin_order()[0];
    let setup = model
        .slot(&slot.id)
        .unwrap()
        .setup_placeholder_id
        .as_ref()
        .unwrap();
    e.copy_objects(d, &[hand, elbow, slot.clone(), sword.clone()])?;
    let plan = e.plan_object_paste(d, Target::Original, "Copy")?;
    assert_eq!(plan.effects().affected_skins.len(), 1);
    assert!(plan.effects().detached_meshes.is_empty());
    let new_setup = &plan.effects().copied_ids[setup];
    let copies = e.execute_object_paste(d, &plan)?.suggested_selection;
    let check = |e: &Editor| {
        let next = e.document().unwrap().skeletal_document();
        assert_eq!(
            next.bone(&copies[0].id).unwrap().parent_bone(),
            Some(copies[1].id.as_str())
        );
        let new_slot = next.slot(&copies[2].id).unwrap();
        assert_eq!(new_slot.bone_id, copies[0].id);
        assert_eq!(new_slot.setup_placeholder_id.as_ref(), Some(new_setup));
        assert_eq!(new_slot.members[0].mesh_id(), Some(copies[3].id.as_str()));
        assert!(
            next.skin(skin)
                .unwrap()
                .entries
                .iter()
                .any(|s| s.slot_id == new_slot.id
                    && &s.placeholder_id == new_setup
                    && s.target_id == copies[3].id)
        );
    };
    check(&e);
    e.execute(C::Undo)?;
    assert_eq!(
        e.document().unwrap().skeletal_document().skin(skin),
        model.skin(skin)
    );
    e.execute(C::Redo)?;
    check(&e);
    e.copy_objects(d, std::slice::from_ref(&sword))?;
    let detached = e.plan_object_paste(d, Target::Original, "Copy")?;
    assert_eq!(detached.effects().detached_meshes.len(), 1);
    assert!(detached.effects().affected_skins.is_empty());
    e.copy_objects(d, &[slot])?;
    let placed = paste(&mut e, Target::Bone(arm.id.clone()))?;
    let after = e.document().unwrap().skeletal_document();
    let copy = after.slot(&placed[0].id).unwrap();
    assert_eq!(copy.bone_id, arm.id);
    assert_ne!(copy.members[0].mesh_id(), Some(sword.id.as_str()));
    assert!(
        after
            .skin(skin)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.slot_id == copy.id)
    );
    Ok(())
}

#[test]
fn texture_copy_uses_frozen_pixels_but_mesh_only_shares_the_live_texture() -> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_two_layers()?;
    let model = doc.skeletal_document();
    let texture = O::new(K::Texture, &model.asset_order()[0]);
    let mesh = O::new(K::Mesh, &model.mesh_order()[0]);
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[texture.clone(), mesh.clone()])?;
    let host = e.runtime_host();
    let session = e.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Clear texture", |cmd| {
        cmd.clear_image(&texture.id)
    })?;
    e.sync_runtime()?;
    let result = paste(&mut e, Target::Original)?;
    let next = e.document().unwrap().skeletal_document();
    assert_eq!(
        next.asset(&result[0].id).unwrap().content,
        model.asset(&texture.id).unwrap().content
    );
    assert_eq!(
        next.mesh(&result[1].id).unwrap().texture_asset_id.as_str(),
        result[0].id
    );
    assert_eq!(
        next.mesh(&mesh.id).unwrap().texture_asset_id.as_str(),
        texture.id
    );
    assert_eq!(
        support::published_snapshot(&host, session)?
            .resources()
            .len(),
        1
    );
    e.copy_objects(d, &[mesh])?;
    let copies = paste(&mut e, Target::Original)?;
    let next = e.document().unwrap().skeletal_document();
    assert_eq!(
        next.mesh(&copies[0].id).unwrap().texture_asset_id.as_str(),
        texture.id
    );
    assert_eq!(next.asset_order().len(), 2);
    Ok(())
}

#[test]
fn mesh_binding_samples_are_remapped_and_locked_external_driver_is_shared() -> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_binding(true)?;
    let model = doc.skeletal_document();
    let binding = model.binding(&model.binding_order()[0]).unwrap();
    let mesh = O::new(K::Mesh, &binding.mesh_id);
    let driver = O::new(K::Parameter, &binding.axes[0].parameter_id);
    let sample = O::new(K::BindingSample, &binding.axes[0].samples[0].id);
    let session = doc.runtime_session_id();
    let mut e = support::editor_from_document(doc);
    let host = e.runtime_host();
    let client = host.write().register_client()?;
    let mut flags = model.editor_state().clone();
    flags.objects.entry(driver.id.clone()).or_default().locked = true;
    support::publish_host(&host, client, session, "Lock driver", |cmd| {
        cmd.replace_editor_state(flags)
    })?;
    e.sync_runtime()?;
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[mesh.clone(), sample.clone()])?;
    assert!(e.copy_objects(d, &[sample]).is_err());
    let plan = e.plan_object_paste(d, Target::Original, "Copy")?;
    let map = &plan.effects().copied_ids;
    let result = e.execute_object_paste(d, &plan)?;
    assert_eq!(result.suggested_selection.len(), 2);
    let next = e.document().unwrap().skeletal_document();
    let copy = next.binding(&map[&binding.id]).unwrap();
    assert_eq!(copy.mesh_id, map[&mesh.id]);
    assert_eq!(copy.axes[0].parameter_id, driver.id);
    assert_ne!(copy.axes[0].id, binding.axes[0].id);
    for (old, new) in binding.axes[0].samples.iter().zip(&copy.axes[0].samples) {
        assert_eq!(new.id, map[&old.id]);
    }
    assert_eq!(binding.columns, copy.columns);
    Ok(())
}

#[test]
fn attachments_keep_unavailable_and_empty_files_distinct() -> anyhow::Result<()> {
    use zipzi_core::document::{AttachmentEdit, PackageAttachment};
    let mut e = support::new_editor()?;
    let d = e.active_id().unwrap();
    let host = e.runtime_host();
    let session = e.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    let missing = object(K::Attachment, 30);
    let empty = object(K::Attachment, 31);
    support::publish_host(&host, client, session, "Seed attachments", |c| {
        for (obj, path) in [(&missing, "audio/a.wav"), (&empty, "audio/a_copy.wav")] {
            c.edit_attachment(AttachmentEdit::Create {
                id: obj.id.clone(),
                path: path.into(),
            })?;
        }
        let expected = PackageAttachment {
            id: empty.id.clone(),
            path: "audio/a_copy.wav".into(),
            bytes: None,
        };
        c.edit_attachment(AttachmentEdit::Replace {
            attachment: PackageAttachment {
                bytes: Some(Default::default()),
                ..expected.clone()
            },
            expected,
        })
    })?;
    e.sync_runtime()?;
    e.copy_objects(d, &[empty, missing])?;
    let first = paste(&mut e, Target::Original)?;
    let second = paste(&mut e, Target::Original)?;
    let m = e.document().unwrap().skeletal_document();
    assert_eq!(
        m.attachment(&first[0].id).unwrap().bytes,
        Some(Default::default())
    );
    let unloaded = m.attachment(&first[1].id).unwrap();
    assert_eq!(unloaded.bytes, None);
    assert_eq!(unloaded.path, "audio/a_copy2.wav");
    assert_eq!(
        m.attachment(&second[1].id).unwrap().path,
        "audio/a_copy3.wav"
    );
    Ok(())
}

#[test]
fn full_part_reopens_with_copied_offscreen_and_without_a_clipboard() -> anyhow::Result<()> {
    let (doc, assets) = support::sample_document_with_scene_objects()?;
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    let part = object(K::Part, 101);
    let offscreen = object(K::Offscreen, 601);
    e.copy_objects(d, &[part, offscreen])?;
    let copies = paste(&mut e, Target::Original)?;
    let task = e.prepare_save(d, &assets.path().join("pasted.zipzi"), false)?;
    let receipt = e.finish_save(&mut task.run())?;
    let reopened = support::editor_from_document(Document::open(&receipt.path)?);
    let m = reopened.document().unwrap().skeletal_document();
    assert_eq!(m.offscreen(&copies[1].id).unwrap().part_id, copies[0].id);
    assert_eq!(m.mesh_order().len(), 4);
    assert_eq!(m.transform_order().len(), 4);
    assert_eq!(reopened.object_clipboard_count(), 0);
    Ok(())
}

#[test]
fn glue_endpoints_use_the_entire_batch_and_unselected_meshes_need_review() -> anyhow::Result<()> {
    let (mut doc, _assets) = support::sample_document_with_two_layers()?;
    let model = doc.skeletal_document();
    let [a, b] = [0, 1].map(|i| O::new(K::Mesh, &model.mesh_order()[i]));
    let glue = object(K::Glue, 700);
    let plan = doc.plan_scene_authoring(zipzi_sdk::SceneEdit::Create {
        id: glue.id.clone(),
        name: "Seam".into(),
        object: zipzi_sdk::SceneCreate::Glue {
            a: a.id.clone().into(),
            b: b.id.clone().into(),
        },
        part_id: None,
        parent_id: None,
        before: None,
        deformation_before: None,
    })?;
    doc.execute_scene_authoring(&plan)?;
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[glue.clone(), b.clone()])?;
    let history = e.document().unwrap().history_lengths();
    let plan = e.plan_object_paste(d, Target::Original, "Copy")?;
    assert_eq!(
        plan.effects().shared_glue_endpoints,
        [model.mesh(&a.id).unwrap().name.clone()]
    );
    drop(plan);
    assert_eq!(e.document().unwrap().history_lengths(), history);
    e.copy_objects(d, &[glue, b, a])?;
    let plan = e.plan_object_paste(d, Target::Original, "Copy")?;
    assert!(plan.effects().shared_glue_endpoints.is_empty());
    let result = e.execute_object_paste(d, &plan)?.suggested_selection;
    let m = e.document().unwrap().skeletal_document();
    let copy = m.glue(&result[0].id).unwrap();
    assert_eq!(copy.mesh_a_id.as_str(), result[2].id);
    assert_eq!(copy.mesh_b_id.as_str(), result[1].id);
    Ok(())
}

#[test]
fn overlapping_chains_duplicate_once_without_slots_or_implicit_selection() -> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let a = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let b = create(&mut doc, T::Bone, std::slice::from_ref(&a))?;
    let c = create(&mut doc, T::Bone, std::slice::from_ref(&b))?;
    let other = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    create(&mut doc, T::Slot, std::slice::from_ref(&c))?;
    let mut editor = support::editor_from_document(doc);
    let d = editor.active_id().unwrap();
    editor.copy_objects(d, std::slice::from_ref(&part))?;
    let plan =
        editor.plan_object_subtree_duplicate(d, &[b.clone(), other.clone(), a.clone()], "copy")?;
    assert_eq!(plan.effects().created, 4);
    let map = &plan.effects().copied_ids;
    editor.execute_object_paste(d, &plan)?;
    assert_eq!(editor.object_clipboard_count(), 1);
    assert_eq!(
        editor.workspace_selection(),
        &[
            O::new(K::Bone, &map[&b.id]),
            O::new(K::Bone, &map[&other.id]),
            O::new(K::Bone, &map[&a.id])
        ]
    );
    let state = editor.document().unwrap().skeletal_document();
    assert_eq!(state.bone_order().len(), 8);
    assert_eq!(state.slot_order().len(), 1);
    assert_eq!(
        state.bone(&map[&c.id]).unwrap().parent_bone(),
        Some(map[&b.id].as_str())
    );
    editor.execute(C::Undo)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone_order()
            .len(),
        4
    );
    Ok(())
}

#[test]
fn deformation_subtree_follows_actual_parent_and_clipboard_is_per_document() -> anyhow::Result<()> {
    let (doc, _temp) = support::sample_document_with_scene_objects()?;
    let state = doc.skeletal_document();
    let root = object(K::Deformer, 502);
    let mesh = state
        .mesh_order()
        .iter()
        .find(|m| state.scene_deformer_parent(m) == Some(root.id.as_str()))
        .unwrap();
    let mut editor = support::editor_from_document(doc);
    let first = editor.active_id().unwrap();
    editor.copy_objects(first, std::slice::from_ref(&root))?;
    let second = editor.new_document()?;
    assert_eq!(editor.object_clipboard_count(), 0);
    assert!(
        editor
            .plan_object_paste(second, Target::Original, "copy")
            .is_err()
    );
    editor.activate(first)?;
    let plan = editor.plan_object_subtree_duplicate(first, std::slice::from_ref(&root), "copy")?;
    let map = &plan.effects().copied_ids;
    assert_eq!(plan.selection(), &[O::new(K::Deformer, &map[&root.id])]);
    editor.execute_object_paste(first, &plan)?;
    let after = editor.document().unwrap().skeletal_document();
    assert_eq!(after.mesh(&map[mesh]).unwrap().parent(), map[&root.id]);
    assert_eq!(after.mesh(mesh).unwrap().parent(), root.id);
    let plain = editor.plan_object_paste(first, Target::Original, "copy")?;
    assert_eq!(plain.effects().created, 1);
    assert!(!plain.effects().copied_ids.contains_key(mesh));
    Ok(())
}

#[test]
fn model3_and_cdi_copy_metadata_only_and_reject_duplicate_member_targets() -> anyhow::Result<()> {
    use zipzi_core::document::{
        CdiCombinedSet, CdiParameterRef, ModelHitArea, ModelParameterGroup, ModelTargetRef,
        ReferenceEntry,
    };
    let (doc, _tmp) = support::combined_animation_document()?;
    let state = doc.skeletal_document();
    let session = doc.runtime_session_id();
    let mut editor = support::editor_from_document(doc);
    let d = editor.active_id().unwrap();
    let fresh = || uuid::Uuid::new_v4().to_string();
    let parameter = state.parameter_order()[0].clone();
    let group = ModelParameterGroup {
        id: fresh(),
        name: "EyeBlink".into(),
        parameters: vec![ReferenceEntry {
            id: fresh(),
            target: ModelTargetRef::Resolved {
                object_id: parameter.clone(),
            },
        }],
        extensions: Default::default(),
    };
    let other = ModelParameterGroup {
        id: fresh(),
        name: "LipSync".into(),
        parameters: vec![],
        extensions: Default::default(),
    };
    let area = ModelHitArea {
        id: fresh(),
        name: "Head".into(),
        mesh: ModelTargetRef::Resolved {
            object_id: state.mesh_order()[0].clone(),
        },
        extensions: Default::default(),
    };
    let set = CdiCombinedSet {
        id: fresh(),
        members: vec![ReferenceEntry {
            id: fresh(),
            target: CdiParameterRef::Resolved {
                parameter_id: parameter,
            },
        }],
    };
    let empty = CdiCombinedSet {
        id: fresh(),
        members: vec![],
    };
    let mut model = state.model3_settings().clone();
    let mut display = state.display_info().clone();
    model.groups = Some(vec![group.clone(), other.clone()]);
    model.hit_areas = Some(vec![area.clone()]);
    display.combined_parameters = Some(vec![set.clone(), empty.clone()]);
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Seed metadata", |c| {
        c.replace_model3_settings(model)?;
        c.replace_display_info(display)
    })?;
    editor.sync_runtime()?;
    let member = O::new(K::ModelParameterMember, &group.parameters[0].id);
    let combined = O::new(K::CdiCombinedMember, &set.members[0].id);
    editor.copy_objects(
        d,
        &[
            combined.clone(),
            O::new(K::ModelParameterGroup, &group.id),
            member.clone(),
            O::new(K::ModelHitArea, &area.id),
            O::new(K::CdiCombinedSet, &set.id),
        ],
    )?;
    assert!(
        editor
            .plan_object_paste(d, Target::CdiCombinedSet(empty.id.clone()), "Copy")
            .is_err()
    );
    let before = editor.document().unwrap().history_lengths();
    let result = paste(&mut editor, Target::Original)?;
    assert_eq!(
        editor.document().unwrap().history_lengths(),
        (before.0 + 1, 0)
    );
    let after = editor.document().unwrap().skeletal_document();
    assert_eq!(after.mesh_order(), state.mesh_order());
    assert_eq!(after.parameter_order(), state.parameter_order());
    let copy = &after.model3_settings().groups.as_ref().unwrap()[1];
    assert_eq!(copy.id, result[1].id);
    assert_eq!(copy.name, "EyeBlink Copy");
    assert_eq!(copy.parameters.len(), 1);
    assert_eq!(copy.parameters[0].id, result[2].id);
    assert_eq!(copy.parameters[0].target, group.parameters[0].target);
    let hit = &after.model3_settings().hit_areas.as_ref().unwrap()[1];
    assert_eq!(hit.id, result[3].id);
    assert_eq!(hit.mesh, area.mesh);
    let copied_set = &after.display_info().combined_parameters.as_ref().unwrap()[1];
    assert_eq!(copied_set.id, result[4].id);
    assert_eq!(copied_set.members.len(), 1);
    assert_eq!(copied_set.members[0].id, result[0].id);
    assert_eq!(copied_set.members[0].target, set.members[0].target);
    editor.execute(C::Undo)?;
    assert_eq!(editor.document().unwrap().history_lengths(), (before.0, 1));
    editor.execute(C::Redo)?;
    assert_eq!(editor.workspace_selection(), result);
    for (row, destination) in [
        (member, Target::ModelParameterGroup(other.id.clone())),
        (combined, Target::CdiCombinedSet(empty.id.clone())),
    ] {
        editor.copy_objects(d, &[row])?;
        assert!(
            editor
                .plan_object_paste(d, Target::Original, "Copy")
                .is_err()
        );
        let selected = paste(&mut editor, destination.clone())?;
        let history = editor.document().unwrap().history_lengths();
        assert!(editor.plan_object_paste(d, destination, "Copy").is_err());
        assert_eq!(editor.document().unwrap().history_lengths(), history);
        assert_eq!(editor.workspace_selection(), selected);
    }
    Ok(())
}

#[test]
fn standalone_offscreen_requires_an_explicit_vacant_part_and_never_overwrites() -> anyhow::Result<()>
{
    let (doc, _assets) = support::sample_document_with_scene_objects()?;
    let mut editor = support::editor_from_document(doc);
    let d = editor.active_id().unwrap();
    let old = object(K::Offscreen, 601);
    let source = object(K::Part, 101);
    let dest = object(K::Part, 102);
    let original = editor.document().unwrap().skeletal_document();
    editor.copy_objects(d, std::slice::from_ref(&old))?;
    assert!(
        editor
            .plan_object_paste(d, Target::Original, "Copy")
            .is_err()
    );
    assert!(
        editor
            .plan_object_paste(d, Target::Part(source.id), "Copy")
            .is_err()
    );
    let target = Target::Part(dest.id.clone());
    let copied = paste(&mut editor, target.clone())?;
    let state = editor.document().unwrap().skeletal_document();
    let new = state.offscreen_for_part(&dest.id).unwrap();
    let prior = original.offscreen(&old.id).unwrap();
    assert_eq!(new.id, copied[0].id);
    assert_ne!(new.id, old.id);
    assert_eq!(new.keyforms, prior.keyforms);
    assert_eq!(new.part_keyform_indices, prior.part_keyform_indices);
    assert_eq!(new.masks, prior.masks);
    assert_eq!(state.offscreen(&old.id), Some(prior));
    assert_eq!(state.part_order(), original.part_order());
    assert_eq!(state.mesh_order(), original.mesh_order());
    assert!(editor.plan_object_paste(d, target, "Copy").is_err());
    assert_eq!(editor.workspace_selection(), copied);
    editor.execute(C::Undo)?;
    assert!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .offscreen_for_part(&dest.id)
            .is_none()
    );
    Ok(())
}

#[test]
fn paste_bones_as_children_preserves_frozen_worlds_and_attaches_only_roots() -> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let old = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let root = create(&mut doc, T::Bone, std::slice::from_ref(&old))?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let target = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let other = create(&mut doc, T::Part, &[])?;
    let foreign = create(&mut doc, T::Bone, &[other])?;
    let mut editor = support::editor_from_document(doc);
    let d = editor.active_id().unwrap();
    let set_pose = |e: &mut Editor, row: &O, x, angle, scale| {
        let doc = e.document().unwrap();
        let mut bone = doc.skeletal_document().bone(&row.id).unwrap().clone();
        bone.setup.x = x;
        bone.setup.rotation = angle;
        bone.setup.scale_x = scale;
        e.execute(C::SetBoneSetup {
            bone,
            expected_revision: doc.model_generation(),
        })
    };
    set_pose(&mut editor, &old, 37., 25., 1.2)?;
    set_pose(&mut editor, &child, 12., -10., 1.)?;
    let frozen = editor.document().unwrap().skeletal_document();
    editor.copy_objects(d, &[child.clone(), root.clone()])?;
    set_pose(&mut editor, &old, 79., 64., 1.1)?;
    set_pose(&mut editor, &target, -8., -32., 1.5)?;
    let history = editor.document().unwrap().history_lengths();
    let across = paste(&mut editor, Target::Bone(foreign.id.clone()))?;
    let state = editor.document().unwrap().skeletal_document();
    let copied_root = state.bone_record(&across[1].id).unwrap();
    assert_eq!(copied_root.part(), part.id);
    assert_eq!(copied_root.bone.parent_bone(), Some(foreign.id.as_str()));
    assert_eq!(
        state.bone(&across[0].id).unwrap().parent_bone(),
        Some(across[1].id.as_str())
    );
    editor.execute(C::Undo)?;
    assert_eq!(editor.document().unwrap().history_lengths().0, history.0);
    let copied = paste(&mut editor, Target::Bone(target.id.clone()))?;
    let state = editor.document().unwrap().skeletal_document();
    assert_eq!(
        state.bone(&copied[1].id).unwrap().parent_bone(),
        Some(target.id.as_str())
    );
    assert_eq!(
        state.bone(&copied[0].id).unwrap().parent_bone(),
        Some(copied[1].id.as_str())
    );
    assert_eq!(
        state.bone(&root.id).unwrap().parent_bone(),
        Some(old.id.as_str())
    );
    let world = |s: &zipzi_core::state::DocumentState, o: &O| {
        let index = s.bone_order().iter().position(|id| *id == o.id).unwrap();
        s.prepared_rig().unwrap().unwrap().setup_worlds()[index]
    };
    for (source, copy) in [child, root].iter().zip(&copied) {
        let a = world(&frozen, source);
        let b = world(&state, copy);
        for (left, right) in [
            (a.origin, b.origin),
            (a.x_axis, b.x_axis),
            (a.y_axis, b.y_axis),
        ] {
            assert!((left[0] - right[0]).hypot(left[1] - right[1]) < 1e-4);
        }
    }
    assert_eq!(
        editor.document().unwrap().history_lengths(),
        (history.0 + 1, 0)
    );
    editor.execute(C::Undo)?;
    assert!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&copied[1].id)
            .is_none()
    );
    editor.execute(C::Redo)?;
    assert_eq!(editor.workspace_selection(), copied);
    Ok(())
}

#[test]
fn distribution_requires_explicit_distinct_targets_and_is_atomic() -> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let src = create(&mut doc, T::Part, &[])?;
    let a = create(&mut doc, T::Part, &[])?;
    let b = create(&mut doc, T::Part, &[])?;
    let rows = (0..3)
        .map(|_| create(&mut doc, T::Mesh, std::slice::from_ref(&src)))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &rows)?;
    let targets = vec![a.clone(), b.clone()];
    e.execute(C::SelectObjects(targets.clone()))?;
    let each = Target::Each(targets.iter().map(|o| Target::Part(o.id.clone())).collect());
    assert_eq!(
        e.plan_object_paste(d, Target::Original, "Copy")?
            .selection()
            .len(),
        3
    );
    assert!(paste(&mut e, Target::Each(vec![Target::Part(a.id.clone()); 2])).is_err());
    e.execute(C::SetObjectsLocked {
        objects: vec![b.clone()],
        locked: true,
    })?;
    let history = e.document().unwrap().history_lengths();
    assert!(paste(&mut e, each.clone()).is_err());
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert_eq!(
        e.document().unwrap().skeletal_document().mesh_order().len(),
        3
    );
    e.execute(C::Undo)?;
    e.execute(C::SelectObjects(targets.clone()))?;
    let plan = e.plan_object_paste(d, each, "Copy")?;
    assert_eq!(plan.effects().created, 6);
    let copies = e.execute_object_paste(d, &plan)?.suggested_selection;
    assert_eq!(
        copies
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        6
    );
    let state = e.document().unwrap().skeletal_document();
    for (index, o) in copies.iter().enumerate() {
        assert_eq!(state.mesh(&o.id).unwrap().part_id, targets[index / 3].id);
    }
    e.execute(C::Undo)?;
    assert_eq!(e.workspace_selection(), targets);
    assert_eq!(
        e.document().unwrap().skeletal_document().mesh_order().len(),
        3
    );
    e.execute(C::Redo)?;
    assert_eq!(e.workspace_selection(), copies);
    Ok(())
}

#[test]
fn drawing_contents_keep_the_destination_and_its_composite() -> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let from = create(&mut doc, T::Part, &[])?;
    let to = create(&mut doc, T::Part, &[])?;
    let composite = create(&mut doc, T::Offscreen, std::slice::from_ref(&to))?;
    for _ in 0..2 {
        create(&mut doc, T::Mesh, std::slice::from_ref(&from))?;
    }
    let before = doc.skeletal_document();
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    assert_eq!(e.copy_drawing_contents(d, &from.id)?, 2);
    assert!(paste(&mut e, Target::Original).is_err());
    assert!(paste(&mut e, Target::Part(from.id.clone())).is_err());
    let copies = paste(&mut e, Target::Part(to.id.clone()))?;
    let after = e.document().unwrap().skeletal_document();
    assert_eq!(after.part(&to.id), before.part(&to.id));
    assert_eq!(
        after.offscreen(&composite.id),
        before.offscreen(&composite.id)
    );
    let groups = after.resolved_drawing_groups();
    assert_eq!(groups.iter().filter(|g| g.owner.is_empty()).count(), 1);
    assert_eq!(
        groups.iter().find(|g| g.owner == to.id).unwrap().items,
        copies.iter().map(|o| o.id.clone()).collect::<Vec<_>>()
    );
    assert_eq!(
        groups
            .iter()
            .find(|g| g.owner == from.id)
            .unwrap()
            .items
            .len(),
        2
    );
    assert!(paste(&mut e, Target::Part(to.id)).is_err());
    Ok(())
}

#[test]
fn deformation_child_paste_preserves_internal_edges_and_converts_only_roots() -> anyhow::Result<()>
{
    let (doc, _dir) = support::sample_document_with_scene_objects()?;
    let model = doc.skeletal_document();
    let rotation = object(K::Deformer, 501);
    let warp = object(K::Deformer, 502);
    let mesh = O::new(K::Mesh, &model.mesh_order()[1]);
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[warp.clone(), mesh.clone()])?;
    let copies = paste(&mut e, Target::Deformer(warp.id.clone()))?;
    let after = e.document().unwrap().skeletal_document();
    assert_eq!(
        after.scene_deformer_parent(&copies[0].id),
        Some(warp.id.as_str())
    );
    assert_eq!(
        after.scene_deformer_parent(&copies[1].id),
        Some(copies[0].id.as_str())
    );
    assert_eq!(
        after.mesh(&copies[1].id).unwrap().base_positions,
        model.mesh(&mesh.id).unwrap().base_positions
    );
    e.execute(C::Undo)?;
    e.copy_objects(d, &[mesh])?;
    let result = paste(&mut e, Target::Deformer(rotation.id.clone()))?;
    let state = e.document().unwrap().skeletal_document();
    assert_eq!(
        state.scene_deformer_parent(&result[0].id),
        Some(rotation.id.as_str())
    );
    Ok(())
}

#[test]
fn independent_table_remaps_only_the_chosen_binding_and_its_sample_ids() -> anyhow::Result<()> {
    let (doc, _dir) = support::rectangle_document(true)?;
    let model = doc.skeletal_document();
    let binding = model
        .blend_binding(&model.blend_binding_order()[0])
        .unwrap();
    let table = model.blend_key_table(&binding.key_table_id).unwrap();
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[O::new(K::Mesh, &binding.target_id)])?;
    let first = paste(&mut e, Target::Original)?;
    let state = e.document().unwrap().skeletal_document();
    let other = state
        .blend_binding_order()
        .iter()
        .find(|id| state.blend_binding(id).unwrap().target_id == first[0].id)
        .unwrap();
    assert_eq!(state.blend_binding(other).unwrap().key_table_id, table.id);
    let plan = e.plan_independent_blend_table(d, &table.id, vec![other.clone()], "copy")?;
    assert_eq!(plan.effects().changed_bindings, [other.clone()]);
    let selected = e.execute_object_paste(d, &plan)?.suggested_selection;
    assert_eq!(e.object_clipboard_kind(), Some(K::Mesh));
    let after = e.document().unwrap().skeletal_document();
    let copy = after.blend_key_table(&selected[0].id).unwrap();
    assert_eq!(copy.keys, table.keys);
    assert_ne!(copy.base_sample_id, table.base_sample_id);
    assert_eq!(after.blend_binding(&binding.id), Some(binding));
    assert_eq!(after.blend_binding(other).unwrap().key_table_id, copy.id);
    e.execute(C::Undo)?;
    assert_eq!(
        e.document()
            .unwrap()
            .skeletal_document()
            .blend_binding(other),
        state.blend_binding(other)
    );
    Ok(())
}

#[test]
fn rig_constraint_copy_reviews_order_and_refuses_a_dependency_cycle() -> anyhow::Result<()> {
    use zipzi_contract::authoring::RigEdit;
    use zipzi_core::skeleton::{ConstraintKind, RigConstraint};
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let driven = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let other = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let ancestor = create(&mut doc, T::Bone, &[part])?;
    let target = create(&mut doc, T::Bone, std::slice::from_ref(&ancestor))?;
    let session = doc.runtime_session_id();
    let mut e = support::editor_from_document(doc);
    let host = e.runtime_host();
    let client = host.write().register_client()?;
    let original = object(K::RigConstraint, 9909);
    support::publish_host(&host, client, session, "Seed IK", |cmd| {
        cmd.edit_rig(RigEdit::CreateConstraint {
            constraint: RigConstraint {
                id: original.id.clone(),
                name: "IK".into(),
                target: target.id.clone(),
                bones: vec![driven.id.clone()],
                kind: ConstraintKind::Ik {
                    scale_y: Default::default(),
                },
                globals: vec![],
                setup: Default::default(),
                skin_required: false,
                legacy_spine_42: false,
            },
        })
    })?;
    e.sync_runtime()?;
    let d = e.active_id().unwrap();
    e.copy_objects(d, std::slice::from_ref(&original))?;
    let before = e.document().unwrap().history_lengths();
    for t in [
        Target::Original,
        Target::ControlledBones(vec![driven.id]),
        Target::ControlledBones(vec![ancestor.id]),
    ] {
        assert!(paste(&mut e, t).is_err());
    }
    assert_eq!(e.document().unwrap().history_lengths(), before);
    let plan = e.plan_object_paste(d, Target::ControlledBones(vec![other.id.clone()]), "Copy")?;
    assert_eq!(plan.effects().solve_position, 2);
    assert_eq!(plan.effects().controlled_bones.len(), 1);
    assert!(!plan.effects().constraint_target.is_empty());
    let rows = e.execute_object_paste(d, &plan)?.suggested_selection;
    let after = e.document().unwrap().skeletal_document();
    assert_eq!(
        after.skeletal_constraint_order(),
        [original.id, rows[0].id.clone()]
    );
    let new = after.skeletal_constraint(&rows[0].id).unwrap();
    assert_eq!(new.bones, [other.id]);
    assert_eq!(new.target, target.id);
    Ok(())
}

#[test]
fn blend_constraint_copy_keeps_the_shared_table_and_forks_samples() -> anyhow::Result<()> {
    use zipzi_core::{BlendShapeConstraint, ConstraintSample, document::BlendAuthoringEdit};
    let (doc, _temp) = support::rectangle_document(true)?;
    let state = doc.skeletal_document();
    let binding = state
        .blend_binding(&state.blend_binding_order()[0])
        .unwrap();
    let session = doc.runtime_session_id();
    let mut e = support::editor_from_document(doc);
    let host = e.runtime_host();
    let client = host.write().register_client()?;
    let row = object(K::BlendConstraint, 9910);
    let original = BlendShapeConstraint {
        id: row.id.clone(),
        parameter_id: state.parameter_order()[0].clone(),
        keys: vec![0., 1.],
        weights: vec![0., 1.],
        samples: vec![0., 1.]
            .into_iter()
            .map(|v| ConstraintSample {
                id: uuid::Uuid::new_v4().to_string(),
                value: v,
                weight: v,
            })
            .collect(),
    };
    support::publish_host(&host, client, session, "Constraint", |cmd| {
        cmd.edit_blend_shape(
            BlendAuthoringEdit::CreateConstraint {
                constraint: original.clone(),
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    })?;
    e.sync_runtime()?;
    let d = e.active_id().unwrap();
    e.copy_objects(d, &[row])?;
    assert!(paste(&mut e, Target::Original).is_err());
    let rows = paste(&mut e, Target::BlendBindings(vec![binding.id.clone()]))?;
    let after = e.document().unwrap().skeletal_document();
    let copy = after.blend_constraint(&rows[0].id).unwrap();
    assert_eq!(copy.keys, original.keys);
    assert_eq!(copy.weights, original.weights);
    assert_ne!(copy.samples[0].id, original.samples[0].id);
    let changed = after.blend_binding(&binding.id).unwrap();
    assert_eq!(changed.constraint_ids, [copy.id.clone()]);
    assert_eq!(changed.key_table_id, binding.key_table_id);
    assert_eq!(after.blend_constraint(&original.id), Some(&original));
    Ok(())
}

#[test]
fn child_paste_can_replace_a_deleted_deformer_without_changing_the_snapshot() -> anyhow::Result<()>
{
    let (doc, _assets) = support::sample_document_with_scene_objects()?;
    let state = doc.skeletal_document();
    let mesh = O::new(K::Mesh, &state.mesh_order()[1]);
    let warp = object(K::Deformer, 502);
    let rotation = object(K::Deformer, 501);
    let session = doc.runtime_session_id();
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    e.copy_objects(d, std::slice::from_ref(&mesh))?;
    let host = e.runtime_host();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Remove original parent", |cmd| {
        cmd.edit_scene(
            zipzi_sdk::SceneEdit::Delete {
                ids: vec![mesh.id.clone(), warp.id.clone()],
                scope: zipzi_sdk::SceneCopyScope::Selected,
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok(())
    })?;
    e.sync_runtime()?;
    assert!(
        e.document()
            .unwrap()
            .skeletal_document()
            .transform(&warp.id)
            .is_none()
    );
    assert!(paste(&mut e, Target::Original).is_err());
    let result = paste(&mut e, Target::Deformer(rotation.id.clone()))?;
    let after = e.document().unwrap().skeletal_document();
    assert_eq!(
        after.scene_deformer_parent(&result[0].id),
        Some(rotation.id.as_str())
    );
    let expected = state.mesh(&mesh.id).unwrap();
    let copy = after.mesh(&result[0].id).unwrap();
    for (old, new) in expected.base_positions.iter().zip(&copy.base_positions) {
        assert!((new.x - old.x * 256.).abs() < 0.01);
        assert!((new.y - old.y * 256.).abs() < 0.01);
    }
    Ok(())
}

#[test]
fn mixed_geometry_chains_keep_visible_warp_paths_and_remap_each_copy_once() -> anyhow::Result<()> {
    use zipzi_editor_core::PaletteProjection as P;
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let root = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let warp = |doc: &mut Document, bone: &O| -> anyhow::Result<O> {
        let plan = doc.plan_scene_object_creation_in(
            P::Deformation,
            T::Warp,
            "Lattice".into(),
            std::slice::from_ref(bone),
        )?;
        Ok(doc
            .execute_scene_object_creation(&plan)?
            .suggested_selection[0]
            .clone())
    };
    let middle = warp(&mut doc, &root)?;
    let side = warp(&mut doc, &root)?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&middle))?;
    let inner = warp(&mut doc, &child)?;
    let leaf = create(&mut doc, T::Bone, std::slice::from_ref(&inner))?;
    let mesh = create(&mut doc, T::Mesh, std::slice::from_ref(&leaf))?;
    let state = doc.skeletal_document();
    let layout = state.hierarchy_layout(HierarchyProjection::Bone);
    assert!(layout.rank(&side.id).is_none());
    let path = [&root, &middle, &child, &inner, &leaf, &mesh];
    let tree = doc.bone_tree();
    let mut rows = &tree;
    for (i, object) in path.iter().enumerate() {
        assert_eq!(
            layout.parent(&object.id),
            i.checked_sub(1).map(|n| path[n].id.as_str())
        );
        let row = rows
            .iter()
            .find(|r| r.id == object.id)
            .expect("bone tree path");
        // A blank mesh has no texture. The projection must not add a missing parent diagnostic.
        assert_eq!(
            row.diagnostic,
            doc.object_index().get(object).unwrap().diagnostic
        );
        rows = &row.children;
    }
    let mut e = support::editor_from_document(doc);
    let d = e.active_id().unwrap();
    for chain in [true, false] {
        let selection = if chain {
            vec![root.clone(), child.clone()]
        } else {
            vec![middle.clone(), child.clone()]
        };
        let plan = e.plan_object_subtree_duplicate(d, &selection, "copy")?;
        let map = &plan.effects().copied_ids;
        assert!(map.contains_key(&inner.id));
        assert!(map.contains_key(&middle.id));
        assert_eq!(map.contains_key(&mesh.id), !chain);
        assert!(!map.contains_key(&side.id));
        assert_eq!(map.contains_key(&root.id), chain);
        assert_eq!(plan.effects().created, 5);
        e.execute_object_paste(d, &plan)?;
        let after = e.document().unwrap().skeletal_document();
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("chain.zipzi");
        let mut session = zipzi_sdk::AuthoringSession::new(zipzi_sdk::Snapshot::new(
            after.clone(),
            Default::default(),
        )?);
        support::save_fixture(&mut session, &file)?;
        let reopened = Document::open(&file)?.skeletal_document();
        for model in [&after, &reopened] {
            let copied = model.hierarchy_layout(HierarchyProjection::Bone);
            for edge in path.windows(2) {
                let [parent, object] = edge else {
                    unreachable!()
                };
                if let Some(id) = map.get(&object.id) {
                    let expected = map.get(&parent.id).unwrap_or(&parent.id).as_str();
                    assert_eq!(model.scene_deformer_parent(id), Some(expected));
                    assert_eq!(copied.parent(id), Some(expected));
                    assert_eq!(
                        model.scene_deformer_parent(&object.id),
                        Some(parent.id.as_str())
                    );
                }
            }
        }
        e.execute(C::Undo)?;
        assert_eq!(e.document().unwrap().bone_tree(), tree);
        e.execute(C::Redo)?;
        assert!(
            e.document()
                .unwrap()
                .skeletal_document()
                .bone(&map[&leaf.id])
                .is_some()
        );
        e.execute(C::Undo)?;
    }
    Ok(())
}
