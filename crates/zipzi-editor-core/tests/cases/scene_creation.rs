use crate::support;
use zipzi_editor_core::{Document, ObjectKind, ObjectRef, SceneObjectType as T, TreeNode};

fn create(d: &mut Document, kind: T, selection: &[ObjectRef]) -> anyhow::Result<ObjectRef> {
    let plan = d.plan_scene_object_creation(kind, "Created".into(), selection)?;
    let result = d.execute_scene_object_creation(&plan)?;
    assert!(result.receipt.kind != zipzi_sdk::PublicationKind::Unchanged);
    let object = result.suggested_selection[0].clone();
    assert_eq!(object.kind, kind.object_kind());
    Ok(object)
}

#[test]
fn all_scene_trees_create_a_warp_child_at_the_visible_model_point() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        EditorCommand, PaletteProjection as Projection, ViewportMetrics, ViewportPoint,
    };
    for projection in [
        Projection::Organization,
        Projection::Deformation,
        Projection::Skeleton,
    ] {
        let mut doc = Document::new_blank()?;
        let warp = create(&mut doc, T::Warp, &[])?;
        if projection == Projection::Skeleton {
            create(&mut doc, T::Bone, std::slice::from_ref(&warp))?;
            assert!(node(&doc.bone_tree(), &warp.id).is_some());
            doc.validate_scene_object_creation_in(
                projection,
                T::Bone,
                std::slice::from_ref(&warp),
            )?;
        }
        let mut editor = support::editor_from_document(doc);
        editor.set_canvas_metrics(ViewportMetrics {
            width: 640.,
            height: 480.,
            scale_factor: 2.,
        });
        let binding = editor.primary_viewport_binding().unwrap();
        editor.set_viewport_zoom(binding, 2., None)?;
        editor.pan_viewport(binding, ViewportPoint { x: 90., y: -60. })?;
        let plan = editor.plan_scene_object_creation_in(
            projection,
            T::Bone,
            "Joint".into(),
            std::slice::from_ref(&warp),
        )?;
        let created = editor.execute_scene_object_creation(binding.document, &plan)?;
        let object = &created.suggested_selection[0];
        let model = editor.document().unwrap().skeletal_document();
        let b = model.bone(&object.id).unwrap();
        assert_eq!(
            b.parent_id,
            zipzi_core::SpaceParentId::warp(warp.id.clone())
        );
        assert_eq!(b.length, 0.);
        let parent =
            zipzi_core::evaluation::MeshParentSpace::new(&model, &warp.id, &Default::default())?;
        let (world, _) = parent.bone_frame(b, b.setup)?;
        assert!(
            (world.origin[0] + 45.).hypot(world.origin[1] + 30.) < 0.001,
            "{b:?} => {world:?}"
        );
        editor.execute(EditorCommand::Undo)?;
        assert!(
            editor
                .document()
                .unwrap()
                .skeletal_document()
                .bone(&object.id)
                .is_none()
        );
        editor.execute(EditorCommand::Redo)?;
        assert_eq!(
            editor
                .document()
                .unwrap()
                .skeletal_document()
                .bone(&object.id),
            Some(b)
        );
    }
    Ok(())
}
#[test]
fn empty_bone_uses_the_current_viewport_center_and_one_history_step() -> anyhow::Result<()> {
    use zipzi_editor_core::{PaletteProjection, ViewportMetrics, ViewportPoint};
    let mut editor = support::editor_from_document(Document::new_blank()?);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 2.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(binding, 2., None)?;
    editor.pan_viewport(binding, ViewportPoint { x: 90., y: -60. })?;
    let plan = editor.plan_scene_object_creation_in(
        PaletteProjection::Organization,
        T::Bone,
        "Joint".into(),
        &[],
    )?;
    let result = editor.execute_scene_object_creation(binding.document, &plan)?;
    let object = &result.suggested_selection[0];
    let origin = |editor: &zipzi_editor_core::Editor| {
        let doc = editor.document().unwrap().skeletal_document();
        let bone = doc.bone(&object.id).unwrap();
        assert_eq!(bone.length, 0.);
        let l = bone.setup;
        serde_json::json!({"x":l.x,"y":l.y})
    };
    let expected = serde_json::json!({"x": -45., "y": -30.});
    assert_eq!(origin(&editor), expected);
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    editor.execute(zipzi_editor_core::EditorCommand::Undo)?;
    assert!(
        editor
            .document()
            .unwrap()
            .object_index()
            .get(object)
            .is_none()
    );
    editor.execute(zipzi_editor_core::EditorCommand::Redo)?;
    assert_eq!(origin(&editor), expected);
    Ok(())
}

#[test]
fn empty_bone_retains_the_last_modeling_viewport_after_leave_and_selection_changes()
-> anyhow::Result<()> {
    use zipzi_editor_core::*;
    let mut editor = support::editor_from_document(Document::new_blank()?);
    let metrics = ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    };
    editor.set_canvas_metrics(metrics);
    let primary = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(primary, 1., None)?;
    let other = ViewportId::new();
    editor.register_viewport(other);
    editor.set_viewport_metrics(other, metrics);
    let binding = editor.viewport_binding(other).unwrap();
    editor.pan_viewport(binding, ViewportPoint { x: -500., y: 300. })?;
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    editor.hover_canvas(binding, Some(ViewportPoint { x: 320., y: 240. }))?;
    editor.hover_canvas(binding, None)?;
    editor.cancel_gesture();
    for (hide, expected) in [(false, [500., 300.]), (true, [0., 0.])] {
        if hide {
            editor.set_viewport_visible(other, false);
        }
        let plan = editor.plan_scene_object_creation_in(
            PaletteProjection::Organization,
            T::Bone,
            "Joint".into(),
            &[],
        )?;
        let result = editor.execute_scene_object_creation(primary.document, &plan)?;
        let object = &result.suggested_selection[0];
        let l = editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&object.id)
            .unwrap()
            .setup;
        assert_eq!([l.x, l.y], expected);
    }
    Ok(())
}
fn node<'a>(nodes: &'a [TreeNode], id: &str) -> Option<&'a TreeNode> {
    nodes.iter().find_map(|n| {
        if n.id == id {
            Some(n)
        } else {
            node(&n.children, id)
        }
    })
}
fn children(d: &Document, id: &str) -> Vec<String> {
    child_ids(&d.part_tree(), id)
}
fn child_ids(tree: &[TreeNode], id: &str) -> Vec<String> {
    node(tree, id)
        .unwrap()
        .children
        .iter()
        .map(|n| n.id.clone())
        .collect()
}

#[test]
fn tree_triangle_count_tracks_manual_mesh_previews() -> anyhow::Result<()> {
    use zipzi_editor_core::HierarchyKind;
    let (mut doc, _assets) = support::mixed_document()?;
    let target = doc.manual_mesh_target()?;
    let count = |view: &zipzi_editor_core::DocumentView| {
        node(&view.structure_tree(HierarchyKind::Part), &target.object.id)
            .unwrap()
            .triangles
            .unwrap()
    };
    let before = doc.view();
    let original = count(&before);
    doc.preview_manual_mesh(
        &target,
        zipzi_sdk::ManualMeshOperation::InsertVertex {
            id: 200,
            uv: zipzi_core::Vec2::new(0.3, 0.25),
        },
    )?;
    let preview = doc.view();
    let actual = preview
        .model()
        .mesh(&target.object.id)
        .unwrap()
        .triangles
        .len();
    assert_ne!(actual, original);
    assert_eq!(count(&preview), actual);
    assert_eq!(count(&before), original);
    doc.cancel_manual_mesh_gesture();
    assert_eq!(count(&doc.view()), original);
    Ok(())
}

#[test]
fn bone_tree_icon_follows_the_captured_document_through_history() -> anyhow::Result<()> {
    use zipzi_editor_core::HierarchyKind;
    let mut doc = Document::new_blank()?;
    let bone = create(&mut doc, T::Bone, &[])?;
    let icon = |view: &zipzi_editor_core::DocumentView| {
        node(&view.structure_tree(HierarchyKind::Bone), &bone.id)
            .unwrap()
            .bone_icon
            .clone()
            .unwrap()
    };
    let before = doc.view();
    let original = icon(&before);
    doc.set_object_property(&bone, "display.icon", serde_json::json!("star"))?;
    let changed = doc.view();
    assert_eq!(icon(&changed), "star");
    assert_eq!(icon(&before), original);
    doc.undo()?;
    assert_eq!(icon(&doc.view()), original);
    assert_eq!(icon(&changed), "star");
    doc.redo()?;
    assert_eq!(icon(&doc.view()), "star");
    Ok(())
}

#[test]
fn newly_created_meshes_can_be_deleted_from_the_structure_trees() -> anyhow::Result<()> {
    use zipzi_editor_core::PaletteProjection as P;
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let bone = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&bone))?;
    for parent in [&part, &bone, &slot] {
        let mesh = create(&mut doc, T::Mesh, std::slice::from_ref(parent))?;
        let before = doc.part_tree();
        for projection in [P::Organization, P::Deformation, P::Skeleton] {
            let plan = doc.plan_tree_deletion(projection, std::slice::from_ref(&mesh))?;
            use zipzi_contract::authoring::DeletionReviewState;
            let expected = if parent == &slot {
                DeletionReviewState::NeedsConfirmation
            } else {
                DeletionReviewState::Ready
            };
            assert_eq!(
                plan.summary().state,
                expected,
                "new Mesh under {:?} in {projection:?}",
                parent.kind
            );
            doc.execute_tree_deletion(&plan)?;
            let model = doc.skeletal_document();
            assert!(model.mesh(&mesh.id).is_none());
            assert!(model.slot_for_mesh(&mesh.id).is_none());
            assert!(model.slot(&slot.id).is_some());
            doc.undo()?;
            assert_eq!(doc.part_tree(), before);
            doc.redo()?;
            assert!(doc.skeletal_document().mesh(&mesh.id).is_none());
            doc.undo()?;
        }
    }
    Ok(())
}

#[test]
fn targeted_mesh_creation_selects_one_mesh_and_preserves_slot_setup_through_history()
-> anyhow::Result<()> {
    use zipzi_editor_core::PaletteProjection as P;
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let hand = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&hand))?;
    for projection in [P::Deformation, P::Skeleton] {
        let plan = doc.plan_scene_object_creation_in(
            projection,
            T::Mesh,
            "Cuff".into(),
            std::slice::from_ref(&hand),
        )?;
        let result = doc.execute_scene_object_creation(&plan)?;
        let [mesh] = &result.suggested_selection[..] else {
            panic!("expected one Mesh")
        };
        let model = doc.skeletal_document();
        assert_eq!(model.mesh(&mesh.id).unwrap().parent(), hand.id);
        assert!(model.slot_for_mesh(&mesh.id).is_none());
        assert!(child_ids(&doc.bone_tree(), &hand.id).contains(&mesh.id));
    }
    // The Part projection creates a Part member even on the same bone row.
    let plan = doc.plan_scene_object_creation_in(
        P::Organization,
        T::Mesh,
        "Part member".into(),
        std::slice::from_ref(&hand),
    )?;
    let member = doc
        .execute_scene_object_creation(&plan)?
        .suggested_selection
        .remove(0);
    assert!(children(&doc, &part.id).contains(&member.id));
    assert!(doc.bone_tree().iter().any(|row| row.id == member.id));
    let start = doc.history_lengths();
    let sword = create(&mut doc, T::Mesh, std::slice::from_ref(&slot))?;
    let axe = create(&mut doc, T::Mesh, std::slice::from_ref(&sword))?;
    assert_eq!(doc.history_lengths().0, start.0 + 2);
    let model = doc.skeletal_document();
    assert_eq!(model.slot(&slot.id).unwrap().placeholders.len(), 2);
    let tree = doc.bone_tree();
    assert!(node(&tree, &sword.id).unwrap().slot_setup_active);
    assert!(!node(&tree, &axe.id).unwrap().slot_setup_active);
    assert_eq!(
        child_ids(&doc.bone_tree(), &slot.id),
        [sword.id.clone(), axe.id.clone()]
    );
    let deformer = doc.deformer_tree();
    assert!(
        node(&deformer, &hand.id)
            .unwrap()
            .children
            .iter()
            .any(|n| n.id == axe.id)
    );
    let parts = doc.part_tree();
    assert!(child_ids(&parts, &part.id).contains(&axe.id));
    assert!(node(&parts, &slot.id).is_none());
    assert!(node(&deformer, &slot.id).is_none());
    assert!(node(&tree, &part.id).is_none());
    assert!(!child_ids(&tree, &hand.id).contains(&axe.id));
    doc.undo()?;
    assert_eq!(child_ids(&doc.bone_tree(), &slot.id), [sword.id.clone()]);
    doc.undo()?;
    assert!(doc.skeletal_document().skin_order().is_empty());
    doc.redo()?;
    doc.redo()?;
    let folder = tempfile::tempdir()?;
    let saved = doc.save(&folder.path().join("weapons.zipzi"))?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(tree, reopened.bone_tree());
    assert_eq!(parts, reopened.part_tree());
    assert_eq!(deformer, reopened.deformer_tree());

    // Slot membership and the actual deformation parent may point to different branches.
    let warp_plan = doc.plan_scene_object_creation_in(
        P::Deformation,
        T::Warp,
        "Weapon warp".into(),
        std::slice::from_ref(&hand),
    )?;
    let warp = doc
        .execute_scene_object_creation(&warp_plan)?
        .suggested_selection
        .remove(0);
    doc.set_object_property(&axe, "deformer_id", serde_json::json!(warp.id))?;
    assert!(child_ids(&doc.bone_tree(), &slot.id).contains(&axe.id));
    assert!(node(&doc.bone_tree(), &warp.id).is_none());
    assert!(child_ids(&doc.deformer_tree(), &warp.id).contains(&axe.id));
    assert!(children(&doc, &part.id).contains(&axe.id));
    Ok(())
}

