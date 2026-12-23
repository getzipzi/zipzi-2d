use crate::support;
use zipzi_editor_core::{
    Document, ObjectKind as K, ObjectRef, PaletteProjection as V, SceneObjectType as T,
};

fn object(kind: K, n: u128) -> ObjectRef {
    ObjectRef::new(kind, uuid::Uuid::from_u128(n).to_string())
}
fn parameters(d: &Document) -> Vec<String> {
    d.parameters().iter().map(|p| p.id.clone()).collect()
}
fn step(
    d: &mut Document,
    projection: V,
    objects: &[ObjectRef],
    down: bool,
) -> anyhow::Result<zipzi_editor_core::OperationResult> {
    let plan = d.plan_palette_steps(projection, objects, down)?;
    d.execute_palette_move(&plan)
}
fn create(d: &mut Document, kind: T, owner: &[ObjectRef]) -> anyhow::Result<ObjectRef> {
    let plan = d.plan_scene_object_creation(kind, "Object".into(), owner)?;
    Ok(d.execute_scene_object_creation(&plan)?.suggested_selection[0].clone())
}

#[test]
fn disjoint_blocks_move_one_neighbor_without_compacting_and_share_one_history_entry()
-> anyhow::Result<()> {
    for (down, expected) in [
        (false, [2, 3, 1, 4, 6, 5, 7]),
        (true, [1, 4, 2, 3, 5, 7, 6]),
    ] {
        let (mut d, _assets) = support::sample_document_with_parameters(7)?;
        let sources = [
            object(K::Parameter, 6),
            object(K::Parameter, 3),
            object(K::Parameter, 2),
        ];
        d.select_objects(sources.to_vec())?;
        let before = parameters(&d);
        assert!(
            step(&mut d, V::Parameters, &sources, down)?.receipt.kind
                != zipzi_sdk::PublicationKind::Unchanged
        );
        assert_eq!(
            parameters(&d),
            expected.map(|id| object(K::Parameter, id).id)
        );
        assert_eq!(d.context().selections, sources);
        assert_eq!(d.context().inspected.as_ref(), sources.last());
        assert_eq!(d.history_lengths(), (1, 0));
        d.undo()?;
        assert_eq!(parameters(&d), before);
        d.redo()?;
        assert_eq!(
            parameters(&d),
            expected.map(|id| object(K::Parameter, id).id)
        );
        let directory = tempfile::tempdir()?;
        let saved = d.save(&directory.path().join("step.zipzi"))?;
        assert_eq!(parameters(&Document::open(&saved.path)?), parameters(&d));
    }
    Ok(())
}

#[test]
fn boundary_blocks_stay_in_place_and_all_selected_noop_preserves_redo() -> anyhow::Result<()> {
    let (mut d, _assets) = support::sample_document_with_parameters(7)?;
    let sources: Vec<_> = [1, 2, 5, 7].map(|id| object(K::Parameter, id)).into();
    step(&mut d, V::Parameters, &sources, false)?;
    assert_eq!(
        parameters(&d),
        [1, 2, 3, 5, 4, 7, 6].map(|id| object(K::Parameter, id).id)
    );
    d.undo()?;
    let all: Vec<_> = (1..=7).map(|id| object(K::Parameter, id)).collect();
    for down in [false, true] {
        let plan = d.plan_palette_steps(V::Parameters, &all, down)?;
        assert!(plan.is_noop());
        assert!(
            d.execute_palette_move(&plan)?.receipt.kind == zipzi_sdk::PublicationKind::Unchanged
        );
        assert_eq!(d.history_lengths(), (0, 1));
    }
    Ok(())
}

#[test]
fn native_closure_absorbs_selected_descendants_before_stepping_a_part() -> anyhow::Result<()> {
    let (mut d, _assets) = support::sample_document_with_parts()?;
    let before_children = d.part_tree()[0].children.clone();
    let nested_mesh = before_children[0].children[0].reference().unwrap();
    let sources = [nested_mesh, object(K::Part, 103), object(K::Part, 101)];
    d.select_objects(sources.to_vec())?;
    step(&mut d, V::Organization, &sources, true)?;
    let tree = d.part_tree();
    assert_eq!(tree[0].id, object(K::Part, 102).id);
    assert_eq!(tree[1].children, before_children);
    assert_eq!(d.context().selections, sources);
    assert_eq!(d.history_lengths(), (1, 0));
    Ok(())
}

