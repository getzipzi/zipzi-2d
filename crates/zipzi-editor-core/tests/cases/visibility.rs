use super::support::{self, object};
use zipzi_editor_core::*;

#[test]
fn editor_flags_and_history_reuse_authoring_index_while_refreshing_tree_state() -> anyhow::Result<()>
{
    let (doc, _dir) = support::sample_document_with_scene_objects()?;
    let mut editor = crate::support::editor_from_document(doc);
    let target = object(ObjectKind::Part, 101);
    let unrelated = object(ObjectKind::Part, 102);
    let original = editor.document().unwrap().object_index();
    let mut previous_states = editor.document().unwrap().object_state_index();
    assert!(previous_states.contains(&unrelated));
    for command in [
        EditorCommand::SetObjectVisible {
            object: target.clone(),
            visible: false,
        },
        EditorCommand::SetObjectsLocked {
            objects: vec![target.clone()],
            locked: true,
        },
        EditorCommand::Undo,
        EditorCommand::Undo,
        EditorCommand::Redo,
        EditorCommand::Redo,
    ] {
        let revision = editor.tree_revision();
        editor.execute(command)?;
        assert_ne!(revision, editor.tree_revision());
        let doc = editor.document().unwrap();
        assert!(std::sync::Arc::ptr_eq(&original, &doc.object_index()));
        let states = doc.object_state_index();
        assert!(std::ptr::eq(
            previous_states.state(&unrelated),
            states.state(&unrelated),
        ));
        assert_ne!(previous_states.state(&target), states.state(&target));
        assert_eq!(
            visible(&editor.part_tree(), &target.id),
            Some(doc.object_state(&target).visible())
        );
        previous_states = states;
    }
    let state = editor.document().unwrap().object_state(&target);
    assert!(state.locked());
    assert!(!state.visible());
    Ok(())
}

fn visible(nodes: &[TreeNode], id: &str) -> Option<bool> {
    nodes.iter().find_map(|node| {
        if node.id == id {
            node.visible
        } else {
            visible(&node.children, id)
        }
    })
}

#[test]
fn visibility_reuses_mesh_geometry_and_preserves_old_frame_visibility() -> anyhow::Result<()> {
    let (doc, _dir) = support::sample_document_with_scene_objects()?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    let original = support::present_canvas(&mut editor)?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, editor.layers()[0].id.clone());
    for target in [
        mesh.clone(),
        object(ObjectKind::Part, 101),
        object(ObjectKind::Deformer, 501),
    ] {
        for visible in [false, true] {
            editor.execute(EditorCommand::SetObjectVisible {
                object: target.clone(),
                visible,
            })?;
            let frame = support::present_canvas(&mut editor)?;
            assert!(std::sync::Arc::ptr_eq(
                &frame.geometry.meshes,
                &original.geometry.meshes
            ));
            assert!(std::sync::Arc::ptr_eq(
                &frame.geometry.source.runtime_frame,
                &original.geometry.source.runtime_frame
            ));
            assert!(original.geometry.mesh_visible(&mesh.id));
            assert_eq!(frame.geometry.mesh_visible(&mesh.id), visible);
            if target.kind == ObjectKind::Deformer {
                assert_eq!(
                    frame
                        .geometry
                        .controls
                        .iter()
                        .find(|c| c.object == target)
                        .unwrap()
                        .visible,
                    visible
                );
            }
        }
    }
    Ok(())
}