#[test]
fn mesh_attachment_property_switches_between_slots_bones_and_deformers_atomically()
-> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let hand = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&hand))?;
    let second = create(&mut doc, T::Slot, std::slice::from_ref(&hand))?;
    let warp = create(&mut doc, T::Warp, std::slice::from_ref(&part))?;
    assert_eq!(
        doc.skeletal_document().bone(&hand.id).unwrap().parent_id,
        None
    );
    let mesh = create(&mut doc, T::Mesh, std::slice::from_ref(&part))?;
    let field = zipzi_editor_core::property::mesh::ATTACHED_TO;
    for (target, geometry, member) in [
        (&*slot.id, &*hand.id, Some(&slot.id)),
        (&*second.id, &*hand.id, Some(&second.id)),
        (&*hand.id, &*hand.id, None),
        (&*warp.id, &*warp.id, None),
        (&*slot.id, &*warp.id, Some(&slot.id)),
        ("", "", None),
    ] {
        let before = doc.bone_tree();
        let previous = doc.property_values(&mesh)?[&field.key].clone();
        let history = doc.history_lengths().0;
        doc.set_object_property(&mesh, field.path, serde_json::json!(target))?;
        let model = doc.skeletal_document();
        assert_eq!(doc.property_values(&mesh)?[&field.key].text(), target);
        assert_eq!(model.slot_for_mesh(&mesh.id).map(|s| &s.id), member);
        assert_eq!(model.mesh(&mesh.id).unwrap().parent(), geometry);
        let tree = doc.bone_tree();
        let owner = member.or_else(|| (geometry == hand.id).then_some(&hand.id));
        let siblings = owner.map_or(tree.as_slice(), |id| &node(&tree, id).unwrap().children);
        assert!(siblings.iter().any(|row| row.id == mesh.id));
        assert_eq!(tree.iter().any(|row| row.id == mesh.id), owner.is_none());
        assert_eq!(doc.history_lengths().0, history + 1);
        doc.undo()?;
        assert_eq!(doc.bone_tree(), before);
        assert_eq!(doc.property_values(&mesh)?[&field.key], previous);
        doc.redo()?;
    }
    doc.set_object_property(&mesh, field.path, serde_json::json!(slot.id))?;
    let before = doc.skeletal_document();
    let history = doc.history_lengths();
    assert!(
        doc.set_object_property(&mesh, field.path, serde_json::json!(part.id))
            .is_err()
    );
    let after = doc.skeletal_document();
    assert_eq!(after.slot(&slot.id), before.slot(&slot.id));
    assert_eq!(after.rig().unwrap().skins, before.rig().unwrap().skins);
    assert_eq!(doc.history_lengths(), history);
    Ok(())
}

#[test]
fn all_scene_defaults_roundtrip_with_one_creation_history_entry_each() -> anyhow::Result<()> {
    let mut d = Document::new_blank()?;
    let part = create(&mut d, T::Part, &[])?;
    let mut created = vec![part.clone()];
    for kind in [T::Mesh, T::Warp, T::Bone, T::Offscreen] {
        created.push(create(&mut d, kind, std::slice::from_ref(&part))?);
    }
    assert_eq!(d.history_lengths(), (5, 0));
    let index_view = d.view();
    let runtime_ids: std::collections::HashSet<_> = created
        .iter()
        .map(|object| {
            uuid::Uuid::parse_str(&object.id).unwrap();
            index_view.object_details_json(object).unwrap()["runtime_id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect();
    assert_eq!(runtime_ids.len(), created.len());
    assert!(!runtime_ids.contains(""));
    assert_eq!(
        children(&d, &part.id),
        created[1..4]
            .iter()
            .map(|r| r.id.clone())
            .collect::<Vec<_>>()
    );
    let root = tempfile::tempdir()?;
    let saved = d.save(&root.path().join("creation.zipzi"))?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(reopened.part_tree(), d.part_tree());
    assert_eq!(reopened.deformer_tree(), d.deformer_tree());
    for document in [&d, &reopened] {
        use zipzi_editor_core::{PropertyValue, property::deformer as props};
        let values = document.property_values(&created[2])?;
        for (field, expected) in [
            (props::COLUMNS.key, 5),
            (props::ROWS.key, 5),
            (props::BEZIER_COLUMNS.key, 2),
            (props::BEZIER_ROWS.key, 2),
        ] {
            assert_eq!(values[&field], PropertyValue::Integer(expected));
        }
    }
    let before = d.part_tree();
    d.undo()?;
    assert!(node(&d.part_tree(), &created[4].id).is_none());
    d.redo()?;
    assert_eq!(d.part_tree(), before);
    Ok(())
}

#[test]
fn organization_creation_keeps_deformation_independent_and_names_unique_in_owner()
-> anyhow::Result<()> {
    let mut d = Document::new_blank()?;
    let part = create(&mut d, T::Part, &[])?;
    let warp = create(&mut d, T::Warp, std::slice::from_ref(&part))?;
    let mesh = create(&mut d, T::Mesh, std::slice::from_ref(&warp))?;
    let index_view = d.view();
    let properties = &index_view.object_details_json(&mesh).unwrap();
    assert_eq!(properties["part_id"], part.id);
    assert_eq!(properties["deformer_id"], "");
    assert!(
        node(&d.deformer_tree(), &warp.id)
            .unwrap()
            .children
            .is_empty()
    );
    assert_eq!(d.object_index().name(&warp), "Created");
    assert_eq!(d.object_index().name(&mesh), "Created 2");
    let other_part = create(&mut d, T::Part, &[])?;
    let other_mesh = create(&mut d, T::Mesh, std::slice::from_ref(&other_part))?;
    assert_eq!(d.object_index().name(&other_mesh), "Created");
    Ok(())
}

#[test]
fn ordinary_and_same_owner_selection_insert_after_last_in_full_order() -> anyhow::Result<()> {
    let mut d = Document::new_blank()?;
    let part = create(&mut d, T::Part, &[])?;
    let a = create(&mut d, T::Mesh, std::slice::from_ref(&part))?;
    let b = create(&mut d, T::Warp, std::slice::from_ref(&part))?;
    let c = create(&mut d, T::Bone, std::slice::from_ref(&part))?;
    let inserted = create(&mut d, T::Mesh, std::slice::from_ref(&a))?;
    assert_eq!(
        children(&d, &part.id),
        [
            a.id.clone(),
            inserted.id.clone(),
            b.id.clone(),
            c.id.clone()
        ]
    );
    let multi = create(&mut d, T::Part, &[b.clone(), a.clone()])?;
    assert_eq!(
        children(&d, &part.id),
        [a.id, inserted.id, b.id, multi.id, c.id]
    );
    Ok(())
}

#[test]
fn single_part_creates_inside_cross_owner_selection_falls_back_to_root() -> anyhow::Result<()> {
    let mut d = Document::new_blank()?;
    let a = create(&mut d, T::Part, &[])?;
    let b = create(&mut d, T::Part, &[])?;
    let nested = create(&mut d, T::Part, std::slice::from_ref(&a))?;
    let mesh_a = create(&mut d, T::Mesh, std::slice::from_ref(&nested))?;
    let mesh_b = create(&mut d, T::Mesh, std::slice::from_ref(&b))?;
    let root = create(&mut d, T::Mesh, &[mesh_a, mesh_b])?;
    assert_eq!(children(&d, &a.id), [nested.id]);
    assert_eq!(children(&d, "unowned"), [root.id]);
    Ok(())
}

#[test]
fn unavailable_or_stale_creation_preserves_context_history_and_redo() -> anyhow::Result<()> {
    let (mut d, _assets) = support::sample_document_with_parts()?;
    let part = ObjectRef::new(ObjectKind::Part, uuid::Uuid::from_u128(103).to_string());
    d.navigate(part.clone())?;
    let plan =
        d.plan_scene_object_creation(T::Mesh, "Stale".into(), std::slice::from_ref(&part))?;
    d.set_objects_locked(std::slice::from_ref(&part), true)?;
    let history = d.history_lengths();
    let context = d.context().clone();
    assert!(
        d.plan_scene_object_creation(T::Part, "Locked".into(), std::slice::from_ref(&part))
            .is_err()
    );
    assert!(d.execute_scene_object_creation(&plan).is_err());
    assert_eq!(d.history_lengths(), history);
    assert_eq!(d.context().selections, context.selections);
    d.undo()?;
    let history = d.history_lengths();
    assert!(d.execute_scene_object_creation(&plan).is_err());
    assert!(
        d.plan_scene_object_creation(T::Offscreen, "Invalid".into(), &[])
            .is_err()
    );
    assert_eq!(d.history_lengths(), history);
    assert!(
        d.plan_scene_object_creation(
            T::Mesh,
            "Missing".into(),
            &[ObjectRef::new(
                ObjectKind::Mesh,
                uuid::Uuid::new_v4().to_string()
            )]
        )
        .is_err()
    );
    Ok(())
}

#[test]
fn modeling_bone_chain_can_be_picked_edited_reopened_and_undone() -> anyhow::Result<()> {
    use zipzi_editor_core::{EditorCommand, HitTarget, ModelPoint, ToolId, ViewportMetrics};
    let mut doc = Document::new_blank()?;
    let root = create(&mut doc, T::Bone, &[])?;
    doc.set_object_property(&root, "length", serde_json::json!(80.))?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    doc.set_object_property(&child, "length", serde_json::json!(80.))?;
    let snapshot = doc.skeletal_document();
    let rig = snapshot.rig().unwrap();
    assert_eq!(rig.bones.len(), 2);
    assert_eq!(rig.bones[1].parent_bone(), Some(root.id.as_str()));
    let length = rig.bones[0].length;
    assert_eq!(rig.bones[1].setup.x, f64::from(length));
    assert_eq!(doc.history_lengths(), (4, 0));
    let tree = doc.part_tree();
    let owner = tree
        .iter()
        .find(|n| n.id == rig.bone_part(&root.id).unwrap())
        .unwrap();
    assert!(
        owner
            .children
            .iter()
            .any(|n| n.reference() == Some(root.clone()))
    );
    assert!(
        owner
            .children
            .iter()
            .any(|n| n.reference() == Some(child.clone()))
    );
    assert_eq!(child_ids(&doc.bone_tree(), &root.id), [child.id.clone()]);
    assert_eq!(
        child_ids(&doc.deformer_tree(), &root.id),
        [child.id.clone()]
    );

    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let view = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(view, 1., None)?;
    let frame = editor.preview_for(view)?.canvas.unwrap();
    let middle = frame.transform.to_viewport(ModelPoint {
        x: length * 1.5,
        y: 0.,
    });
    assert_eq!(
        frame.geometry.hit(
            middle,
            frame.transform,
            &[],
            ToolId::Select,
            Default::default()
        ),
        Some(HitTarget::Object(child.clone()))
    );
    assert!(editor.present_frame(frame));
    editor.execute(EditorCommand::SelectObject(child.clone()))?;
    assert!(
        editor
            .overlay_for_viewport(view)
            .bones
            .iter()
            .any(|b| b.selected)
    );
    let revision = editor.document().unwrap().model_generation();
    let mut local = rig.bones[1].setup;
    local.rotation = 45.;
    editor.execute(EditorCommand::SetBoneSetup {
        bone: zipzi_core::skeleton::Bone {
            setup: local,
            ..rig.bones[1].clone()
        },
        expected_revision: revision,
    })?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .object_details_json(&child)
            .unwrap()["setup"]["rotation"],
        45.
    );

    let updated = editor.preview_for(view)?.canvas.unwrap();
    let delta = length * std::f32::consts::FRAC_1_SQRT_2;
    let expected = updated.transform.to_viewport(ModelPoint {
        x: length + delta,
        y: delta,
    });
    assert!(editor.present_frame(updated));
    let overlay = editor.overlay_for_viewport(view);
    let drawn = overlay.bones.iter().find(|b| b.selected).unwrap();
    assert!((drawn.tip.x - expected.x).abs() < 1e-3 && (drawn.tip.y - expected.y).abs() < 1e-3);

    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("bones.zipzi");
    let task = editor.prepare_save(view.document, &path, false)?;
    editor.finish_save(&mut task.run())?;
    let reopened = Document::open(&path)?;
    assert_eq!(
        reopened.skeletal_document().rig().unwrap().bones[1].setup,
        local
    );
    assert_eq!(reopened.part_tree(), editor.document().unwrap().part_tree());
    for _ in 0..5 {
        editor.execute(EditorCommand::Undo)?;
    }
    let doc = editor.document().unwrap();
    assert!(doc.skeletal_document().rig().is_none());
    assert!(doc.part_tree().is_empty());
    Ok(())
}

#[test]
fn unselected_bone_captures_translation_and_rotation_on_first_press() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        CanvasGestureKind, CanvasInput, EditorCommand, ViewportInteractionKind, ViewportMetrics,
        ViewportPoint,
    };
    let mut doc = Document::new_blank()?;
    let object = create(&mut doc, T::Bone, &[])?;
    doc.set_object_property(&object, "length", serde_json::json!(80.))?;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let view = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(view, 1., None)?;
    let present = |editor: &mut zipzi_editor_core::Editor| -> anyhow::Result<_> {
        let frame = editor.preview_for(view)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        Ok(editor.overlay_for_viewport(view))
    };
    for kind in [CanvasGestureKind::Move, CanvasGestureKind::Rotate] {
        editor.execute(EditorCommand::SelectObjects(vec![]))?;
        let overlay = present(&mut editor)?;
        let bone = &overlay.bones[0];
        assert!(!bone.selected);
        let root = bone.origin;
        let (press, point) = if kind == CanvasGestureKind::Move {
            (
                root,
                ViewportPoint {
                    x: root.x + 12.,
                    y: root.y - 8.,
                },
            )
        } else {
            let radius = (bone.tip.x - root.x) * 0.6;
            (
                ViewportPoint {
                    x: root.x + radius,
                    y: root.y,
                },
                ViewportPoint {
                    x: root.x,
                    y: root.y - radius,
                },
            )
        };
        let history = editor.document().unwrap().history_lengths().0;
        let token = editor
            .begin_canvas_gesture(view, press, false, false, false)?
            .capture
            .unwrap();
        assert_eq!(token.kind, ViewportInteractionKind::Pose);
        assert_eq!(
            editor.overlay_for_viewport(view).feedback.active_gesture,
            Some(kind)
        );
        let update = editor.update_canvas_gesture(
            token,
            CanvasInput::Move {
                point,
                left_down: true,
            },
        )?;
        assert!(update.model_changed);
        let overlay = present(&mut editor)?;
        assert!(overlay.marquee.is_none());
        assert_eq!(overlay.feedback.active_gesture, Some(kind));
        assert!(overlay.bones[0].selected);
        editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
        let doc = editor.document().unwrap();
        assert_eq!(doc.history_lengths().0, history + 1);
        let setup = doc.skeletal_document().bone(&object.id).unwrap().setup;
        assert_eq!((setup.x, setup.y), (12., 8.));
        let angle = if kind == CanvasGestureKind::Move {
            0.
        } else {
            90.
        };
        assert!((setup.rotation - angle).abs() < 0.001);
    }
    present(&mut editor)?;
    let empty = ViewportPoint { x: 16., y: 16. };
    let token = editor
        .begin_canvas_gesture(view, empty, false, false, false)?
        .capture
        .unwrap();
    assert_eq!(token.kind, ViewportInteractionKind::Modeling);
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ViewportPoint { x: 40., y: 40. },
            left_down: true,
        },
    )?;
    assert!(editor.overlay_for_viewport(view).marquee.is_some());
    editor.update_canvas_gesture(token, CanvasInput::Cancel)?;
    Ok(())
}

