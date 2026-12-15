#[path = "../../zipzi-project/tests/support/legacy_wire.rs"]
mod legacy_wire;
use crate::support::archive;
use zipzi_core::document::{OrganizationCollection, OrganizationDeletePolicy, OrganizationEdit};
use zipzi_core::{document::HierarchyOrder, Canvas, Part, Vec2};
use zipzi_sdk::AuthoringSession;

#[test]
fn palette_metadata_keeps_evaluation_revision_and_survives_checkpoint_and_erasure(
) -> Result<(), Box<dyn std::error::Error>> {
    let first = "00000000-0000-4000-8000-000000000001".to_owned();
    let second = "00000000-0000-4000-8000-000000000002".to_owned();
    let mut session = AuthoringSession::new(zipzi_sdk::Snapshot::new(
        zipzi_core::state::DocumentState::new(
            "00000000-0000-4000-8000-000000000003",
            Canvas::new(100., 100., Vec2::default(), 1.).into(),
        )?,
        Default::default(),
    )?);
    {
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                for id in [&first, &second] {
                    edit.create_part({
                        let mut value = Part {
                            id: id.clone(),
                            ..Default::default()
                        };
                        value.runtime_id = value.id.clone();
                        value
                    })?;
                }
                Ok(())
            })
            .and_then(|value| {
                let prepared = draft.prepare("Parts")?;
                session.publish(prepared).map(|receipt| (value, receipt))
            })
    }?;
    let evaluation = session.snapshot().content_id();
    let order = HierarchyOrder {
        organization: vec![second.clone(), first.clone()],
        ..Default::default()
    };
    {
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.edit_organization(OrganizationEdit::Move {
                    ids: vec![second.clone()],
                    destination: OrganizationCollection::PartMembers { part_id: None },
                    before: Some(first.clone()),
                })
            })
            .and_then(|value| {
                let prepared = draft.prepare("Sort")?;
                session.publish(prepared).map(|receipt| (value, receipt))
            })
    }?;
    assert_ne!(session.snapshot().content_id(), evaluation);
    session.undo(session.version())?;
    assert!(session.snapshot().document().hierarchy_order().is_empty());
    assert_eq!(session.snapshot().content_id(), evaluation);
    session.redo(session.version())?;
    assert_eq!(session.snapshot().document().hierarchy_order(), &order);
    let invalid = HierarchyOrder {
        organization: vec![first.clone(), first.clone()],
        ..Default::default()
    };
    assert!({
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.edit_organization(OrganizationEdit::Move {
                    ids: (invalid).organization,
                    destination: OrganizationCollection::PartMembers { part_id: None },
                    before: None,
                })
            })
            .and_then(|value| {
                let prepared = draft.prepare("Invalid")?;
                session.publish(prepared).map(|receipt| (value, receipt))
            })
    }
    .is_err());
    assert_eq!(session.snapshot().document().hierarchy_order(), &order);
    {
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.edit_organization(OrganizationEdit::Delete {
                    ids: vec![first.clone()],
                    policy: OrganizationDeletePolicy::Contents,
                })
            })
            .and_then(|value| {
                let prepared = draft.prepare("Erase")?;
                session.publish(prepared).map(|receipt| (value, receipt))
            })
    }?;
    assert_eq!(
        session.snapshot().document().hierarchy_order().organization,
        vec![second]
    );
    session.undo(session.version())?;
    assert_eq!(session.snapshot().document().hierarchy_order(), &order);
    Ok(())
}

#[test]
fn project_codec_preserves_partial_order_and_rejects_invalid_references(
) -> Result<(), Box<dyn std::error::Error>> {
    let id = "00000000-0000-4000-8000-000000000001";
    let mut session = AuthoringSession::new(zipzi_sdk::Snapshot::new(
        zipzi_core::state::DocumentState::new(
            "00000000-0000-4000-8000-000000000002",
            Canvas::new(100., 100., Vec2::default(), 1.).into(),
        )?,
        Default::default(),
    )?);
    {
        let mut draft = session.begin_draft();
        draft
            .batch(draft.source(), |edit| {
                edit.create_part({
                    let mut value = Part {
                        id: id.into(),
                        ..Default::default()
                    };
                    value.runtime_id = value.id.clone();
                    value
                })?;
                edit.edit_organization(OrganizationEdit::Move {
                    ids: (HierarchyOrder {
                        organization: vec![id.into()],
                        ..Default::default()
                    })
                    .organization,
                    destination: OrganizationCollection::PartMembers { part_id: None },
                    before: None,
                })
            })
            .and_then(|value| {
                let prepared = draft.prepare("Fixture")?;
                session.publish(prepared).map(|receipt| (value, receipt))
            })
    }?;
    let mut model = session.snapshot().document().builder();
    model.set_hierarchy_order(HierarchyOrder {
        organization: vec![id.into()],
        ..Default::default()
    })?;
    let session = AuthoringSession::new(zipzi_sdk::Snapshot::new(
        model.freeze()?.state,
        Default::default(),
    )?);
    let encoded = archive::native_bytes(session.snapshot().document());
    let decoded = archive::load_native(&encoded).unwrap();
    assert_eq!(
        decoded.hierarchy_order(),
        session.snapshot().document().hierarchy_order()
    );
    let value = archive::project_json(&encoded);
    for invalid in [
        serde_json::json!({"organization": [id, id]}),
        serde_json::json!({"organization": ["00000000-0000-4000-8000-000000000099"]}),
        serde_json::json!({"deformation": [id]}),
        serde_json::json!({"skeleton": [id]}),
    ] {
        let mut candidate = value.clone();
        candidate["document"]["hierarchy_order"] = invalid;
        assert!(
            archive::load_native(&archive::replace_project_json(&encoded, &candidate)).is_err()
        );
    }
    let mut legacy = legacy_wire::v48(&encoded);
    legacy["document"]
        .as_object_mut()
        .unwrap()
        .remove("hierarchy_order");
    assert!(
        archive::load_native(&archive::replace_project_json(&encoded, &legacy))
            .unwrap()
            .hierarchy_order()
            .is_empty()
    );
    Ok(())
}