#[test]
fn all_scene_objects_support_visibility_under_locks_with_history_and_persistence()
-> anyhow::Result<()> {
    let (doc, dir) = support::sample_document_with_scene_objects()?;
    let mut editor = crate::support::editor_from_document(doc);
    let mesh = ObjectRef::new(ObjectKind::Mesh, editor.layers()[0].id.clone());
    let selection = editor.document().unwrap().context().selections.clone();
    for target in [
        object(ObjectKind::Part, 101),
        object(ObjectKind::Deformer, 501),
        object(ObjectKind::Deformer, 502),
        mesh,
    ] {
        editor.execute(EditorCommand::SetObjectsLocked {
            objects: vec![target.clone()],
            locked: true,
        })?;
        let history = editor.document().unwrap().history_lengths().0;
        let revision = editor.tree_revision();
        editor.execute(EditorCommand::SetObjectVisible {
            object: target.clone(),
            visible: false,
        })?;
        assert_ne!(editor.tree_revision(), revision);
        assert_eq!(
            editor
                .document()
                .unwrap()
                .object_index()
                .get(&target)
                .unwrap()
                .enabled,
            Some(true)
        );
        assert_eq!(visible(&editor.part_tree(), &target.id), Some(false));
        if matches!(target.kind, ObjectKind::Mesh | ObjectKind::Deformer) {
            assert_eq!(visible(&editor.deformer_tree(), &target.id), Some(false));
        }
        assert_eq!(editor.document().unwrap().context().selections, selection);
        assert_eq!(
            editor.document().unwrap().history_lengths(),
            (history + 1, 0)
        );
        editor.execute(EditorCommand::SetObjectVisible {
            object: target.clone(),
            visible: false,
        })?;
        assert_eq!(
            editor.document().unwrap().history_lengths(),
            (history + 1, 0)
        );
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(visible(&editor.part_tree(), &target.id), Some(true));
        editor.execute(EditorCommand::Redo)?;
        assert_eq!(visible(&editor.part_tree(), &target.id), Some(false));

        let mut task = editor
            .prepare_save(
                editor.active_id().unwrap(),
                &dir.path().join("hidden.zipzi"),
                false,
            )?
            .run();
        editor.finish_save(&mut task)?;
        let reopened = Document::open(&dir.path().join("hidden.zipzi"))?;
        assert_eq!(visible(&reopened.part_tree(), &target.id), Some(false));
        editor.execute(EditorCommand::SetObjectVisible {
            object: target,
            visible: true,
        })?;
    }
    Ok(())
}

#[test]
fn hiding_a_part_does_not_follow_deformation_links_into_another_part() -> anyhow::Result<()> {
    let (mut doc, dir) = support::sample_document_with_scene_objects()?;
    let saved = doc.save(&dir.path().join("cross-part.zipzi"))?;
    let mut sdk = crate::support::open_fixture(&saved.path)?;
    let mesh = ObjectRef::new(
        ObjectKind::Mesh,
        sdk.snapshot().document().mesh_order()[1].clone(),
    );
    let parent = object(ObjectKind::Part, 101);
    let child = object(ObjectKind::Deformer, 502);
    let mut transform = sdk
        .snapshot()
        .document()
        .transform(&child.id)
        .unwrap()
        .clone();
    transform.part_id = Some(object(ObjectKind::Part, 102).id.clone().into());
    crate::support::publish_fixture(&mut sdk, "Cross-part fixture", |e| {
        crate::support::organize_mesh(e, &mesh.id, &object(ObjectKind::Part, 102).id)?;
        e.replace_transform(transform)
    })?;
    crate::support::save_fixture(&mut sdk, &saved.path)?;
    let mut doc = Document::open(&saved.path)?;
    let before = doc.snapshot()?;
    doc.set_object_visible(&parent, false)?;
    let after = doc.snapshot()?;
    assert!(std::sync::Arc::ptr_eq(
        &before.runtime_frame,
        &after.runtime_frame
    ));
    assert_eq!(
        before.viewport_frame.drawables[1].positions,
        after.viewport_frame.drawables[1].positions
    );
    let scene = CanvasScene::new(&doc, after);
    assert!(scene.mesh_visible(&mesh.id));
    assert!(doc.deformer_controls_visible(&child.id));
    assert!(!doc.deformer_controls_visible(&object(ObjectKind::Deformer, 501).id));
    let own_mesh = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    let state = doc.object_state(&own_mesh);
    assert!(!state.explicit.hidden_in_editor);
    assert_eq!(state.hidden_by, vec![parent]);
    Ok(())
}