#[test]
fn bone_parent_keeps_mesh_and_warp_in_place_through_properties_tree_and_native_save()
-> anyhow::Result<()> {
    use serde_json::json;
    use zipzi_editor_core::{PaletteMove, PalettePosition, PaletteProjection};
    let (mut doc, assets) = support::rectangle_document(true)?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    let root = create(&mut doc, T::Bone, &[])?;
    let bone = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let part = ObjectRef::new(
        ObjectKind::Part,
        doc.skeletal_document()
            .rig()
            .unwrap()
            .bone_part(&root.id)
            .unwrap(),
    );
    let mesh_part = doc
        .skeletal_document()
        .mesh(&mesh.id)
        .unwrap()
        .part_id
        .clone();
    assert_ne!(mesh_part, part.id);
    let source_part = ObjectRef::new(ObjectKind::Part, &mesh_part);
    doc.set_objects_locked(std::slice::from_ref(&source_part), true)?;
    assert!(
        doc.set_object_property(&mesh, "deformer_id", json!(bone.id))
            .is_err()
    );
    doc.set_objects_locked(std::slice::from_ref(&source_part), false)?;
    let warp = create(&mut doc, T::Warp, std::slice::from_ref(&part))?;
    let parameter = doc.parameters()[0].id.clone();
    doc.set_preview_parameter(&parameter, 0.5)?;
    let positions = |d: &mut Document| -> anyhow::Result<Vec<zipzi_core::Vec2>> {
        Ok(d.snapshot()?
            .runtime_frame
            .drawables
            .iter()
            .find(|m| m.id == mesh.id)
            .unwrap()
            .positions
            .clone())
    };
    let points = |d: &mut Document| -> anyhow::Result<Vec<zipzi_core::Vec2>> {
        Ok(d.snapshot()?
            .runtime_frame
            .deformers
            .iter()
            .find(|t| t.id == warp.id)
            .unwrap()
            .points
            .clone())
    };
    let close = |a: &[zipzi_core::Vec2], b: &[zipzi_core::Vec2]| {
        assert!(!a.is_empty());
        assert_eq!(a.len(), b.len());
        for (p, q) in a.iter().zip(b) {
            assert!((p.x - q.x).hypot(p.y - q.y) < 0.001, "{p:?} != {q:?}");
        }
    };
    let blend = doc
        .parameters()
        .iter()
        .find(|p| p.name == "Blend")
        .unwrap()
        .id
        .clone();
    let sample = |d: &mut Document, pose, delta| -> anyhow::Result<_> {
        d.set_preview_parameter(&parameter, pose)?;
        d.set_preview_parameter(&blend, delta)?;
        positions(d)
    };
    let mut samples = Vec::new();
    for (pose, delta) in [(0., 0.), (1., 0.), (0., 1.), (0.4, 0.75), (1., 1.)] {
        samples.push((pose, delta, sample(&mut doc, pose, delta)?));
    }
    let original = sample(&mut doc, 0.5, 0.)?;
    let lattice = points(&mut doc)?;
    doc.set_object_property(&mesh, "deformer_id", json!(bone.id))?;
    close(&positions(&mut doc)?, &original);
    assert_eq!(
        doc.skeletal_document().geometry_space(&mesh.id)?,
        zipzi_sdk::GeometrySpace::BoneLocal(bone.id.clone())
    );
    assert!(
        node(&doc.deformer_tree(), &bone.id)
            .unwrap()
            .children
            .iter()
            .any(|n| n.id == mesh.id)
    );
    doc.undo()?;
    assert_eq!(
        doc.skeletal_document().scene_deformer_parent(&mesh.id),
        Some("")
    );
    doc.redo()?;
    for (pose, delta, expected) in samples {
        close(&sample(&mut doc, pose, delta)?, &expected);
    }
    sample(&mut doc, 0.5, 0.)?;
    let plan = doc.plan_palette_move(PaletteMove {
        sources: vec![warp.clone()],
        target: Some(bone.clone()),
        projection: PaletteProjection::Deformation,
        position: PalettePosition::Inside,
    })?;
    doc.execute_palette_move(&plan)?;
    close(&points(&mut doc)?, &lattice);
    let saved = doc.save(&assets.path().join("bound.zipzi"))?;
    let mut reopened = Document::open(&saved.path)?;
    assert_eq!(
        reopened.skeletal_document().mesh(&mesh.id).unwrap().part_id,
        mesh_part
    );
    assert!(child_ids(&reopened.bone_tree(), &bone.id).contains(&mesh.id));
    assert!(child_ids(&reopened.part_tree(), &mesh_part).contains(&mesh.id));
    let model = reopened.skeletal_document();
    let report = model.analyze_deletion(
        &zipzi_core::document::DeletionRequest {
            roots: vec![
                model.deletion_target(zipzi_contract::authoring::ObjectKind::Bone, &bone.id)?,
            ],
            ..Default::default()
        },
        Default::default(),
        &Default::default(),
    )?;
    assert!(
        report
            .structural_blockers
            .iter()
            .any(|blocker| blocker.object_id == mesh.id)
    );
    reopened.set_preview_parameter(&parameter, 0.5)?;
    close(&positions(&mut reopened)?, &original);
    close(&points(&mut reopened)?, &lattice);
    for object in [&mesh, &warp] {
        assert_eq!(
            reopened
                .skeletal_document()
                .scene_deformer_parent(&object.id),
            Some(bone.id.as_str())
        );
    }
    reopened.set_object_property(&mesh, "deformer_id", json!(warp.id))?;
    close(&positions(&mut reopened)?, &original);
    let uv_geometry = reopened.skeletal_document().mesh(&mesh.id).unwrap().clone();
    for target in [&root.id, ""] {
        reopened.set_object_property(&warp, "parent_id", json!(target))?;
        close(&positions(&mut reopened)?, &original);
        close(&points(&mut reopened)?, &lattice);
        assert_eq!(
            reopened.skeletal_document().mesh(&mesh.id),
            Some(&uv_geometry)
        );
    }
    Ok(())
}