#[test]
fn mixed_sibling_order_survives_legacy_moves_save_and_undo(
) -> Result<(), Box<dyn std::error::Error>> {
    use zipzi_core::document::HierarchyProjection as H;
    use zipzi_core::skeleton::{Bone, Inherit};
    use zipzi_core::state::{DocumentState, OwnedDocument};
    use zipzi_core::Mesh;
    let id = super::id;
    let (part, bone, a, b) = (id(2), id(3), id(4), id(5));
    let mut owned = OwnedDocument {
        id: id(1),
        parts: vec![Part {
            id: part.clone(),
            runtime_id: "Actor".into(),
            ..Default::default()
        }],
        meshes: [&a, &b]
            .into_iter()
            .map(|id| Mesh {
                id: id.clone(),
                runtime_id: id.clone(),
                part_id: part.clone(),
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    };
    owned.skeletal.bones.push(zipzi_core::skeleton::BoneRecord {
        part_id: part.clone().into(),
        bone: Bone {
            id: bone.clone(),
            name: "Root".into(),
            parent_id: None,
            length: 1.,
            inherit: Inherit::Normal,
            setup: Default::default(),
        },
        display: None,
        skin_required: false,
    });
    // v43 could rank some scene objects but could not include bones in those ranks.
    owned.hierarchy_order.organization = vec![a.clone()];
    let bytes = archive::native_bytes(&DocumentState::from_owned(owned)?);
    let mut legacy = legacy_wire::v48(&bytes);
    legacy["format_version"] = 43.into();
    let state = archive::load_native(&archive::replace_project_json(&bytes, &legacy))?;
    let rows = |state: &DocumentState| {
        state
            .hierarchy_layout(H::Part)
            .siblings(&a)
            .unwrap()
            .iter()
            .map(|id| id.to_string())
            .collect::<Vec<_>>()
    };
    let initial = vec![a.clone(), bone.clone(), b.clone()];
    let swapped = vec![b.clone(), bone.clone(), a.clone()];
    assert_eq!(rows(&state), initial);
    let mut session = AuthoringSession::new(zipzi_sdk::Snapshot::new(state, Default::default())?);
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), |c| {
        c.edit_organization(OrganizationEdit::Move {
            ids: vec![b.clone()],
            destination: OrganizationCollection::PartMembers {
                part_id: Some(part),
            },
            before: Some(a.clone()),
        })
        .map(|_| ())
    })?;
    session.publish(draft.prepare("Mesh order")?)?;
    assert_eq!(rows(session.snapshot().document()), swapped);
    let bytes = archive::native_bytes(session.snapshot().document());
    assert_eq!(rows(&archive::load_native(&bytes)?), swapped);
    let mut invalid = legacy_wire::v48(&bytes);
    invalid["format_version"] = 43.into();
    assert!(archive::load_native(&archive::replace_project_json(&bytes, &invalid)).is_err());
    session.undo(session.version())?;
    assert_eq!(rows(session.snapshot().document()), initial);
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), |c| {
        c.reorder_siblings(H::Part, std::slice::from_ref(&b), &a, false)
    })?;
    session.publish(draft.prepare("Sibling order")?)?;
    assert_eq!(rows(session.snapshot().document()), swapped);
    Ok(())
}