#[test]
fn hidden_mesh_remains_a_mask_source_for_picking_and_output() -> anyhow::Result<()> {
    let (mut doc, dir) = support::sample_document_with_two_layers()?;
    let saved = doc.save(&dir.path().join("masked.zipzi"))?;
    let mut sdk = crate::support::open_fixture(&saved.path)?;
    let ids = sdk.snapshot().document().mesh_order().to_vec();
    let mut masked = sdk.snapshot().document().mesh(&ids[1]).unwrap().clone();
    masked.masks = vec![ids[0].clone()];
    crate::support::publish_fixture(&mut sdk, "Mask fixture", |e| e.replace_mesh(masked))?;
    crate::support::save_fixture(&mut sdk, &saved.path)?;
    let mut doc = Document::open(&saved.path)?;
    let before = doc.snapshot()?;
    doc.set_object_visible(
        &zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::Mesh, &ids[0]),
        false,
    )?;
    let after = doc.snapshot()?;
    assert!(std::sync::Arc::ptr_eq(
        &before.runtime_frame,
        &after.runtime_frame
    ));
    assert!(!after.viewport_frame.drawables[0].visible);
    assert!(after.viewport_frame.drawables[0].enabled);
    assert_eq!(
        after.viewport_frame.drawables[0].positions,
        before.viewport_frame.drawables[0].positions
    );
    assert_eq!(
        after.viewport_frame.drawables[1].masks,
        vec![ids[0].clone()]
    );
    let scene = CanvasScene::new(&doc, after);
    assert_eq!(
        scene.mesh_hits(ModelPoint { x: 128., y: 128. }),
        vec![ids[1].clone()]
    );
    Ok(())
}