#[test]
fn bone_parent_canvas_drag_inverts_the_displayed_mirrored_bone_space() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        CanvasInput, EditorCommand, PaletteProjection, ViewportMetrics, ViewportPoint,
    };
    let (mut doc, _assets) = support::rectangle_document(false)?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    let bone = create(&mut doc, T::Bone, &[])?;
    doc.validate_scene_object_creation_in(
        PaletteProjection::Deformation,
        T::Warp,
        std::slice::from_ref(&bone),
    )?;
    let plan = doc.plan_scene_object_creation_in(
        PaletteProjection::Deformation,
        T::Warp,
        "Face".into(),
        std::slice::from_ref(&bone),
    )?;
    let warp = doc
        .execute_scene_object_creation(&plan)?
        .suggested_selection[0]
        .clone();
    let part = doc
        .skeletal_document()
        .bone_record(&bone.id)
        .unwrap()
        .part()
        .to_owned();
    doc.set_object_property(&mesh, "part_id", serde_json::json!(part))?;
    doc.set_object_property(&mesh, "deformer_id", serde_json::json!(bone.id))?;
    let mut editor = support::editor_from_document(doc);
    let doc = editor.document().unwrap();
    let mut definition = doc
        .skeletal_document()
        .rig()
        .unwrap()
        .bone(&bone.id)
        .unwrap()
        .clone();
    definition.setup.rotation = 33.;
    definition.setup.scale_x = -1.25;
    definition.setup.shear_y = 15.;
    editor.execute(EditorCommand::SetBoneSetup {
        bone: definition,
        expected_revision: doc.model_generation(),
    })?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 800.,
        height: 600.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(binding, 1., None)?;
    for object in [warp, mesh] {
        editor.execute(EditorCommand::SelectObject(object))?;
        support::present_canvas(&mut editor)?;
        let start = editor.overlay().vertices[0].position;
        let end = ViewportPoint {
            x: start.x + 18.,
            y: start.y - 11.,
        };
        for input in [
            CanvasInput::Down {
                point: start,
                primary: false,
                shift: false,
                alt: false,
            },
            CanvasInput::Move {
                point: end,
                left_down: true,
            },
            CanvasInput::Up { point: end },
        ] {
            support::pointer_input(&mut editor, input)?;
        }
        support::present_canvas(&mut editor)?;
        let moved = editor.overlay().vertices[0].position;
        assert!(
            (moved.x - end.x).hypot(moved.y - end.y) < 0.01,
            "{moved:?} != {end:?}"
        );
        editor.execute(EditorCommand::Undo)?;
        support::present_canvas(&mut editor)?;
        assert_eq!(editor.overlay().vertices[0].position, start);
    }
    Ok(())
}

#[test]
fn slot_skin_editing_preserves_eye_geometry_selection_and_draw_order() -> anyhow::Result<()> {
    use zipzi_core::{DrawableFrame, FrameEvaluator, Vec2};
    use zipzi_editor_core::{Editor, EditorCommand, PaletteProjection};
    use zipzi_sdk::{RigEdit, SkinMappingTarget};

    fn edit(editor: &mut Editor, edit: RigEdit) -> anyhow::Result<()> {
        let expected_revision = editor.document().unwrap().model_generation();
        editor.execute(EditorCommand::EditRig {
            edit,
            expected_revision,
        })?;
        Ok(())
    }
    fn frame(d: &Document) -> DrawableFrame {
        let mut frame = DrawableFrame::default();
        assert!(
            FrameEvaluator::default()
                .evaluate(&d.skeletal_document(), &Default::default(), &mut frame)
                .is_ok()
        );
        frame
    }
    fn close(points: &[Vec2], expected: &[Vec2]) {
        assert!(!expected.is_empty());
        assert_eq!(points.len(), expected.len());
        for (p, q) in points.iter().zip(expected) {
            assert!(
                (p.x - q.x).hypot(p.y - q.y) < 0.001,
                "{p:?}, expected {q:?}"
            );
        }
    }
    let (mut doc, temp) = support::sample_document_with_two_layers()?;
    let mesh_ids = doc.skeletal_document().mesh_order().to_vec();
    let blue = &mesh_ids[0];
    let brown = &mesh_ids[1];
    let root = create(&mut doc, T::Bone, &[])?;
    let head = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let warp = doc.plan_scene_object_creation_in(
        PaletteProjection::Deformation,
        T::Warp,
        "Lid".into(),
        std::slice::from_ref(&root),
    )?;
    let warp = doc
        .execute_scene_object_creation(&warp)?
        .suggested_selection[0]
        .clone();
    let part = doc
        .skeletal_document()
        .bone_record(&root.id)
        .unwrap()
        .part()
        .to_string();
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&head))?;
    let second_slot = create(&mut doc, T::Slot, std::slice::from_ref(&root))?;
    let second_key = create(&mut doc, T::Placeholder, std::slice::from_ref(&second_slot))?;
    let fallback = create(&mut doc, T::Skin, &[])?;
    let alternate = create(&mut doc, T::Skin, &[])?;
    let model = doc.skeletal_document();
    let key = model.rig().unwrap().slots[0]
        .setup_placeholder_id
        .clone()
        .unwrap();
    let mapping = |skin: &ObjectRef, target| RigEdit::SetSkinMapping {
        skin: skin.id.clone(),
        slot: slot.id.clone(),
        placeholder: key.clone(),
        target,
        enable_mesh: false,
    };
    let blue_mapping = mapping(&fallback, Some(SkinMappingTarget::Mesh(blue.clone())));
    let mut outside = support::editor_from_document(doc);
    let history = outside.document().unwrap().history_lengths();
    assert!(edit(&mut outside, blue_mapping.clone()).is_err());
    assert_eq!(outside.document().unwrap().history_lengths(), history);

    let path = temp.path().join("eye.zipzi");
    let doc_id = outside.active_id().unwrap();
    let task = outside.prepare_save(doc_id, &path, false)?;
    outside.finish_save(&mut task.run())?;
    let mut doc = Document::open(&path)?;
    for id in [blue, brown] {
        doc.set_object_property(
            &ObjectRef::new(ObjectKind::Mesh, id),
            "part_id",
            serde_json::json!(part),
        )?;
    }
    doc.set_object_property(
        &ObjectRef::new(ObjectKind::Mesh, brown),
        "deformer_id",
        serde_json::json!(warp.id),
    )?;
    let before = frame(&doc);
    let draw =
        |f: &DrawableFrame, id: &str| f.drawables.iter().find(|d| d.id == id).unwrap().clone();
    let blue_setup = draw(&before, blue).positions;
    let brown_setup = draw(&before, brown).positions;
    let mut editor = support::editor_from_document(doc);
    edit(&mut editor, blue_mapping)?;
    edit(
        &mut editor,
        mapping(&alternate, Some(SkinMappingTarget::Mesh(brown.clone()))),
    )?;
    let doc = editor.document().unwrap();
    let state = doc.skeletal_document();
    let rig = state.rig().unwrap();
    assert_eq!(rig.members().count(), 2);
    assert_eq!(state.mesh(blue).unwrap().parent(), head.id);
    assert_eq!(state.mesh(brown).unwrap().parent(), warp.id);
    let active = frame(doc);
    close(&draw(&active, blue).positions, &blue_setup);
    assert!(draw(&active, brown).indices.is_empty());
    assert_eq!(active.drawables.len(), 2);

    let attachment = rig.skins[0].entries[0].target_id.clone();
    edit(
        &mut editor,
        mapping(&alternate, Some(SkinMappingTarget::Mesh(attachment))),
    )?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .rig()
            .unwrap()
            .members()
            .count(),
        2
    );
    editor.execute(EditorCommand::Undo)?;
    let history = editor.document().unwrap().history_lengths();
    assert!(
        edit(
            &mut editor,
            RigEdit::SetSkinMapping {
                skin: alternate.id.clone(),
                slot: second_slot.id.clone(),
                placeholder: second_key.id.clone(),
                target: Some(SkinMappingTarget::Mesh(blue.clone())),
                enable_mesh: false,
            }
        )
        .is_err()
    );
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    let mut bone = rig.bone(&head.id).unwrap().clone();
    bone.setup.rotation += 90.;
    let old_revision = editor.document().unwrap().model_generation();
    editor.execute(EditorCommand::SetBoneSetup {
        bone,
        expected_revision: old_revision,
    })?;
    assert!(
        editor
            .execute(EditorCommand::EditRig {
                edit: mapping(&alternate, None),
                expected_revision: old_revision
            })
            .is_err()
    );
    let doc = editor.document().unwrap();
    let posed = frame(doc);
    let setup_world = state.prepared_rig().unwrap().unwrap();
    let updated = doc.skeletal_document();
    let head_index = rig.bones.iter().position(|b| b.id == head.id).unwrap();
    let original = setup_world.setup_worlds()[head_index];
    let rotated = updated.prepared_rig().unwrap().unwrap().setup_worlds()[head_index];
    let expected: Vec<_> = blue_setup
        .iter()
        .map(|p| {
            let local = original.inverse_point([p.x.into(), p.y.into()]).unwrap();
            let [x, y] = rotated.point(local);
            Vec2::new(x as f32, y as f32)
        })
        .collect();
    close(&draw(&posed, blue).positions, &expected);
    editor.execute(EditorCommand::SelectObject(alternate.clone()))?;
    assert!(
        !draw(&frame(editor.document().unwrap()), blue)
            .indices
            .is_empty()
    );
    let expected_revision = editor.document().unwrap().model_generation();
    editor.execute(EditorCommand::SetSetupSkins {
        skins: vec![alternate.id.clone()],
        expected_revision,
    })?;
    let active = frame(editor.document().unwrap());
    assert!(draw(&active, blue).indices.is_empty());
    close(&draw(&active, brown).positions, &brown_setup);
    close(&active.deformers[0].points, &before.deformers[0].points);
    edit(
        &mut editor,
        RigEdit::SetSlotOrder {
            slot: slot.id.clone(),
            index: 1,
        },
    )?;
    assert_eq!(
        draw(&frame(editor.document().unwrap()), brown).draw_order,
        1
    );
    edit(
        &mut editor,
        RigEdit::SetSlotColor {
            slot: slot.id.clone(),
            color: [0.2, 0.4, 0.8, 0.75],
        },
    )?;
    let tinted = draw(&frame(editor.document().unwrap()), brown);
    assert_eq!(
        (tinted.opacity, tinted.multiply_color[..3].to_vec()),
        (0.75, vec![0.2, 0.4, 0.8])
    );
    edit(
        &mut editor,
        RigEdit::SetSlotPlaceholder {
            slot: slot.id.clone(),
            placeholder: None,
        },
    )?;
    assert!(
        frame(editor.document().unwrap())
            .drawables
            .iter()
            .all(|d| d.indices.is_empty())
    );
    editor.execute(EditorCommand::Undo)?;
    edit(&mut editor, mapping(&alternate, None))?;
    let inherited = frame(editor.document().unwrap());
    assert!(draw(&inherited, brown).indices.is_empty());
    close(&draw(&inherited, blue).positions, &expected);
    assert!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .slot_for_mesh(brown)
            .is_some()
    );
    edit(
        &mut editor,
        RigEdit::SetSkinMapping {
            skin: alternate.id.clone(),
            slot: second_slot.id.clone(),
            placeholder: second_key.id,
            target: Some(SkinMappingTarget::Mesh(brown.clone())),
            enable_mesh: false,
        },
    )?;
    let moved = editor.document().unwrap().skeletal_document();
    assert_eq!(moved.slot_for_mesh(brown).unwrap().id, second_slot.id);
    assert_eq!(moved.mesh(brown).unwrap().parent(), warp.id);
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::Undo)?;
    let expected_frame = frame(editor.document().unwrap());
    let task = editor.prepare_save(editor.active_id().unwrap(), &path, false)?;
    editor.finish_save(&mut task.run())?;
    let reopened = Document::open(&path)?;
    assert_eq!(frame(&reopened), expected_frame);
    assert_eq!(
        reopened.skeletal_document().rig().unwrap().setup_skins,
        vec![alternate.id]
    );
    Ok(())
}