#[test]
fn collection_steps_are_independent_and_locked_boundary_member_rejects_the_whole_batch()
-> anyhow::Result<()> {
    let (mut d, _assets) = support::sample_document_with_parts()?;
    let body = object(K::Part, 102);
    let a = create(&mut d, T::Mesh, std::slice::from_ref(&body))?;
    let b = create(&mut d, T::Mesh, std::slice::from_ref(&body))?;
    let face_mesh = d.part_tree()[0].children[1].reference().unwrap();
    let sources = [face_mesh.clone(), b.clone()];
    step(&mut d, V::Organization, &sources, false)?;
    assert_eq!(d.part_tree()[0].children[0].id, face_mesh.id);
    assert_eq!(
        d.part_tree()[1]
            .children
            .iter()
            .map(|n| &n.id)
            .collect::<Vec<_>>(),
        [&b.id, &a.id]
    );
    assert_eq!(d.history_lengths(), (3, 0));
    d.undo()?;
    let face = object(K::Part, 101);
    d.set_objects_locked(std::slice::from_ref(&face), true)?;
    let before = d.part_tree();
    let history = d.history_lengths();
    let error = d
        .plan_palette_steps(V::Organization, &[face, b], false)
        .unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<zipzi_editor_core::PaletteMovePlanningError>()
            .unwrap()
            .code(),
        "OBJECT_LOCKED"
    );
    assert_eq!(d.part_tree(), before);
    assert_eq!(d.history_lengths(), history);
    Ok(())
}

#[test]
fn root_parts_and_unowned_objects_keep_their_distinct_display_buckets() -> anyhow::Result<()> {
    let mut d = Document::new_blank()?;
    let a = create(&mut d, T::Part, &[])?;
    let b = create(&mut d, T::Part, &[])?;
    let m = create(&mut d, T::Mesh, &[])?;
    let n = create(&mut d, T::Mesh, &[])?;
    step(&mut d, V::Organization, &[b.clone(), n.clone()], false)?;
    let tree = d.part_tree();
    assert_eq!([&tree[0].id, &tree[1].id], [&b.id, &a.id]);
    let unowned = tree.iter().find(|n| n.id == "unowned").unwrap();
    assert_eq!(
        unowned.children.iter().map(|n| &n.id).collect::<Vec<_>>(),
        [&n.id, &m.id]
    );
    assert_eq!(d.history_lengths(), (5, 0));
    Ok(())
}

#[test]
fn deformation_siblings_step_without_changing_parents_and_mixed_parents_are_rejected()
-> anyhow::Result<()> {
    let mut d = Document::new_blank()?;
    let a = create(&mut d, T::Warp, &[])?;
    let b = create(&mut d, T::Rotation, &[])?;
    let m = create(&mut d, T::Mesh, &[])?;
    let n = create(&mut d, T::Mesh, &[])?;
    step(&mut d, V::Deformation, &[b.clone(), n.clone()], false)?;
    let tree = d.deformer_tree();
    assert_eq!([&tree[0].id, &tree[1].id], [&b.id, &a.id]);
    assert_eq!(
        tree.last()
            .unwrap()
            .children
            .iter()
            .map(|n| &n.id)
            .collect::<Vec<_>>(),
        [&n.id, &m.id]
    );
    let child = uuid::Uuid::new_v4().to_string();
    let plan = d.plan_scene_authoring(zipzi_sdk::SceneEdit::Create {
        id: child.clone(),
        name: "Child".into(),
        object: zipzi_sdk::SceneCreate::Rotation { origin: None },
        part_id: None,
        parent_id: Some(a.id.clone()),
        before: None,
        deformation_before: None,
    })?;
    d.execute_scene_authoring(&plan)?;
    let history = d.history_lengths();
    let error = d
        .plan_palette_steps(
            V::Deformation,
            &[a, ObjectRef::new(K::Deformer, child)],
            false,
        )
        .unwrap_err();
    assert_eq!(
        error
            .downcast_ref::<zipzi_editor_core::PaletteMovePlanningError>()
            .unwrap()
            .code(),
        "PALETTE_DEFORMATION_SIBLINGS"
    );
    assert_eq!(d.history_lengths(), history);
    Ok(())
}