#[test]
fn bone_state_follows_child_bones_slot_artwork_and_warp_children() -> anyhow::Result<()> {
    use PaletteProjection::{Deformation, Skeleton};
    use SceneObjectType::{Bone, Mesh, Warp};

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/neutral-tint.json");
    let (mut doc, _) = Document::import_spine(&path)?;
    let model = doc.skeletal_document();
    let rig = model.rig().unwrap();
    let slot = &rig.slots[0];
    let hand = ObjectRef::new(ObjectKind::Bone, &slot.bone_id);
    let slot = ObjectRef::new(ObjectKind::Slot, &slot.id);
    let root = ObjectRef::new(
        ObjectKind::Bone,
        model.bone(&hand.id).unwrap().parent_id.as_ref().unwrap(),
    );
    let artwork = ObjectRef::new(
        ObjectKind::Mesh,
        rig.members().next().unwrap().mesh_id().unwrap(),
    );
    let mut create = |projection, kind, parent: &ObjectRef| -> anyhow::Result<ObjectRef> {
        let plan = doc.plan_scene_object_creation_in(
            projection,
            kind,
            format!("{kind:?}"),
            std::slice::from_ref(parent),
        )?;
        Ok(doc
            .execute_scene_object_creation(&plan)?
            .suggested_selection[0]
            .clone())
    };
    let other = create(Skeleton, Bone, &root)?;
    let direct = create(Skeleton, Mesh, &hand)?;
    let sibling = create(Skeleton, Mesh, &other)?;
    let warp = create(Deformation, Warp, &other)?;
    doc.set_object_property(&artwork, "deformer_id", serde_json::json!(warp.id))?;
    let original = doc.snapshot()?;
    let scene = CanvasScene::new(&doc, original.clone());
    let [x0, y0, x1, y1] = scene.mesh(&artwork.id).unwrap().bounds.unwrap();
    let center = ModelPoint {
        x: (x0 + x1) * 0.5,
        y: (y0 + y1) * 0.5,
    };
    assert!(scene.mesh_hits(center).contains(&artwork.id));

    for branch in [&slot, &hand, &other, &root] {
        doc.set_object_visible(branch, false)?;
        let state = doc.object_state(&artwork);
        assert_eq!(state.hidden_by, [branch.clone()]);
        assert!(!state.explicit.hidden_in_editor);
        assert_eq!(
            doc.object_state(&direct).visible(),
            branch == &slot || branch == &other
        );
        assert_eq!(
            doc.object_state(&sibling).visible(),
            branch == &slot || branch == &hand
        );
        assert_eq!(
            doc.object_state(&warp).visible(),
            branch == &slot || branch == &hand
        );
        let hidden = doc.snapshot()?;
        assert!(std::sync::Arc::ptr_eq(
            &original.runtime_frame,
            &hidden.runtime_frame
        ));
        let scene = CanvasScene::new(&doc, hidden);
        assert!(!scene.mesh_visible(&artwork.id));
        assert!(!scene.mesh_hits(center).contains(&artwork.id));
        doc.undo()?;
        assert!(doc.object_state(&artwork).visible());
    }
    doc.set_object_visible(&hand, false)?;
    doc.set_object_visible(&other, false)?;
    let sources = doc.object_state(&artwork).hidden_by;
    assert_eq!(sources.len(), 2);
    assert!(sources.contains(&hand) && sources.contains(&other));
    doc.set_object_visible(&hand, true)?;
    assert_eq!(doc.object_state(&artwork).hidden_by, [other.clone()]);
    doc.set_object_visible(&other, true)?;

    doc.set_object_visible(&direct, false)?;
    doc.set_object_visible(&root, false)?;
    assert!(!doc.object_state(&hand).visible());
    doc.set_object_visible(&root, true)?;
    assert!(!doc.object_state(&direct).visible());
    assert!(doc.object_state(&artwork).visible());

    doc.set_objects_locked(std::slice::from_ref(&root), true)?;
    let builder = doc.skeletal_document().builder();
    for descendant in [&hand, &other, &slot, &artwork, &direct, &sibling, &warp] {
        let state = doc.object_state(descendant);
        assert!(!state.explicit.locked);
        assert_eq!(state.locked_by, [root.clone()]);
        assert!(
            doc.ensure_editable(std::slice::from_ref(descendant))
                .is_err()
        );
        assert_eq!(
            builder
                .authoring_unlocked(&descendant.id)
                .unwrap_err()
                .message,
            root.id
        );
    }
    let deletion = doc.plan_tree_deletion(Skeleton, std::slice::from_ref(&direct))?;
    let locks = deletion.page(zipzi_contract::authoring::DeletionSection::Locks, 0, 1)?;
    assert!(matches!(
        &locks.rows[..],
        [zipzi_contract::authoring::DeletionRow::Lock { blocker }] if blocker.source_id == root.id
    ));
    doc.set_objects_locked(std::slice::from_ref(&hand), true)?;
    doc.set_objects_locked(std::slice::from_ref(&root), false)?;
    assert!(doc.object_state(&hand).explicit.locked);
    assert_eq!(doc.object_state(&artwork).locked_by, [hand.clone()]);
    assert!(!doc.object_state(&sibling).locked());
    doc.undo()?;
    assert_eq!(doc.object_state(&sibling).locked_by, [root.clone()]);
    doc.redo()?;
    assert!(!doc.object_state(&sibling).locked());
    let builder = doc.skeletal_document().builder();
    builder.authoring_unlocked(&sibling.id)?;
    assert_eq!(
        builder.authoring_unlocked(&artwork.id).unwrap_err().message,
        hand.id
    );

    doc.set_object_visible(&slot, false)?;
    doc.set_objects_locked(std::slice::from_ref(&slot), true)?;
    let dir = tempfile::tempdir()?;
    let saved = doc.save(&dir.path().join("slot-state.zipzi"))?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(reopened.object_state(&slot), doc.object_state(&slot));
    assert_eq!(reopened.object_state(&artwork), doc.object_state(&artwork));
    assert_eq!(reopened.object_state(&artwork).hidden_by, [slot]);
    Ok(())
}