#[test]
fn moving_a_chain_migrates_its_slot_mesh_and_dissolve_is_atomic(
) -> Result<(), Box<dyn std::error::Error>> {
    use zipzi_core::skeleton::{Bone, BoneRecord, Inherit, Slot, SlotMember};
    use zipzi_core::state::{DocumentState, OwnedDocument};
    use zipzi_core::{Mesh, SpaceParentId};
    let id = super::id;
    let (source, target, root, branch, tip, mesh, slot) =
        (id(12), id(13), id(14), id(15), id(16), id(17), id(18));
    let mut input = OwnedDocument {
        id: id(11),
        parts: [&source, &target]
            .into_iter()
            .map(|part| Part {
                id: part.clone(),
                runtime_id: part.clone(),
                ..Default::default()
            })
            .collect(),
        meshes: vec![Mesh {
            id: mesh.clone(),
            runtime_id: mesh.clone(),
            part_id: source.clone(),
            parent_id: Some(SpaceParentId::Bone(branch.clone())),
            ..Default::default()
        }],
        ..Default::default()
    };
    for (bone, parent) in [
        (&root, None),
        (&branch, Some(root.clone())),
        (&tip, Some(branch.clone())),
    ] {
        input.skeletal.bones.push(BoneRecord {
            part_id: source.clone().into(),
            skin_required: false,
            display: None,
            bone: Bone {
                id: bone.clone(),
                name: bone.clone(),
                parent_id: parent,
                length: 3.,
                inherit: Inherit::Normal,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: 3.,
                    y: 2.,
                    ..Default::default()
                },
            },
        });
    }
    input.skeletal.slots.push(Slot {
        id: slot.clone(),
        name: "Image".into(),
        bone_id: branch.clone(),
        draw_order: 7,
        color: [1.; 4],
        dark_color: None,
        placeholders: vec![],
        setup_placeholder_id: None,
        legacy_attachment_ties: false,
        members: vec![SlotMember::Mesh {
            mesh_id: mesh.clone(),
            name: "Image".into(),
            region: false,
            sequence: None,
            timeline_source: None,
        }]
        .into(),
    });
    let doc = DocumentState::from_owned(input)?;
    let mut builder = doc.builder();
    builder.set_draw_order_groups(Some(doc.resolved_drawing_groups()))?;
    let mut session = AuthoringSession::new(zipzi_sdk::Snapshot::new(
        builder.freeze()?.state,
        Default::default(),
    )?);
    let baseline = session
        .snapshot()
        .document()
        .builder()
        .bone_bind_worlds()?
        .clone();
    let mut move_chain = session.begin_draft();
    move_chain.batch(move_chain.source(), |c| {
        c.move_bone_subtree(&branch, target.clone().into(), None)
    })?;
    session.publish(move_chain.prepare("Move with mesh")?)?;
    let doc = session.snapshot().document();
    assert_eq!(doc.bone_record(&tip).unwrap().part_id.as_str(), target);
    assert_eq!(doc.mesh(&mesh).unwrap().part_id, target);
    assert_eq!(doc.slot(&slot).unwrap().draw_order, 7);
    let builder = doc.builder();
    for (id, old) in baseline {
        let new = builder.bone_bind_worlds()?[&id];
        for (a, b) in [
            (old.origin, new.origin),
            (old.x_axis, new.x_axis),
            (old.y_axis, new.y_axis),
        ] {
            assert!((a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
        }
    }
    let reopened = archive::load_native(&archive::native_bytes(doc))?;
    assert_eq!(reopened.bone_record(&branch), doc.bone_record(&branch));
    let mut invalid = session.begin_draft();
    let err = invalid
        .batch(invalid.source(), |c| {
            c.dissolve_bone(&branch, Default::default(), &Default::default())
        })
        .unwrap_err();
    assert_eq!(err.code, "BONE_IN_USE");
    assert_eq!(
        session
            .snapshot()
            .document()
            .bone(&tip)
            .unwrap()
            .parent_id
            .as_deref(),
        Some(branch.as_str())
    );
    session.undo(session.version())?;
    assert_eq!(
        session.snapshot().document().mesh(&mesh).unwrap().part_id,
        source
    );
    Ok(())
}

#[test]
fn dissolving_an_animated_bone_reports_the_remaining_motion(
) -> Result<(), Box<dyn std::error::Error>> {
    let mut session = super::session();
    let mut draft = session.begin_draft();
    let source = serde_json::json!({"skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"},{"name":"middle","parent":"root"},{"name":"tip","parent":"middle"}],
        "animations":{"wave":{"bones":{"middle":{"rotate":[{"time":0,"value":0},{"time":1,"value":20}]}}}}
    });
    draft.batch(draft.source(), |c| {
        c.import_spine_fk(
            super::id(2).into(),
            &source.to_string(),
            "",
            &Default::default(),
        )
    })?;
    session.publish(draft.prepare("Animated bone")?)?;
    let rig = session.snapshot().document().rig().unwrap();
    let middle = rig
        .bones
        .iter()
        .find(|b| b.name == "middle")
        .unwrap()
        .id
        .clone();
    let mut invalid = session.begin_draft();
    let err = invalid
        .batch(invalid.source(), |c| {
            c.dissolve_bone(&middle, Default::default(), &Default::default())
        })
        .unwrap_err();
    assert_eq!(err.code, "BONE_IN_USE");
    assert!(err.message.contains("wave"), "{err:?}");
    Ok(())
}