#[test]
fn stale_or_mistyped_step_plans_never_mutate_a_restored_document() -> anyhow::Result<()> {
    let (mut d, _assets) = support::sample_document_with_parameters(5)?;
    let sources = [object(K::Parameter, 2), object(K::Parameter, 4)];
    let plan = d.plan_palette_steps(V::Parameters, &sources, true)?;
    assert!(
        d.plan_palette_steps(V::Organization, &sources, true)
            .is_err()
    );
    assert!(
        d.plan_palette_steps(
            V::Parameters,
            &[sources[0].clone(), sources[0].clone()],
            true
        )
        .is_err()
    );
    step(&mut d, V::Parameters, &sources, false)?;
    d.undo()?;
    let before = parameters(&d);
    let history = d.history_lengths();
    assert!(d.execute_palette_move(&plan).is_err());
    assert_eq!(parameters(&d), before);
    assert_eq!(d.history_lengths(), history);
    Ok(())
}

#[test]
fn parameter_folders_and_parameter_collections_step_together_without_changing_memberships()
-> anyhow::Result<()> {
    let (mut d, _assets) = support::sample_document_with_parameter_groups()?;
    let sources = [
        object(K::Parameter, 4),
        object(K::ParameterGroup, 103),
        object(K::Parameter, 2),
    ];
    d.select_objects(sources.to_vec())?;
    step(&mut d, V::Parameters, &sources, false)?;
    let folders = d.palette_move_destinations(V::Parameters)?;
    assert_eq!(
        folders[1].object.as_ref(),
        Some(&object(K::ParameterGroup, 103))
    );
    let eyes: Vec<_> = d
        .parameters()
        .into_iter()
        .filter(|p| {
            d.parameter_draft(&p.id).unwrap().group_id == Some(object(K::ParameterGroup, 102).id)
        })
        .map(|p| p.id)
        .collect();
    assert_eq!(
        eyes,
        [object(K::Parameter, 4).id, object(K::Parameter, 3).id]
    );
    assert_eq!(
        d.parameter_draft(&object(K::Parameter, 2).id)?.group_id,
        Some(object(K::ParameterGroup, 103).id)
    );
    assert_eq!(d.context().selections, sources);
    assert_eq!(d.history_lengths(), (1, 0));
    d.undo()?;
    assert_eq!(
        d.palette_move_destinations(V::Parameters)?[1]
            .object
            .as_ref(),
        Some(&object(K::ParameterGroup, 101))
    );
    Ok(())
}

#[test]
fn cross_part_bone_parent_is_independent_of_organization() -> anyhow::Result<()> {
    use zipzi_editor_core::{PaletteMove, PalettePosition};
    let mut doc = Document::new_blank()?;
    let head = create(&mut doc, T::Part, &[])?;
    let hair = create(&mut doc, T::Part, &[])?;
    let master = create(&mut doc, T::Bone, std::slice::from_ref(&head))?;
    let strand = create(&mut doc, T::Bone, std::slice::from_ref(&hair))?;
    let offers = |doc: &Document, child: &ObjectRef, parent: &ObjectRef| {
        doc.bone_parent_destinations(child)
            .unwrap()
            .iter()
            .any(|d| d.object.as_ref() == Some(parent))
    };
    assert!(offers(&doc, &strand, &master));
    let plan = doc.plan_palette_move(PaletteMove {
        projection: V::Skeleton,
        sources: vec![strand.clone()],
        target: Some(master.clone()),
        position: PalettePosition::Inside,
    })?;
    doc.execute_palette_move(&plan)?;
    let check = |doc: &Document| {
        let model = doc.skeletal_document();
        let record = model.bone_record(&strand.id).unwrap();
        assert_eq!(record.bone.parent_id.as_ref(), Some(&master.id));
        assert_eq!(record.part_id.as_str(), hair.id);
        assert!(!offers(doc, &master, &strand));
    };
    check(&doc);
    assert!(
        doc.plan_bone_reparent(master.clone(), Some(strand.clone()))
            .is_err()
    );
    doc.undo()?;
    assert!(
        doc.skeletal_document()
            .bone(&strand.id)
            .unwrap()
            .parent_id
            .is_none()
    );
    doc.redo()?;
    check(&doc);
    let dir = tempfile::tempdir()?;
    let saved = doc.save(&dir.path().join("cross-part.zipzi"))?;
    check(&Document::open(&saved.path)?);
    Ok(())
}