#[test]
fn mixed_bone_and_lock_history_refreshes_canvas_labels() -> anyhow::Result<()> {
    use zipzi_editor_core::EditorCommand;
    let mut doc = Document::new_blank()?;
    let target = create(&mut doc, T::Bone, &[])?;
    let snapshot = doc.skeletal_document();
    let mut bone = snapshot.bone(&target.id).unwrap().clone();
    let original_name = bone.name.clone();
    bone.name = "Forearm".into();
    let mut flags = snapshot.editor_state().clone();
    flags.objects.entry(target.id.clone()).or_default().locked = true;

    let session = doc.runtime_session_id();
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(zipzi_editor_core::ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let host = editor.runtime_host();
    {
        let mut runtime = host.write();
        let client = runtime.register_client()?;
        runtime.attach(client, session)?;
        let version = runtime.session_read(client, session)?.version();
        let draft = runtime.begin_draft(client, version)?;
        let (draft, ()) = runtime.batch(client, draft, |commands| {
            commands.set_bone_properties(bone, None)?;
            commands.replace_editor_state(flags)
        })?;
        runtime.publish(client, draft, "Rename and lock bone")?;
    }
    assert!(editor.sync_runtime()?);
    let frame = editor.preview()?.canvas.unwrap();
    assert_eq!(frame.geometry.index.name(&target), "Forearm");
    assert!(editor.present_frame(frame));
    for (command, name) in [
        (EditorCommand::Undo, original_name.as_str()),
        (EditorCommand::Redo, "Forearm"),
    ] {
        editor.execute(command)?;
        let frame = editor.preview()?.canvas.unwrap();
        assert_eq!(frame.geometry.index.name(&target), name);
        assert!(editor.present_frame(frame));
    }
    Ok(())
}

#[test]
fn bone_creation_without_selection_checks_its_default_part_lock() -> anyhow::Result<()> {
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    doc.validate_scene_object_creation_context(T::Bone, &[])?;
    doc.set_objects_locked(std::slice::from_ref(&part), true)?;
    let selected = doc
        .validate_scene_object_creation_context(T::Bone, &[part])
        .unwrap_err();
    let unselected = doc
        .validate_scene_object_creation_context(T::Bone, &[])
        .unwrap_err();
    assert_eq!(unselected.to_string(), selected.to_string());
    assert!(
        doc.plan_scene_object_creation(T::Bone, "Root".into(), &[])
            .is_err()
    );
    Ok(())
}

#[test]
fn independent_bone_chains_under_one_part_survive_native_save() -> anyhow::Result<()> {
    use zipzi_animation::skeletal::SkeletalClip;
    use zipzi_core::document::{MotionContainer, MotionEdit};
    use zipzi_core::skeleton::{Bone, BoneChannel};
    use zipzi_sdk::MotionCurveEdit;
    let temp = tempfile::tempdir()?;
    let id = || uuid::Uuid::new_v4().to_string();
    let mut sdk = support::fixture_session(
        &id(),
        zipzi_core::Canvas::new(100., 100., Default::default(), 1.),
    )?;
    let part_id: zipzi_core::PartId = id().into();
    let a = ObjectRef::new(ObjectKind::Bone, id());
    support::publish_fixture(&mut sdk, "Create first root through SDK", |edit| {
        support::insert_fixture_part(
            edit,
            zipzi_core::Part {
                id: part_id.as_str().into(),
                ..Default::default()
            },
        )?;
        edit.create_bone(
            Some(part_id.clone()),
            Bone {
                id: a.id.clone(),
                name: "First root".into(),
                parent_id: None,
                length: 20.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: Default::default(),
                ..Default::default()
            },
        )
    })?;
    let source = temp.path().join("first-root.zipzi");
    support::save_fixture(&mut sdk, &source)?;
    let mut doc = Document::open(&source)?;
    let part = ObjectRef::new(ObjectKind::Part, part_id.as_str());
    let b = create(&mut doc, T::Bone, &[part])?;
    let a_child = create(&mut doc, T::Bone, std::slice::from_ref(&a))?;
    let b_child = create(&mut doc, T::Bone, std::slice::from_ref(&b))?;
    let roots = doc.bone_tree();
    assert_eq!(
        roots
            .iter()
            .filter_map(|node| node.reference())
            .collect::<Vec<_>>(),
        [a.clone(), b.clone()]
    );
    let mut editor = support::editor_from_document(doc);
    let motion_id = id();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    support::publish_host(&host, client, session, "Animate the first root", |edit| {
        edit.edit_motion(MotionEdit::Create {
            id: motion_id.clone(),
            name: "Turn".into(),
            registration_id: id(),
            destination: MotionContainer::Root,
        })?;
        edit.edit_motion_curve(
            &motion_id,
            MotionCurveEdit::WriteBoneKey {
                bone: a.id.clone(),
                channel: BoneChannel::Rotation,
                track_id: id(),
                key_id: id(),
                time: 0.5,
                value: Some(90.),
            },
        )
    })?;
    editor.sync_runtime()?;
    let original = editor.document().unwrap().skeletal_document();
    for (bone, parent) in [
        (&a, None),
        (&b, None),
        (&a_child, Some(&a)),
        (&b_child, Some(&b)),
    ] {
        let record = original.bone_record(&bone.id).unwrap();
        assert_eq!(record.part_id.as_ref(), Some(&part_id));
        assert_eq!(record.bone.parent_bone(), parent.map(|b| b.id.as_str()));
    }
    let sample_worlds = |document: &zipzi_core::state::DocumentState| -> anyhow::Result<_> {
        let clip = SkeletalClip::bind_motion(document, &motion_id)?;
        let pose = clip.sample(0.5)?;
        Ok(document
            .prepared_rig()
            .map_err(Clone::clone)?
            .unwrap()
            .pose_worlds(pose.pose(None))?)
    };
    let prepared = original.prepared_rig().unwrap().unwrap();
    let animated = sample_worlds(&original)?;
    assert_ne!(animated[0], prepared.setup_worlds()[0]);
    assert_ne!(animated[2], prepared.setup_worlds()[2]);
    assert_eq!(animated[1], prepared.setup_worlds()[1]);
    assert_eq!(animated[3], prepared.setup_worlds()[3]);

    let file = temp.path().join("chains.zipzi");
    let document = editor.primary_viewport_binding().unwrap().document;
    let save = editor.prepare_save(document, &file, false)?;
    editor.finish_save(&mut save.run())?;
    let reopened = Document::open(&file)?.skeletal_document();
    assert_eq!(reopened.bone_order(), original.bone_order());
    for id in original.bone_order() {
        assert_eq!(reopened.bone_record(id), original.bone_record(id));
    }
    assert_eq!(sample_worlds(&reopened)?, animated);
    Ok(())
}

#[test]
fn skeletal_constraint_property_edits_follow_the_native_record_through_history()
-> anyhow::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (mut doc, _) = Document::import_spine(&path)?;
    let original = doc.skeletal_document();
    let id = &original.skeletal_constraint_order()[0];
    let target = ObjectRef::new(ObjectKind::RigConstraint, id);
    doc.set_object_property(&target, "name", serde_json::json!("Spring"))?;
    let mut editor = support::editor_from_document(doc);
    let expected = original.skeletal_constraint(id).unwrap();
    for (command, name) in [
        (None, "Spring"),
        (
            Some(zipzi_editor_core::EditorCommand::Undo),
            expected.name.as_str(),
        ),
        (Some(zipzi_editor_core::EditorCommand::Redo), "Spring"),
    ] {
        if let Some(command) = command {
            editor.execute(command)?;
        }
        let doc = editor.document().unwrap();
        assert_eq!(doc.object_index().name(&target), name);
        let state = doc.skeletal_document();
        assert_eq!(
            state.skeletal_constraint_order(),
            original.skeletal_constraint_order()
        );
        let mut constraint = expected.clone();
        constraint.name = name.into();
        assert_eq!(state.skeletal_constraint(id), Some(&constraint));
    }
    Ok(())
}

#[test]
fn cubism_import_can_author_native_bones_slots_skins_and_motion() -> anyhow::Result<()> {
    use zipzi_animation::skeletal::SkeletalClip;
    use zipzi_core::document::{MotionContainer, MotionEdit};
    use zipzi_core::skeleton::BoneChannel;
    use zipzi_sdk::{MotionCurveEdit, RigEdit, SkinMappingTarget};
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/external_v42/model.model3.json");
    let (mut doc, _) = Document::import_model3(&path)?;
    let state = doc.skeletal_document();
    let mesh = state
        .mesh_order()
        .iter()
        .filter_map(|id| state.mesh(id))
        .find(|mesh| state.part(&mesh.part_id).is_some())
        .expect("a Cubism mesh organized in a Part");
    let part = ObjectRef::new(ObjectKind::Part, &mesh.part_id);
    let bone = create(&mut doc, T::Bone, &[part])?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&bone))?;
    let skin = create(&mut doc, T::Skin, &[])?;
    let key = doc
        .skeletal_document()
        .slot(&slot.id)
        .unwrap()
        .setup_placeholder_id
        .clone()
        .unwrap();
    let mut editor = support::editor_from_document(doc);
    let id = || uuid::Uuid::new_v4().to_string();
    let motion = id();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    support::publish_host(
        &host,
        client,
        session,
        "Author the imported model",
        |edit| {
            edit.edit_rig(RigEdit::SetSkinMapping {
                skin: skin.id.clone(),
                slot: slot.id.clone(),
                placeholder: key.clone(),
                target: Some(SkinMappingTarget::Mesh(mesh.id.clone())),
                enable_mesh: false,
            })?;
            edit.edit_motion(MotionEdit::Create {
                id: motion.clone(),
                name: "Wave".into(),
                registration_id: id(),
                destination: MotionContainer::Root,
            })?;
            edit.edit_motion_curve(
                &motion,
                MotionCurveEdit::WriteBoneKey {
                    bone: bone.id.clone(),
                    channel: BoneChannel::Rotation,
                    track_id: id(),
                    key_id: id(),
                    time: 0.5,
                    value: Some(45.),
                },
            )
        },
    )?;
    editor.sync_runtime()?;
    let authored = editor.document().unwrap().skeletal_document();
    let mapping = &authored.skin(&skin.id).unwrap().entries[0];
    assert_eq!(
        (&mapping.slot_id, &mapping.placeholder_id),
        (&slot.id, &key)
    );
    assert_eq!(
        authored
            .slot_member(&mapping.target_id)
            .unwrap()
            .1
            .mesh_id()
            .unwrap(),
        mesh.id
    );
    let clip = SkeletalClip::bind_motion(&authored, &motion)?;
    let bone_slot = authored
        .bone_order()
        .iter()
        .position(|id| id == &bone.id)
        .unwrap();
    assert_eq!(clip.sample(0.5)?.locals[bone_slot].rotation, 45.);
    Ok(())
}