#[test]
fn shared_mesh_influences_block_a_partial_chain_migration() -> Result<(), Box<dyn std::error::Error>>
{
    use zipzi_core::skeleton::{
        Bone, BoneInfluence, Inherit, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
    };
    let mut session = super::session();
    let (source, mesh, target, root, tip) = (
        super::id(2),
        super::id(3),
        super::id(90),
        super::id(91),
        super::id(92),
    );
    let mut weighted = session.snapshot().document().mesh(&mesh).unwrap().clone();
    weighted.skinning = Some(
        MeshSkinning {
            vertices: weighted
                .vertex_ids
                .iter()
                .zip(&weighted.base_positions)
                .map(|(&vertex_id, &local)| MeshSkinVertex {
                    vertex_id,
                    influences: [&root, &tip]
                        .into_iter()
                        .enumerate()
                        .map(|(i, bone)| MeshSkinInfluence {
                            id: i as u32 + 1,
                            bind: BoneInfluence {
                                bone_id: bone.clone(),
                                local,
                                weight: 0.5,
                            },
                        })
                        .collect(),
                })
                .collect(),
        }
        .into(),
    );
    let mut builder = session.snapshot().document().builder();
    builder.create_part(Part {
        id: target.clone(),
        runtime_id: target.clone(),
        ..Default::default()
    })?;
    for (id, parent_id) in [(&root, None), (&tip, Some(root.clone()))] {
        builder.create_bone(
            source.clone().into(),
            Bone {
                id: id.clone(),
                name: id.clone(),
                parent_id,
                length: 1.,
                inherit: Inherit::Normal,
                setup: Default::default(),
            },
        )?;
    }
    builder.replace_mesh(weighted)?;
    let mut order = builder.hierarchy_order().clone();
    order.mesh_bone_owners.insert(mesh.clone(), root.clone());
    builder.set_hierarchy_order(order)?;
    session = AuthoringSession::new(zipzi_sdk::Snapshot::new(
        builder.freeze()?.state,
        session.snapshot().resources().clone(),
    )?);
    let binding = session
        .snapshot()
        .document()
        .mesh(&mesh)
        .unwrap()
        .skinning
        .clone();
    for owner in [tip.as_str(), ""] {
        let mut draft = session.begin_draft();
        draft.batch(draft.source(), |edit| {
            edit.set_mesh_attachment(&mesh, owner, Default::default())
        })?;
        session.publish(draft.prepare("Change weighted Mesh attachment")?)?;
        let doc = session.snapshot().document();
        assert_eq!(doc.mesh_attachment(&mesh), Some(owner));
        let tree = doc.hierarchy_layout(zipzi_core::document::HierarchyProjection::Bone);
        assert!(tree.rank(&mesh).is_some());
        assert_eq!(tree.parent(&mesh), (!owner.is_empty()).then_some(owner));
        let geometry = doc.mesh(&mesh).unwrap();
        assert_eq!(geometry.skinning, binding);
        assert!(geometry.parent_id.is_none());
        session.undo(session.version())?;
        assert_eq!(
            session.snapshot().document().mesh_attachment(&mesh),
            Some(root.as_str())
        );
    }
    let mut invalid = session.begin_draft();
    let err = invalid
        .batch(invalid.source(), |c| {
            c.move_bone_subtree(&tip, target.clone().into(), None)
        })
        .unwrap_err();
    assert_eq!(err.code, "BONE_SUBTREE_SHARED_MESH");
    assert_eq!(err.message, mesh);
    let mut complete = session.begin_draft();
    complete.batch(complete.source(), |c| {
        c.move_bone_subtree(&root, target.clone().into(), None)
    })?;
    session.publish(complete.prepare("Move all influencing bones")?)?;
    let moved = session.snapshot().document();
    let reopened = archive::load_native(&archive::native_bytes(moved))?;
    for doc in [moved, &reopened] {
        assert_eq!(doc.mesh(&mesh).unwrap().part_id, target);
        assert_eq!(
            doc.hierarchy_layout(zipzi_core::document::HierarchyProjection::Bone)
                .parent(&mesh),
            Some(root.as_str())
        );
    }
    session.undo(session.version())?;
    let restored = session.snapshot().document();
    assert_eq!(restored.mesh(&mesh).unwrap().part_id, source);
    assert_eq!(
        restored.hierarchy_order().mesh_bone_owners.get(&mesh),
        Some(&root)
    );
    Ok(())
}