#[test]
fn parent_visibility_preserves_child_flags_and_updates_canvas() -> anyhow::Result<()> {
    for parent in [
        object(ObjectKind::Part, 101),
        object(ObjectKind::Offscreen, 601),
        object(ObjectKind::Deformer, 501),
    ] {
        let (mut doc, _dir) = support::sample_document_with_scene_objects()?;
        let meshes = doc.layers();
        let child = ObjectRef::new(ObjectKind::Mesh, &meshes[1].id);
        doc.set_object_visible(&child, false)?;
        doc.set_object_visible(&parent, false)?;
        assert_eq!(visible(&doc.part_tree(), &meshes[0].id), Some(true));
        assert_eq!(visible(&doc.part_tree(), &child.id), Some(false));
        assert_eq!(
            visible(&doc.part_tree(), &object(ObjectKind::Part, 103).id),
            Some(true)
        );
        let snapshot = doc.snapshot()?;
        let scene = CanvasScene::new(&doc, snapshot);
        assert!(meshes.iter().all(|m| !scene.mesh_visible(&m.id)));
        doc.set_object_visible(&parent, true)?;
        let snapshot = doc.snapshot()?;
        let scene = CanvasScene::new(&doc, snapshot);
        assert!(scene.mesh_visible(&meshes[0].id));
        assert!(!scene.mesh_visible(&child.id));
    }
    Ok(())
}

#[test]
fn hiding_nested_warp_preserves_its_parent_and_sibling_mesh() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_scene_objects()?;
    let meshes = doc.layers();
    let warp = object(ObjectKind::Deformer, 502);
    doc.set_object_visible(&warp, false)?;
    let snapshot = doc.snapshot()?;
    let scene = CanvasScene::new(&doc, snapshot);
    assert!(scene.mesh_visible(&meshes[0].id));
    assert!(!scene.mesh_visible(&meshes[1].id));
    assert_eq!(
        visible(&doc.deformer_tree(), &object(ObjectKind::Deformer, 501).id),
        Some(true)
    );
    assert!(
        scene
            .controls
            .iter()
            .any(|c| c.object == warp && c.enabled && !c.visible)
    );
    doc.undo()?;
    let snapshot = doc.snapshot()?;
    let scene = CanvasScene::new(&doc, snapshot);
    assert!(meshes.iter().all(|m| scene.mesh_visible(&m.id)));
    Ok(())
}

#[test]
fn hiding_parent_deformer_hides_descendants_and_preserves_deformation() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_scene_objects()?;
    let parent = object(ObjectKind::Deformer, 501);
    let child = object(ObjectKind::Deformer, 502);
    let before = doc.snapshot()?;
    doc.set_object_visible(&parent, false)?;
    assert_eq!(visible(&doc.deformer_tree(), &parent.id), Some(false));
    let state = doc.object_state(&child);
    assert_eq!(state.hidden_by, [parent.clone()]);
    assert!(!state.explicit.hidden_in_editor);
    assert_eq!(doc.object_index().get(&parent).unwrap().enabled, Some(true));
    let after = doc.snapshot()?;
    assert!(
        std::sync::Arc::ptr_eq(&before.runtime_frame, &after.runtime_frame),
        "Editor visibility must not invalidate runtime evaluation"
    );
    let scene = CanvasScene::new(&doc, after);
    assert!(
        doc.layers()
            .iter()
            .all(|mesh| !scene.mesh_visible(&mesh.id))
    );
    let transform = ViewportTransform::new(
        ViewportMetrics {
            width: 512.,
            height: 512.,
            scale_factor: 1.,
        },
        ViewState::default(),
    )
    .unwrap();
    let mesh = scene.mesh(&doc.layers()[0].id).unwrap();
    let [x0, y0, x1, y1] = mesh.bounds.unwrap();
    let candidates = scene.candidates(
        transform.to_viewport(ModelPoint {
            x: (x0 + x1) / 2.,
            y: (y0 + y1) / 2.,
        }),
        transform,
        &[],
        ToolId::Select,
        DeformerVisibility::default(),
    );
    assert!(candidates.is_empty());
    let control = scene.controls.iter().find(|c| c.object == parent).unwrap();
    assert!(!scene.control_visible(
        control,
        &[parent.clone()],
        ToolId::Select,
        DeformerVisibility {
            hide_unselected_warps: false,
            hide_unselected_bone_controls: false,
            all: true,
            ancestors: true
        }
    ));
    assert!(
        scene
            .controls
            .iter()
            .any(|c| c.object == child && c.enabled && !c.visible)
    );
    doc.undo()?;
    assert!(doc.deformer_controls_visible(&parent.id));
    assert!(doc.deformer_controls_visible(&child.id));
    doc.redo()?;
    assert!(!doc.deformer_controls_visible(&parent.id));
    assert!(!doc.deformer_controls_visible(&child.id));
    assert!(std::sync::Arc::ptr_eq(
        &before.runtime_frame,
        &doc.snapshot()?.runtime_frame
    ));
    // Hidden parents still provide the coordinate space for edits to their children.
    doc.adjust_deformer(
        &child,
        DeformerAdjustment {
            translation: zipzi_editor_core::ModelVector { x: 3., y: 2. },
            angle: 0.,
            scale: 1.,
        },
    )?;
    let edited = doc.snapshot()?;
    assert_ne!(
        before.viewport_frame.deformers[1].points,
        edited.viewport_frame.deformers[1].points
    );
    assert!(
        edited
            .viewport_frame
            .drawables
            .iter()
            .all(|mesh| !mesh.visible)
    );
    Ok(())
}