#[test]
fn canvas_chain_lengths_and_parent_preview_keep_the_sleeve_in_setup() -> anyhow::Result<()> {
    use zipzi_core::skeleton::{BoneLocal, Inherit};
    use zipzi_editor_core::*;
    let (mut doc, _assets) = support::rectangle_document(false)?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    let part = create(&mut doc, T::Part, &[])?;
    doc.set_object_property(&mesh, "part_id", serde_json::json!(part.id))?;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 480.,
        height: 480.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    let document = binding.document;
    editor.set_viewport_zoom(binding, 2., None)?;
    editor.execute(EditorCommand::SelectObject(part.clone()))?;
    editor.set_bone_chain_tool(binding, true)?;
    let draw = |editor: &mut Editor, start: ModelPoint, end: ModelPoint| -> anyhow::Result<()> {
        let frame = editor.preview_for(binding)?.canvas.unwrap();
        let start = frame.transform.to_viewport(start);
        let point = frame.transform.to_viewport(end);
        assert!(editor.present_frame(frame));
        let token = editor
            .begin_canvas_gesture(binding, start, false, false, false)?
            .capture
            .unwrap();
        assert!(
            editor
                .update_canvas_gesture(token, CanvasInput::Up { point })?
                .model_changed
        );
        Ok(())
    };
    let history = editor.document().unwrap().history_lengths().0;
    let shoulder = ModelPoint { x: -20., y: -5. };
    let elbow = ModelPoint { x: 0., y: -5. };
    let wrist_point = ModelPoint { x: 0., y: 15. };
    draw(&mut editor, shoulder, elbow)?;
    let arm = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    draw(&mut editor, elbow, wrist_point)?;
    let forearm = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    draw(&mut editor, wrist_point, ModelPoint { x: 10., y: 20. })?;
    let wrist = editor
        .document()
        .unwrap()
        .context()
        .selection
        .clone()
        .unwrap();
    editor.dispatch(editor.command_for_viewport(
        CommandId::CancelGesture,
        binding,
        CommandSource::Shortcut,
    ))?;
    assert!(!editor.bone_chain_active_for(binding));
    assert_eq!(editor.document().unwrap().history_lengths().0, history + 3);
    let model = editor.document().unwrap().skeletal_document();
    assert_eq!(model.bone(&forearm.id).unwrap().setup.x, 20.);
    assert_eq!(
        model.bone(&forearm.id).unwrap().parent_bone(),
        Some(arm.id.as_str())
    );
    assert!((model.bone(&wrist.id).unwrap().setup.x - 20.).abs() < 1e-5);

    editor.execute(EditorCommand::SelectObject(forearm.clone()))?;
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    let tip = frame.transform.to_viewport(ModelPoint { x: 0., y: 15. });
    assert!(editor.present_frame(frame));
    let grip = editor
        .begin_canvas_gesture(binding, tip, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        grip,
        CanvasInput::Up {
            point: ViewportPoint {
                x: tip.x,
                y: tip.y - 12.,
            },
        },
    )?;
    let model = editor.document().unwrap().skeletal_document();
    assert!((model.bone(&forearm.id).unwrap().length - 26.).abs() < 1e-4);
    assert!((model.bone(&wrist.id).unwrap().setup.x - 20.).abs() < 1e-5);

    let warp = editor.plan_scene_object_creation_in(
        PaletteProjection::Deformation,
        T::Warp,
        "Cuff Warp".into(),
        std::slice::from_ref(&forearm),
    )?;
    let warp = editor
        .execute_scene_object_creation(document, &warp)?
        .suggested_selection[0]
        .clone();
    let move_mesh = editor.document().unwrap().plan_palette_move(PaletteMove {
        projection: PaletteProjection::Deformation,
        sources: vec![mesh.clone()],
        target: Some(warp.clone()),
        position: PalettePosition::Inside,
    })?;
    editor.execute_palette_move(document, &move_mesh)?;
    let alternative = editor.plan_scene_object_creation_in(
        PaletteProjection::Organization,
        T::Bone,
        "Other parent".into(),
        std::slice::from_ref(&part),
    )?;
    let alternative = editor
        .execute_scene_object_creation(document, &alternative)?
        .suggested_selection[0]
        .clone();
    let source = editor
        .document()
        .unwrap()
        .skeletal_document()
        .bone(&alternative.id)
        .unwrap()
        .clone();
    let expected_revision = editor.document().unwrap().model_generation();
    editor.execute(EditorCommand::SetBoneSetup {
        bone: zipzi_core::skeleton::Bone {
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            setup: BoneLocal {
                x: 8.,
                y: -7.,
                scale_x: -1.2,
                scale_y: 1.5,
                rotation: 37.,
                shear_x: 13.,
                ..Default::default()
            },
            ..source
        },
        expected_revision,
    })?;

    let before = editor.preview_for(binding)?.scene.runtime_frame;
    let before_model = editor.document().unwrap().skeletal_document();
    let plan = editor
        .document()
        .unwrap()
        .plan_bone_reparent(forearm.clone(), Some(alternative.clone()))?;
    assert_eq!(plan.outcome.prior, Some(arm.clone()));
    assert!(plan.outcome.affected.contains(&wrist));
    assert!(plan.outcome.affected.contains(&warp));
    assert!(plan.outcome.affected.contains(&mesh));
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&forearm.id)
            .unwrap()
            .parent_id,
        zipzi_core::SpaceParentId::bone(arm.id)
    );
    assert!(
        editor
            .document()
            .unwrap()
            .plan_bone_reparent(forearm.clone(), Some(wrist.clone()))
            .is_err()
    );
    editor.execute_bone_reparent(document, &plan)?;
    let after = editor.preview_for(binding)?.scene.runtime_frame;
    let after_model = editor.document().unwrap().skeletal_document();
    assert_eq!(
        after_model.bone(&forearm.id).unwrap().parent_id,
        zipzi_core::SpaceParentId::bone(alternative.id)
    );
    for (a, b) in before_model
        .prepared_rig()
        .unwrap()
        .unwrap()
        .setup_worlds()
        .iter()
        .zip(after_model.prepared_rig().unwrap().unwrap().setup_worlds())
    {
        for (u, v) in [
            (a.origin, b.origin),
            (a.x_axis, b.x_axis),
            (a.y_axis, b.y_axis),
        ] {
            assert!((u[0] - v[0]).hypot(u[1] - v[1]) < 1e-5);
        }
    }
    let before_mesh = before.drawables.iter().find(|d| d.id == mesh.id).unwrap();
    let after_mesh = after.drawables.iter().find(|d| d.id == mesh.id).unwrap();
    for (a, b) in before_mesh.positions.iter().zip(&after_mesh.positions) {
        assert!((a.x - b.x).hypot(a.y - b.y) < 0.0001);
    }
    let root = editor
        .document()
        .unwrap()
        .plan_bone_reparent(forearm.clone(), None)?;
    editor.execute_bone_reparent(document, &root)?;
    assert!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&forearm.id)
            .unwrap()
            .parent_id
            .is_none()
    );
    Ok(())
}

#[test]
fn canvas_chain_continues_at_the_displayed_tip_of_a_parameter_driven_parent() -> anyhow::Result<()>
{
    use zipzi_core::skeleton::BoneLocal;
    use zipzi_core::{BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack};
    use zipzi_editor_core::*;
    let mut doc = Document::new_blank()?;
    let root = create(&mut doc, T::Bone, &[])?;
    let root_length = doc.skeletal_document().bone(&root.id).unwrap().length;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        height: 400.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(binding, 1., None)?;
    editor.execute(EditorCommand::SelectObject(root.clone()))?;
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let session = editor.document().unwrap().runtime_session_id();
    support::publish_host(&host, client, session, "Drive the parent", |commands| {
        let parameter = uuid::Uuid::new_v4().to_string();
        commands.create_parameter(Parameter {
            id: parameter.clone(),
            minimum: 0.,
            maximum: 1.,
            default_value: 1.,
            ..Default::default()
        })?;
        let axis = BindingAxis::new(&parameter, vec![0., 1.]);
        commands.create_scene_binding(SceneBinding {
            id: uuid::Uuid::new_v4().to_string(),
            track: SceneTrack::Properties(zipzi_core::ShapeSamples::bone(
                root.id.clone(),
                false,
                &zipzi_core::skeleton::BoneChannel::ALL[..7],
                &[0., 90.].map(|rotation| BoneLocal {
                    rotation,
                    ..Default::default()
                }),
            )),
            axes: vec![axis],
        })
    })?;
    editor.sync_runtime()?;
    editor.set_bone_chain_tool(binding, true)?;
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    let tip = frame.transform.to_viewport(ModelPoint {
        x: 0.,
        y: root_length,
    });
    let target = ViewportPoint {
        x: tip.x + 30.,
        y: tip.y,
    };
    assert!(editor.present_frame(frame));
    let token = editor
        .begin_canvas_gesture(binding, tip, false, false, false)?
        .capture
        .unwrap();
    assert!(
        editor
            .update_canvas_gesture(token, CanvasInput::Up { point: target })?
            .model_changed
    );
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let overlay = editor.overlay_for_viewport(binding);
    let next = &overlay.bones[1];
    let near = |a: ViewportPoint, b: ViewportPoint| (a.x - b.x).hypot(a.y - b.y) < 0.001;
    assert!(near(next.origin, tip));
    assert!(near(next.tip, target));
    Ok(())
}

#[test]
fn create_bones_picks_meshes_draws_offset_siblings_and_restores_attachment_on_undo()
-> anyhow::Result<()> {
    use zipzi_editor_core::*;
    let (mut doc, _assets) = support::sample_document_with_parts()?;
    let mesh = doc.layers()[0].id.clone();
    let grouped_mesh = doc.layers()[1].id.clone();
    let original_part = doc
        .skeletal_document()
        .mesh(&grouped_mesh)
        .unwrap()
        .part_id
        .clone();
    assert!(!original_part.is_empty());
    doc.set_object_property(
        &ObjectRef::new(ObjectKind::Mesh, &mesh),
        "part_id",
        serde_json::json!(""),
    )?;
    doc.select_objects(Vec::new())?;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(binding, 1., None)?;
    editor.set_bone_chain_tool(binding, true)?;
    let stroke =
        |editor: &mut Editor, from: [f32; 2], to: [f32; 2], siblings, pick| -> anyhow::Result<()> {
            let binding = editor.primary_viewport_binding().unwrap();
            let frame = editor.preview_for(binding)?.canvas.unwrap();
            let at = |[x, y]: [f32; 2]| frame.transform.to_viewport(ModelPoint { x, y });
            let start = at(from);
            let point = at(to);
            assert!(editor.present_frame(frame));
            let token = editor
                .begin_canvas_gesture(binding, start, siblings, false, pick)?
                .capture
                .unwrap();
            editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
            Ok(())
        };
    let selection = |editor: &Editor| {
        editor
            .document()
            .unwrap()
            .context()
            .selection
            .clone()
            .unwrap()
    };
    let history = editor.document().unwrap().history_lengths().0;
    // Toggle the frontmost mesh twice, then box-select both meshes across their Part boundaries.
    stroke(&mut editor, [128., 128.], [128., 128.], false, true)?;
    assert!(!editor.overlay().accent_lines.is_empty());
    stroke(&mut editor, [128., 128.], [128., 128.], false, true)?;
    assert!(editor.overlay().accent_lines.is_empty());
    stroke(&mut editor, [0., 0.], [250., 250.], false, true)?;
    let first_mesh = editor
        .displayed_modeling_frame(binding)
        .unwrap()
        .geometry
        .meshes[0]
        .id
        .clone();
    editor.end_editing(binding.document, EditingLifecycle::WindowDeactivated)?;
    let rebound = editor.primary_viewport_binding().unwrap();
    assert!(!editor.bone_chain_active_for(binding));
    assert!(editor.bone_chain_active_for(rebound));
    let binding = rebound;
    stroke(&mut editor, [30., 20.], [30., 70.], false, false)?;
    let root = selection(&editor);
    let model = editor.document().unwrap().skeletal_document();
    assert_eq!(
        model.bone(&root.id).unwrap().name,
        model.mesh(&first_mesh).unwrap().name
    );
    assert_eq!(model.scene_deformer_parent(&mesh), Some(root.id.as_str()));
    assert_eq!(
        model.scene_deformer_parent(&grouped_mesh),
        Some(root.id.as_str())
    );
    assert!(model.mesh(&mesh).unwrap().part_id.is_empty());
    assert_eq!(model.mesh(&grouped_mesh).unwrap().part_id, original_part);
    assert_eq!(editor.document().unwrap().history_lengths().0, history + 1);
    // A short offset is hidden at this zoom. Preview an offset child, then cancel it.
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    let at = |x, y| frame.transform.to_viewport(ModelPoint { x, y });
    let parent_tip = at(30., 70.);
    let near_tip = at(32., 70.);
    let child_origin = at(50., 60.);
    assert!(editor.present_frame(frame));
    for (start, expected) in [
        (parent_tip, vec![]),
        (near_tip, vec![]),
        (child_origin, vec![(child_origin, parent_tip)]),
    ] {
        let token = editor
            .begin_canvas_gesture(binding, start, false, false, false)?
            .capture
            .unwrap();
        assert_eq!(editor.overlay().bone_parent_links, expected);
        editor.cancel_viewport_interaction(token);
    }
    // Offset child, then another child of the same parent via Shift.
    stroke(&mut editor, [50., 60.], [57., 81.], true, false)?;
    assert_eq!(selection(&editor), root);
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    assert_eq!(
        editor.overlay().bone_parent_links,
        vec![(child_origin, parent_tip)]
    );
    stroke(&mut editor, [10., 60.], [10., 60.], false, false)?;
    let model = editor.document().unwrap().skeletal_document();
    let bones = &model.rig().unwrap().bones;
    assert_eq!(bones.len(), 3);
    assert_eq!(bones[1].parent_bone(), Some(root.id.as_str()));
    assert_eq!(bones[2].parent_bone(), Some(root.id.as_str()));
    assert_eq!(bones[2].length, 0.);
    let worlds = model.prepared_rig().unwrap().unwrap().setup_worlds();
    assert!((worlds[1].origin[0] - 50.).abs() < 1e-4 && (worlds[1].origin[1] - 60.).abs() < 1e-4);
    let frame = editor.preview_for(binding)?.canvas.unwrap();
    let point = frame.transform.to_viewport(ModelPoint { x: 100., y: 20. });
    assert!(editor.present_frame(frame));
    let interrupted = editor
        .begin_canvas_gesture(binding, point, false, false, false)?
        .capture
        .unwrap();
    editor.execute(EditorCommand::Undo)?;
    assert!(!editor.viewport_interaction_valid(interrupted));
    assert!(editor.bone_chain_active_for(binding));
    assert_eq!(selection(&editor), root);
    stroke(&mut editor, [10., 60.], [10., 60.], false, false)?;
    let replacement = selection(&editor);
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&replacement.id)
            .unwrap()
            .parent_bone(),
        Some(root.id.as_str())
    );
    stroke(&mut editor, [30., 45.], [30., 45.], false, false)?;
    assert_eq!(selection(&editor), root);
    assert_eq!(editor.document().unwrap().history_lengths().0, history + 3);
    editor.set_bone_chain_tool(binding, false)?;
    assert!(editor.overlay().bone_parent_links.is_empty());
    for _ in 0..3 {
        editor.execute(EditorCommand::Undo)?;
    }
    let model = editor.document().unwrap().skeletal_document();
    assert!(model.bone_order().is_empty());
    assert_eq!(model.scene_deformer_parent(&mesh), Some(""));
    assert_eq!(model.scene_deformer_parent(&grouped_mesh), Some(""));
    Ok(())
}