#[test]
fn bone_tree_edges_reorder_actual_siblings_and_inside_changes_parent() -> anyhow::Result<()> {
    use zipzi_editor_core::{PaletteMove, PalettePosition as P};
    let mut doc = Document::new_blank()?;
    let part = create(&mut doc, T::Part, &[])?;
    let root = create(&mut doc, T::Bone, std::slice::from_ref(&part))?;
    let a = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let b = create(&mut doc, T::Bone, std::slice::from_ref(&root))?;
    let slot = create(&mut doc, T::Slot, std::slice::from_ref(&root))?;
    let children = |doc: &Document| {
        doc.bone_tree()
            .into_iter()
            .find(|n| n.id == root.id)
            .unwrap()
            .children
            .into_iter()
            .map(|n| n.id)
            .collect::<Vec<_>>()
    };
    let original = children(&doc);
    let first = if original[1] == a.id { &a } else { &b };
    let last = if first == &a { &b } else { &a };
    let movement = |doc: &mut Document,
                    source: &ObjectRef,
                    target: &ObjectRef,
                    position|
     -> anyhow::Result<()> {
        let plan = doc.plan_palette_move(PaletteMove {
            projection: V::Skeleton,
            sources: vec![source.clone()],
            target: Some(target.clone()),
            position,
        })?;
        doc.execute_palette_move(&plan)?;
        Ok(())
    };
    movement(&mut doc, last, first, P::Before)?;
    assert_eq!(
        children(&doc),
        [slot.id.clone(), last.id.clone(), first.id.clone()]
    );
    movement(&mut doc, last, &slot, P::Before)?;
    assert_eq!(
        children(&doc),
        [last.id.clone(), slot.id.clone(), first.id.clone()]
    );
    step(&mut doc, V::Skeleton, std::slice::from_ref(&slot), false)?;
    assert_eq!(
        children(&doc),
        [slot.id.clone(), last.id.clone(), first.id.clone()]
    );
    let save_dir = tempfile::tempdir()?;
    let saved = doc.save(&save_dir.path().join("bone-order.zipzi"))?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(children(&reopened), children(&doc));
    assert_eq!(
        reopened.skeletal_document().slot_order(),
        doc.skeletal_document().slot_order()
    );
    movement(&mut doc, last, first, P::Inside)?;
    let roots = doc.bone_tree();
    let root_node = roots.iter().find(|n| n.id == root.id).unwrap();
    let first_node = root_node
        .children
        .iter()
        .find(|n| n.id == first.id)
        .unwrap();
    assert!(first_node.children.iter().any(|n| n.id == last.id));
    assert!(movement(&mut doc, first, last, P::Inside).is_err());
    doc.undo()?;
    let history = doc.history_lengths();
    let same_part = doc.plan_palette_move(PaletteMove {
        projection: V::Organization,
        sources: vec![last.clone()],
        target: Some(part.clone()),
        position: P::Inside,
    })?;
    assert!(same_part.is_noop());
    doc.execute_palette_move(&same_part)?;
    assert_eq!(doc.history_lengths(), history);
    assert_eq!(
        doc.skeletal_document()
            .bone(&last.id)
            .unwrap()
            .parent_id
            .as_ref(),
        Some(&root.id)
    );
    assert_eq!(
        children(&doc),
        [slot.id.clone(), last.id.clone(), first.id.clone()]
    );
    let other_part = create(&mut doc, T::Part, &[])?;
    let plan = doc.plan_palette_move(PaletteMove {
        projection: V::Organization,
        sources: vec![root.clone()],
        target: Some(other_part.clone()),
        position: P::Inside,
    })?;
    doc.execute_palette_move(&plan)?;
    let model = doc.skeletal_document();
    for bone in [&root, first, last] {
        assert_eq!(
            model.bone_record(&bone.id).unwrap().part_id.as_str(),
            other_part.id
        );
    }
    doc.undo()?;
    assert_eq!(
        doc.skeletal_document()
            .bone_record(&root.id)
            .unwrap()
            .part_id
            .as_str(),
        part.id
    );
    Ok(())
}