#[test]
fn visibility_rejects_missing_and_non_scene_objects_without_history() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document()?;
    for target in [
        object(ObjectKind::Part, 999),
        object(ObjectKind::Deformer, 999),
        object(ObjectKind::Offscreen, 999),
        object(ObjectKind::Parameter, 999),
    ] {
        assert!(doc.set_object_visible(&target, false).is_err());
    }
    assert_eq!(doc.history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn runtime_enable_and_editor_visibility_are_independent_and_recoverable() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_scene_objects()?;
    for target in [
        object(ObjectKind::Part, 101),
        object(ObjectKind::Deformer, 501),
        object(ObjectKind::Offscreen, 601),
        ObjectRef::new(ObjectKind::Mesh, doc.layers()[0].id.clone()),
    ] {
        let runtime = doc.snapshot()?.runtime_frame;
        doc.set_object_visible(&target, false)?;
        assert!(std::sync::Arc::ptr_eq(
            &runtime,
            &doc.snapshot()?.runtime_frame
        ));
        doc.set_object_property(&target, "enabled", false.into())?;
        doc.set_object_visible(&target, true)?;
        assert_eq!(
            doc.object_index().get(&target).unwrap().enabled,
            Some(false)
        );
        assert!(!doc.object_state(&target).explicit.hidden_in_editor);
        doc.set_object_property(&target, "enabled", true.into())?;
        assert_eq!(doc.object_index().get(&target).unwrap().enabled, Some(true));
        assert!(!doc.object_state(&target).explicit.hidden_in_editor);
        doc.undo()?;
        assert_eq!(
            doc.object_index().get(&target).unwrap().enabled,
            Some(false)
        );
        doc.redo()?;
    }
    Ok(())
}