#[test]
fn parameter_relations_include_standalone_channels_without_ordinary_bindings() -> anyhow::Result<()>
{
    use zipzi_core::{
        document::MeshAppearanceChannel,
        function::{PropertyKey as P, StepTarget},
        skeleton::SlotColorChannel,
    };
    use zipzi_editor_core::{EditorCommand, ParameterDraft, TimelineChannelId};
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let bone = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&bone))?;
    let mesh = create(&mut doc, T::Mesh, std::slice::from_ref(&slot))?;
    let rotation = create(&mut doc, T::Bone, &[])?;
    let warp = create(&mut doc, T::Warp, &[])?;
    let p = doc.create_parameter(ParameterDraft {
        runtime_id: "Driver".into(),
        ..Default::default()
    })?;
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &p)?;
    for (object, property) in [
        (
            &slot,
            P::SlotColor {
                slot: slot.id.clone(),
                channel: SlotColorChannel::Alpha,
            },
        ),
        (
            &slot,
            P::Selection {
                member: StepTarget::SlotOrder {
                    slot: slot.id.clone(),
                },
            },
        ),
        (
            &slot,
            P::Selection {
                member: StepTarget::Attachment {
                    slot: slot.id.clone(),
                },
            },
        ),
        (
            &part,
            P::PartOrder {
                part: part.id.clone(),
            },
        ),
        (
            &warp,
            P::WarpAppearance {
                deformer: warp.id.clone(),
                channel: MeshAppearanceChannel::Opacity,
            },
        ),
        (
            &rotation,
            P::Bone {
                bone: rotation.id.clone(),
                channel: zipzi_core::skeleton::BoneChannel::ShearX,
            },
        ),
        (
            &rotation,
            P::Bone {
                bone: rotation.id.clone(),
                channel: zipzi_core::skeleton::BoneChannel::Rotation,
            },
        ),
    ] {
        let axis = editor.document().unwrap().parameter_timeline().unwrap();
        let channel = TimelineChannelId::Property(property);
        editor.add_parameter_property(id, axis.source(), &channel)?;
        let doc = editor.document().unwrap();
        let marks = doc.parameter_visuals_for_targets(std::slice::from_ref(object));
        assert!(
            marks[&p].directly_related && marks[&p].matches_filter(),
            "{channel:?}"
        );
        assert_eq!(marks[&p].keys.iter().filter(|k| k.selected).count(), 1);
        if object == &slot {
            let child = doc.parameter_visuals_for_targets(std::slice::from_ref(&mesh));
            assert_eq!(child[&p].indirect_source.as_ref(), Some(&slot));
            assert!(!child[&p].directly_related && child[&p].matches_filter());
            assert!(!child[&p].keys[0].selected);
        }
        editor.execute(EditorCommand::Undo)?;
        let after = editor
            .document()
            .unwrap()
            .parameter_visuals_for_targets(std::slice::from_ref(object));
        assert!(!after[&p].matches_filter());
        assert!(after[&p].keys.is_empty());
    }
    Ok(())
}

#[test]
fn surface_and_motion_space_properties_round_trip_and_undo() -> anyhow::Result<()> {
    use serde_json::json;
    use zipzi_editor_core::property::bone::{ANCHOR_X, MOTION_SPACE, ORIENT, SURFACE};
    let (mut doc, _assets) = support::rectangle_document(true)?;
    let root = create(&mut doc, T::Bone, &[])?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let warp = create(&mut doc, T::Warp, &[])?;
    doc.set_object_property(&root, SURFACE.path, json!(warp.id))?;
    doc.set_object_property(&root, ANCHOR_X.path, json!(0.25))?;
    doc.set_object_property(&root, ORIENT.path, json!(true))?;
    doc.set_object_property(&child, MOTION_SPACE.path, json!(true))?;
    doc.undo()?;
    assert!(
        doc.skeletal_document()
            .bone(&child.id)
            .unwrap()
            .motion_space
            .is_none()
    );
    doc.redo()?;
    let directory = tempfile::tempdir()?;
    let saved = doc.save(&directory.path().join("anchored.zipzi"))?;
    let reopened = Document::open(&saved.path)?.skeletal_document();
    let anchor = reopened
        .bone(&root.id)
        .unwrap()
        .surface_anchor
        .as_ref()
        .unwrap();
    assert_eq!(anchor.source.as_str(), warp.id);
    assert_eq!(anchor.point, [0.25, 0.5]);
    assert!(anchor.orient);
    assert!(reopened.bone(&child.id).unwrap().motion_space.is_some());
    Ok(())
}

#[test]
fn bone_transform_nudges_use_one_baseline_and_only_the_primary_bone() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        CommandId::*, CommandSource, EditorCommand, NudgeDirection::*, ViewportMetrics,
    };
    let mut doc = Document::new_blank()?;
    let other = create(&mut doc, T::Bone, &[])?;
    let object = create(&mut doc, T::Bone, &[])?;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let view = editor.primary_viewport_binding().unwrap();
    editor.execute(EditorCommand::SelectObjects(vec![
        other.clone(),
        object.clone(),
    ]))?;
    let present = |editor: &mut zipzi_editor_core::Editor| -> anyhow::Result<()> {
        let frame = editor.preview_for(view)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        Ok(())
    };
    let setup = |editor: &zipzi_editor_core::Editor, object: &ObjectRef| {
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&object.id)
            .unwrap()
            .setup
    };
    let original = setup(&editor, &object);
    let peer = setup(&editor, &other);
    for (id, direction, field, change) in [
        (BoneTranslate, Right, 0, 1.),
        (BoneTranslate, Down, 1, -1.),
        (BoneRotate, Left, 2, 1.),
        (BoneRotate, Down, 2, -1.),
        (BoneScale, Left, 3, -0.01),
        (BoneScale, Up, 4, 0.01),
        (BoneShear, Right, 5, 1.),
        (BoneShear, Down, 6, -1.),
    ] {
        present(&mut editor)?;
        let before = editor.document().unwrap().history_lengths();
        let cmd = editor.command_for_viewport(id, view, CommandSource::Shortcut);
        editor.dispatch(cmd)?;
        assert!(editor.command_state(cmd).checked);
        assert_eq!(
            editor.workspace_selection(),
            &[other.clone(), object.clone()]
        );
        assert!(!editor.command_available(editor.command_for_viewport(
            BoneKeyTransform,
            view,
            CommandSource::Shortcut
        )));
        let mut nudge = editor.begin_bone_nudge(view, direction, 1.)?;
        assert!(!editor.command_available(cmd));
        nudge.advance(&mut editor, 0.1)?;
        nudge.advance(&mut editor, 10.)?;
        assert_eq!(editor.document().unwrap().history_lengths(), before);
        nudge.finish(&mut editor)?;
        let after = setup(&editor, &object);
        let values = [
            after.x as f32,
            after.y as f32,
            after.rotation,
            after.scale_x,
            after.scale_y,
            after.shear_x,
            after.shear_y,
        ];
        let mut expected = [
            original.x as f32,
            original.y as f32,
            original.rotation,
            original.scale_x,
            original.scale_y,
            original.shear_x,
            original.shear_y,
        ];
        expected[field] += 11.1 * change;
        assert!(
            values
                .iter()
                .zip(expected)
                .all(|(a, b)| (a - b).abs() < 0.00001),
            "{id:?}: {values:?}, expected {expected:?}"
        );
        assert_eq!(setup(&editor, &other), peer);
        assert_eq!(editor.document().unwrap().history_lengths().0, before.0 + 1);
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(setup(&editor, &object), original);
    }
    present(&mut editor)?;
    let held = editor.begin_bone_nudge(view, Up, 1.)?;
    editor.cancel_viewport_interaction(editor.current_viewport_interaction().unwrap());
    assert!(held.finish(&mut editor).is_err());
    assert_eq!(setup(&editor, &object), original);
    editor.dispatch(editor.command_for_viewport(CancelGesture, view, CommandSource::Shortcut))?;
    assert!(editor.bone_transform(view).is_none());
    assert_eq!(editor.workspace_selection().last(), Some(&object));
    Ok(())
}

#[test]
fn bone_transform_body_empty_space_modifiers_and_precise_grips() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        CanvasInput, CommandId::*, CommandSource, EditorCommand, ShortcutPreset, ViewportMetrics,
        ViewportPoint,
    };
    let mut doc = Document::new_blank()?;
    let bone = create(&mut doc, T::Bone, &[])?;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let view = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(view, 1., None)?;
    editor.execute(EditorCommand::SelectObject(bone.clone()))?;
    let present = |editor: &mut zipzi_editor_core::Editor| -> anyhow::Result<_> {
        let frame = editor.preview_for(view)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        Ok(editor.overlay_for_viewport(view))
    };
    let overlay = present(&mut editor)?;
    let origin = overlay.bones[0].origin;
    let at = |dx, dy| ViewportPoint {
        x: origin.x + dx,
        y: origin.y + dy,
    };
    let setup = |editor: &zipzi_editor_core::Editor| {
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&bone.id)
            .unwrap()
            .setup
    };
    let history = editor.document().unwrap().history_lengths().0;
    for (mode, press, dx, dy, shift) in [
        (BoneTranslate, at(60., 0.), 12., 6., true),
        (BoneRotate, at(0., -100.), -52., 15., true),
        (BoneScale, at(0., -100.), 1., 7., false),
        (BoneRotate, origin, 4., 5., false),
        (BoneShear, at(60., 0.), -6., 24., false),
    ] {
        let cmd = editor.command_for_viewport(mode, view, CommandSource::Shortcut);
        editor.dispatch(cmd)?;
        let overlay = present(&mut editor)?;
        assert_eq!(overlay.bone_ring.is_none(), mode == BoneShear);
        if mode == BoneRotate {
            editor.shortcut_preset = ShortcutPreset::Live2D;
        }
        let token = editor
            .begin_canvas_gesture(view, press, shift, false, false)?
            .capture
            .unwrap();
        let point = ViewportPoint {
            x: press.x + dx,
            y: press.y + dy,
        };
        editor.update_canvas_gesture_with_modifiers(
            token,
            CanvasInput::Move {
                point,
                left_down: true,
            },
            shift,
            false,
        )?;
        let _ = present(&mut editor)?;
        let point = if mode == BoneScale {
            at(22., -93.)
        } else {
            point
        };
        editor.update_canvas_gesture_with_modifiers(
            token,
            CanvasInput::Up { point },
            shift,
            false,
        )?;
        assert!(editor.command_state(cmd).checked);
        let value = setup(&editor);
        match mode {
            BoneTranslate => assert_eq!((value.x, value.y, value.rotation), (12., 0., 0.)),
            BoneRotate if press == origin => {
                assert_eq!((value.x, value.y, value.rotation), (4., -5., 0.))
            }
            BoneRotate => assert_eq!(value.rotation, 45.),
            BoneScale => assert_eq!((value.scale_x, value.scale_y), (1., 0.5)),
            BoneShear => {
                assert_eq!(editor.document().unwrap().history_lengths().0, history);
                continue;
            }
            _ => unreachable!(),
        }
        assert_eq!(editor.document().unwrap().history_lengths().0, history + 1);
        editor.execute(EditorCommand::Undo)?;
    }
    let empty = at(-130., -70.);
    present(&mut editor)?;
    let token = editor
        .begin_canvas_gesture(view, empty, false, false, false)?
        .capture
        .unwrap();
    editor.update_canvas_gesture(token, CanvasInput::Up { point: empty })?;
    assert!(editor.workspace_selection().is_empty());
    Ok(())
}