#[test]
fn bone_visibility_and_references_survive_weighted_slot_merge() -> anyhow::Result<()> {
    use zipzi_project::{ProjectImporter, ProjectIo, ResourceStore};

    let temp = tempfile::tempdir()?;
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat/dating");
    std::fs::copy(
        fixtures.join("dating.atlas"),
        temp.path().join("coat.atlas"),
    )?;
    std::fs::copy(fixtures.join("tile.png"), temp.path().join("tile.png"))?;
    let path = temp.path().join("coat.json");
    // The coat belongs to one bone in the tree and is skinned to a different one.
    let source = serde_json::json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"},{"name":"owner","parent":"root"},{"name":"driver","parent":"root"}],
        "slots":[{"name":"coat","bone":"owner","attachment":"tile"}],
        "skins":[{"name":"default","attachments":{"coat":{"tile":{"type":"mesh",
            "uvs":[0,0, 1,0, 0,1],"triangles":[0,1,2],
            "vertices":[2,0,0,0,0.5,2,0,0,0.5, 1,2,2,0,1, 1,2,0,2,1]}}}}],
        "animations":{"lift":{"bones":{"driver":{"translatex":[{},{"time":1,"value":10}]}}}}
    });
    std::fs::write(&path, serde_json::to_vec(&source)?)?;
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    for merge in [false, true] {
        let imported = ProjectImporter::default().import_spine_with_options(&path, merge)?;
        let saved = temp.path().join(format!("coat-{merge}.zipzi"));
        io.save(
            &imported.document,
            &imported.resources,
            &saved,
            None,
            || true,
        )?;
        let mut doc = Document::open(&saved)?;
        let model = doc.skeletal_document();
        let bone = |name| {
            let bone = model
                .rig()
                .unwrap()
                .bones
                .iter()
                .find(|b| b.name == name)
                .unwrap();
            ObjectRef::new(ObjectKind::Bone, &bone.id)
        };
        let root = bone("root");
        let owner = bone("owner");
        let driver = bone("driver");
        let mesh = ObjectRef::new(ObjectKind::Mesh, &model.mesh_order()[0]);
        assert_eq!(model.slot_for_mesh(&mesh.id).is_none(), merge);
        assert!(model.references_to(&root.id).contains(&owner.id));
        assert!(model.references_to(&driver.id).contains(&mesh.id));
        let index = doc.object_index();
        assert!(
            index
                .incoming(&driver)
                .any(|r| r.source == mesh && r.kind == RelationKind::Skinning)
        );
        use zipzi_core::{
            BindingAxis, BindingAxisEditing, BoneKeyform, Parameter, SceneBinding, SceneTrack,
        };
        let mut builder = model.builder();
        let parameter = uuid::Uuid::new_v4().to_string();
        builder.create_parameter(Parameter {
            id: parameter.clone(),
            runtime_id: "Drive".into(),
            ..Default::default()
        })?;
        let axis = BindingAxis::new(parameter, vec![0., 1.]);
        let keyforms = axis
            .samples
            .iter()
            .map(|sample| BoneKeyform {
                keys: vec![sample.value],
                samples: vec![sample.id.clone()],
                local: zipzi_core::skeleton::BoneLocal {
                    x: sample.value.into(),
                    ..Default::default()
                },
            })
            .collect();
        builder.create_scene_binding(SceneBinding {
            id: uuid::Uuid::new_v4().to_string(),
            axes: vec![axis],
            track: SceneTrack::Bone {
                target_id: driver.id.clone(),
                keyforms,
            },
        })?;
        let bound = builder.freeze()?.state;
        assert!(!ObjectIndex::build(&bound).influences_for(&mesh).is_empty());
        if merge {
            assert!(model.references_to(&owner.id).contains(&mesh.id));
            assert!(
                index
                    .incoming(&owner)
                    .any(|r| r.source == mesh && r.kind == RelationKind::RigParent)
            );
        }
        let snap = doc.snapshot()?;
        let scene = CanvasScene::new(&doc, snap);
        let points = &scene.mesh(&mesh.id).unwrap().vertices;
        let center = ModelPoint {
            x: points.iter().map(|(_, p)| p.x).sum::<f32>() / 3.,
            y: points.iter().map(|(_, p)| p.y).sum::<f32>() / 3.,
        };
        assert!(scene.mesh_hits(center).contains(&mesh.id));
        for (hidden, visible) in [(&owner, false), (&driver, true), (&root, false)] {
            doc.set_object_visible(hidden, false)?;
            let snap = doc.snapshot()?;
            let scene = CanvasScene::new(&doc, snap);
            assert_eq!(doc.object_state(&mesh).visible(), visible);
            assert_eq!(scene.mesh_visible(&mesh.id), visible);
            assert_eq!(scene.mesh_hits(center).contains(&mesh.id), visible);
            doc.undo()?;
            assert!(doc.object_state(&mesh).visible());
        }
    }
    Ok(())
}