#[test]
fn bone_authoring_shortcuts_validate_selection_scope_and_setup_at_dispatch() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        Command, CommandEffect, CommandId::*, CommandSource, CommandTarget, EditorCommand,
        PaletteProjection,
    };
    let mut doc = Document::new_blank()?;
    let parent = create(&mut doc, T::Bone, &[])?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&parent))?;
    let sibling = create(&mut doc, T::Bone, std::slice::from_ref(&parent))?;
    let mut editor = support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let viewport = editor.primary_viewport_binding().unwrap();
    let tree = |id, projection| Command {
        id,
        source: CommandSource::Shortcut,
        target: CommandTarget::Hierarchy {
            document,
            projection,
        },
    };
    let ik = tree(StartIk, PaletteProjection::Skeleton);
    let reparent = tree(SetBoneParent, PaletteProjection::Skeleton);
    editor.execute(EditorCommand::SelectObject(child.clone()))?;
    let history = editor.document().unwrap().history_lengths();
    for id in [StartIk, SetBoneParent] {
        assert!(!editor.command_available(editor.command(id)));
        assert!(!editor.command_available(tree(id, PaletteProjection::Deformation)));
        assert!(!editor.command_available(tree(id, PaletteProjection::Organization)));
        for cmd in [
            tree(id, PaletteProjection::Skeleton),
            editor.command_for_viewport(id, viewport, CommandSource::Shortcut),
        ] {
            assert!(matches!(editor.dispatch(cmd)?, CommandEffect::Host(_)));
        }
    }
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    editor.execute(EditorCommand::SelectObjects(vec![
        child.clone(),
        parent.clone(),
    ]))?;
    assert!(editor.command_available(ik));
    assert!(!editor.command_available(reparent));
    for invalid in [
        vec![child.clone(), sibling.clone()],
        vec![parent, child.clone(), sibling],
        vec![],
    ] {
        editor.execute(EditorCommand::SelectObjects(invalid))?;
        assert!(!editor.command_available(ik));
        assert!(!editor.command_available(reparent));
    }
    editor.execute(EditorCommand::SelectObject(child.clone()))?;
    editor.execute(EditorCommand::SetObjectsLocked {
        objects: vec![child],
        locked: true,
    })?;
    for command in [ik, reparent] {
        assert!(!editor.command_available(command));
        assert!(editor.dispatch(command).is_err());
    }
    editor.execute(EditorCommand::Undo)?;
    editor.resume_function(document)?;
    for command in [ik, reparent] {
        assert!(!editor.command_available(command));
    }
    Ok(())
}

#[test]
fn warp_pivot_invalid_move_holds_the_candidate_and_resumes_or_cancels_without_extra_history()
-> anyhow::Result<()> {
    use zipzi_editor_core::{
        CanvasInput, EditorCommand, ViewportInteractionKind, ViewportMetrics, ViewportPoint,
    };
    let mut doc = Document::new_blank()?;
    let warp = create(&mut doc, T::Warp, &[])?;
    let bone = create(&mut doc, T::Bone, std::slice::from_ref(&warp))?;
    let mut editor = support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    });
    let view = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(view, 0.5, None)?;
    editor.execute(EditorCommand::SelectObject(bone.clone()))?;
    let history = editor.document().unwrap().history_lengths();
    let present = |editor: &mut zipzi_editor_core::Editor| -> anyhow::Result<_> {
        let frame = editor.preview_for(view)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        Ok(editor.overlay_for_viewport(view))
    };
    let start = present(&mut editor)?.bones[0].origin;
    let first = ViewportPoint {
        x: start.x + 14.,
        y: start.y - 7.,
    };
    let next = ViewportPoint {
        x: start.x + 17.,
        y: start.y - 11.,
    };
    // A finite off-canvas pointer whose inverse exceeds the document's
    // coordinate range. It must never replace the last valid candidate.
    let invalid = ViewportPoint {
        x: f32::MAX,
        y: start.y,
    };
    let slide = |point| CanvasInput::Move {
        point,
        left_down: true,
    };
    for cancel in [true, false] {
        let token = editor
            .begin_canvas_gesture(view, start, false, false, false)?
            .capture
            .unwrap();
        assert_eq!(token.kind, ViewportInteractionKind::Pose);
        editor.update_canvas_gesture(token, slide(first))?;
        let a = present(&mut editor)?;
        assert!((a.bones[0].origin.x - first.x).abs() < 0.001);
        let preview = editor
            .document()
            .unwrap()
            .skeletal_document()
            .bone(&bone.id)
            .unwrap()
            .setup;
        for _ in 0..2 {
            assert_eq!(
                editor.update_canvas_gesture(token, slide(invalid))?.capture,
                Some(token)
            );
            let blocked = editor.overlay_for_viewport(view);
            assert!(blocked.feedback.pivot_inverse_blocked);
            assert_eq!(blocked.bones[0].origin, a.bones[0].origin);
            assert_eq!(
                editor
                    .document()
                    .unwrap()
                    .skeletal_document()
                    .bone(&bone.id)
                    .unwrap()
                    .setup,
                preview
            );
            assert_eq!(editor.document().unwrap().history_lengths(), history);
        }
        if cancel {
            assert!(
                editor
                    .update_canvas_gesture(token, CanvasInput::Up { point: invalid })
                    .is_err()
            );
            assert_eq!(editor.document().unwrap().history_lengths(), history);
            assert_eq!(present(&mut editor)?.bones[0].origin, start);
        } else {
            editor.update_canvas_gesture(token, slide(next))?;
            let b = present(&mut editor)?;
            assert!(!b.feedback.pivot_inverse_blocked);
            assert!((b.bones[0].origin.x - next.x).abs() < 0.001);
            editor.update_canvas_gesture(token, CanvasInput::Up { point: next })?;
            assert_eq!(
                editor.document().unwrap().history_lengths().0,
                history.0 + 1
            );
            editor.execute(EditorCommand::Undo)?;
            assert_eq!(present(&mut editor)?.bones[0].origin, start);
        }
        assert!(editor.current_viewport_interaction().is_none());
    }
    Ok(())
}

#[test]
fn solver_actions_and_tree_follow_the_nearest_warp_for_the_entire_branch() -> anyhow::Result<()> {
    use zipzi_editor_core::{
        Command, CommandId, CommandSource, CommandTarget, EditorCommand, PaletteProjection,
        property::bone::MOTION_SPACE,
    };
    let mut doc = Document::new_blank()?;
    let warp = create(&mut doc, T::Warp, &[])?;
    let parent = create(&mut doc, T::Bone, std::slice::from_ref(&warp))?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&parent))?;
    let before = doc.history_lengths();
    assert!(
        doc.set_object_property(&child, MOTION_SPACE.path, true.into())
            .is_err()
    );
    assert!(
        doc.plan_scene_object_creation_in(
            PaletteProjection::Skeleton,
            T::Slot,
            "Slot".into(),
            std::slice::from_ref(&child)
        )
        .is_err()
    );
    assert_eq!(doc.history_lengths(), before);
    let mut editor = support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let check = |editor: &mut zipzi_editor_core::Editor, eligible: bool| -> anyhow::Result<()> {
        let ik = Command {
            id: CommandId::StartIk,
            source: CommandSource::Shortcut,
            target: CommandTarget::Hierarchy {
                document,
                projection: PaletteProjection::Skeleton,
            },
        };
        for bone in [&parent, &child] {
            editor.execute(EditorCommand::SelectObject(bone.clone()))?;
            assert_eq!(editor.command_available(ik), eligible);
            let doc = editor.document().unwrap();
            let state = doc.skeletal_document();
            let info = state.bone_capabilities(&bone.id)?;
            assert_eq!(info.solver, eligible);
            assert_eq!(info.skinning, eligible);
            assert_eq!(info.nearest_warp.as_ref(), (!eligible).then_some(&warp.id));
            let label = (!eligible).then(|| state.transform(&warp.id).unwrap().name.clone());
            for tree in [doc.bone_tree(), doc.deformer_tree(), doc.part_tree()] {
                assert_eq!(node(&tree, &bone.id).unwrap().restricting_warp, label);
            }
        }
        Ok(())
    };
    check(&mut editor, false)?;
    let plan = editor
        .document()
        .unwrap()
        .plan_bone_reparent(parent.clone(), None)?;
    editor.execute_bone_reparent(document, &plan)?;
    check(&mut editor, true)?;
    assert!(
        editor
            .document()
            .unwrap()
            .plan_scene_object_creation_in(
                PaletteProjection::Skeleton,
                T::Slot,
                "Slot".into(),
                std::slice::from_ref(&child)
            )
            .is_ok()
    );
    editor.execute(EditorCommand::Undo)?;
    check(&mut editor, false)?;
    editor.execute(EditorCommand::Redo)?;
    check(&mut editor, true)?;
    Ok(())
}

#[test]
fn slot_on_a_grandchild_removes_all_warp_destinations_for_the_branch() -> anyhow::Result<()> {
    use zipzi_editor_core::PaletteProjection;
    let mut doc = Document::new_blank()?;
    let warp = create(&mut doc, T::Warp, &[])?;
    let delayed = create(&mut doc, T::Bone, std::slice::from_ref(&warp))?;
    let root = create(&mut doc, T::Bone, &[])?;
    let child = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let leaf = create(&mut doc, T::Bone, std::slice::from_ref(&child))?;
    let choices = |doc: &Document| -> anyhow::Result<Vec<_>> {
        Ok(doc
            .bone_parent_destinations(&root)?
            .into_iter()
            .filter_map(|d| d.object)
            .collect())
    };
    let before = choices(&doc)?;
    assert!(before.contains(&warp) && before.contains(&delayed));
    let plan = doc.plan_scene_object_creation_in(
        PaletteProjection::Skeleton,
        T::Slot,
        "Leaf".into(),
        std::slice::from_ref(&leaf),
    )?;
    let slot = doc
        .execute_scene_object_creation(&plan)?
        .suggested_selection[0]
        .clone();
    let history = doc.history_lengths();
    let after = choices(&doc)?;
    for destination in [warp, delayed] {
        assert!(!after.contains(&destination));
        let err = doc
            .plan_bone_reparent(root.clone(), Some(destination.clone()))
            .err()
            .expect("slot requires early pose");
        let message = err.to_string();
        for id in [&slot.id, &leaf.id, &child.id, &root.id, &destination.id] {
            assert!(message.contains(id), "{id} missing in {message}");
        }
    }
    assert_eq!(doc.history_lengths(), history);
    Ok(())
}
