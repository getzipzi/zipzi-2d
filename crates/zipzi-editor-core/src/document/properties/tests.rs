use super::*;
use crate::{ParameterDraft, PropertyValue};
use std::sync::atomic::Ordering;
use zipzi_core::BindingAxisEditing;
use zipzi_core::document::PhysicsAssetEditing;

#[test]
fn motion_fields_reuse_the_object_index_through_history() -> Result<()> {
    use zipzi_core::document::{
        MotionContainer, MotionEdit, MotionKey, MotionTrack, MotionTrackTarget,
    };

    let mut doc = Document::new_blank()?;
    let motion = ObjectRef::new(ObjectKind::Motion, Uuid::new_v4().to_string());
    let registration = ObjectRef::new(ObjectKind::MotionRegistration, Uuid::new_v4().to_string());
    let track = ObjectRef::new(ObjectKind::MotionTrack, Uuid::new_v4().to_string());
    doc.session.edit("Motion fixture", None, |edit| {
        edit.edit_motion(MotionEdit::Create {
            id: motion.id.clone(),
            name: "Original".into(),
            registration_id: registration.id.clone(),
            destination: MotionContainer::Root,
        })?;
        let mut clip = edit.read_document()?.motion(&motion.id).unwrap().clone();
        clip.tracks.push(MotionTrack {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: track.id.clone(),
            target: MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::ModelOpacity,
            },
            initial: MotionKey {
                id: Uuid::new_v4().to_string(),
                time: 0.,
                value: 1.,
            },
            segments: Arc::default(),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        });
        edit.replace_motion(clip)
    })?;
    doc.invalidate_projection(false);
    doc.set_object_property(&motion, "mix_mode", serde_json::json!("additive"))?;
    assert_eq!(
        doc.model()
            .function_mix_or_default(zipzi_core::state::PropertyHost::Motion(&motion.id)),
        zipzi_core::function::MixMode::Additive
    );
    doc.undo()?;
    assert_eq!(
        doc.model()
            .function_mix_or_default(zipzi_core::state::PropertyHost::Motion(&motion.id)),
        zipzi_core::function::MixMode::Override
    );
    let baseline_view = doc.view();
    let baseline = baseline_view.object_index();
    let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
    doc.set_object_property(&motion, "fade_in", serde_json::json!(0.5))?;
    let after_fade = doc.object_index();
    assert_eq!(doc.object_details_json(&motion).unwrap()["fade_in"], 0.5);
    assert!(std::ptr::eq(
        baseline.get(&registration).unwrap(),
        after_fade.get(&registration).unwrap()
    ));
    doc.set_object_property(&motion, "name", serde_json::json!("Renamed"))?;
    assert_eq!(doc.object_index().name(&motion), "Renamed");
    assert_eq!(doc.object_index().name(&registration), "Renamed");
    assert_eq!(baseline.name(&motion), "Original");
    assert_eq!(baseline.name(&registration), "Original");
    doc.undo()?;
    assert_eq!(doc.object_index().name(&registration), "Original");
    doc.undo()?;
    assert_eq!(
        doc.object_details_json(&motion).unwrap(),
        baseline_view.object_details_json(&motion).unwrap()
    );
    doc.redo()?;
    doc.redo()?;
    let redone_view = doc.view();
    let redone = redone_view.object_index();
    assert_eq!(redone.name(&registration), "Renamed");
    assert_eq!(
        redone_view.object_details_json(&motion).unwrap()["fade_in"],
        0.5
    );
    assert!(std::ptr::eq(
        baseline.get(&track).unwrap(),
        redone.get(&track).unwrap()
    ));

    let key = ObjectRef::new(
        ObjectKind::MotionKey,
        &doc.motion_definition(&motion.id).unwrap().tracks[0]
            .initial
            .id,
    );
    let mut draft = doc.session.begin_draft("Timeline key value", None)?;
    draft.apply(|edit| {
        let mut clip = edit.read_document()?.motion(&motion.id).unwrap().clone();
        clip.tracks[0].initial.value = 0.5;
        Ok(edit.replace_motion(clip)?)
    })?;
    doc.commit_timeline_draft(&mut draft)?;
    let updated = doc.object_index();
    assert!(Arc::ptr_eq(&redone, &updated));
    assert!(std::ptr::eq(
        redone.get(&key).unwrap(),
        updated.get(&key).unwrap()
    ));
    assert!(std::ptr::eq(
        redone.get(&track).unwrap(),
        updated.get(&track).unwrap()
    ));
    assert_eq!(
        doc.object_details_json(&track).unwrap()["initial"]["value"],
        0.5
    );
    assert_eq!(doc.object_details_json(&key).unwrap()["value"], 0.5);
    assert_eq!(
        baseline_view.object_details_json(&key).unwrap()["value"],
        1.
    );
    assert_eq!(
        baseline_view.object_details_json(&track).unwrap()["initial"]["value"],
        1.
    );
    doc.undo()?;
    assert_eq!(doc.object_details_json(&key).unwrap()["value"], 1.);
    doc.redo()?;
    assert_eq!(doc.object_details_json(&key).unwrap()["value"], 0.5);
    assert_eq!(
        doc.projections.object_index_builds.load(Ordering::Relaxed),
        builds
    );

    let mut draft = doc.session.begin_draft("Timeline track target", None)?;
    draft.apply(|edit| {
        Ok(edit.edit_motion(MotionEdit::SetTrackTarget {
            id: track.id.clone(),
            target: MotionTrackTarget::Unspecified,
        })?)
    })?;
    doc.commit_timeline_draft(&mut draft)?;
    assert!(doc.object_index().outgoing(&track).any(|relation| {
        relation.kind == crate::RelationKind::MotionWrites
            && relation.target.kind == ObjectKind::Unresolved
    }));
    assert_eq!(
        doc.projections.object_index_builds.load(Ordering::Relaxed),
        builds + 1
    );
    Ok(())
}

#[test]
fn registration_fades_refresh_the_group_and_registration_in_place() -> Result<()> {
    use zipzi_core::document::{MotionContainer, MotionEdit};

    let mut doc = Document::new_blank()?;
    let group = ObjectRef::new(ObjectKind::MotionGroup, Uuid::new_v4().to_string());
    let registration = ObjectRef::new(ObjectKind::MotionRegistration, Uuid::new_v4().to_string());
    doc.session.edit("Motion fixture", None, |edit| {
        edit.edit_motion(MotionEdit::CreateGroup {
            id: group.id.clone(),
            name: "Group".into(),
        })?;
        edit.edit_motion(MotionEdit::Create {
            id: Uuid::new_v4().to_string(),
            name: "Motion".into(),
            registration_id: registration.id.clone(),
            destination: MotionContainer::Group(group.id.clone()),
        })
    })?;
    doc.invalidate_projection(false);
    let baseline_view = doc.view();
    let baseline = baseline_view.object_index();
    let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
    let patch = |doc: &Document, value| -> Result<PropertyPatch> {
        Ok(PropertyPatch {
            scope: doc.property_scope(&registration),
            ..doc.object_property_patch(&registration, "fade_in", &serde_json::json!(value))?
        })
    };
    let serial = doc.begin_property_edit(&registration, &patch(&doc, 0.25)?)?;
    for value in [0.25, 0.5] {
        doc.update_property_edit(&registration, serial, &patch(&doc, value)?)?;
        assert!(Arc::ptr_eq(&baseline, &doc.object_index()));
        assert_eq!(
            doc.object_details_json(&registration).unwrap()["fade_in"],
            value
        );
        assert_eq!(
            doc.motion_registration(&registration.id).unwrap().1.fade_in,
            Some(value)
        );
        assert_eq!(
            doc.object_details_json(&group).unwrap()["entries"][0]["fade_in"],
            value
        );
    }
    doc.finish_edit()?;
    let committed_view = doc.view();
    assert_eq!(
        committed_view.object_details_json(&registration).unwrap()["fade_in"],
        0.5
    );
    assert_eq!(
        committed_view.object_details_json(&group).unwrap()["entries"][0]["fade_in"],
        0.5
    );
    doc.undo()?;
    let restored_view = doc.view();
    for object in [&group, &registration] {
        assert_eq!(
            restored_view.object_details_json(object).unwrap(),
            baseline_view.object_details_json(object).unwrap()
        );
    }
    doc.redo()?;
    let redone_view = doc.view();
    assert_eq!(
        redone_view.object_details_json(&group).unwrap()["entries"][0]["fade_in"],
        0.5
    );
    assert_eq!(
        doc.projections.object_index_builds.load(Ordering::Relaxed),
        builds
    );
    Ok(())
}

#[test]
fn physics_field_candidates_reuse_indexes_and_keep_scalar_preview_snapshots_independent()
-> Result<()> {
    use crate::property::physics as schema;
    let mut doc = Document::new_blank()?;
    let asset_id = uuid::Uuid::new_v4().to_string();
    let mut asset = zipzi_core::document::PhysicsAsset::empty(asset_id.clone());
    let group_id = uuid::Uuid::new_v4().to_string();
    let other_id = uuid::Uuid::new_v4().to_string();
    for (id, name) in [(&group_id, "Rig"), (&other_id, "Other")] {
        let group = zipzi_core::document::PhysicsAsset::default_group(id.clone(), name.into());
        asset.data.settings.push(Arc::new(group));
        asset
            .data
            .meta
            .dictionary
            .push(zipzi_core::physics::PhysicsDictionaryEntry {
                id: id.clone(),
                name: name.into(),
                extensions: Default::default(),
            });
    }
    asset.reconcile_counts();
    let node_id = asset.data.settings[0].vertices[1].id.clone();
    doc.session
        .edit("Fixture", None, |edit| edit.replace_physics(Some(asset)))?;
    doc.invalidate_projection(true);
    let object = ObjectRef::new(ObjectKind::PhysicsGroup, &group_id);
    let initial = doc.property_values(&object)?;
    let key = schema::MOBILITY.key.for_entity(&node_id);
    let patch = |value| PropertyPatch {
        scope: PropertyScope::Object,
        expected: [(key, initial[&key].clone())].into(),
        changes: [(key, PropertyValue::Float(value))].into(),
    };
    let serial = doc.begin_property_edit(&object, &patch(0.2))?;
    let snapshot_view = doc.view();
    let snapshot = snapshot_view.object_index();
    let old = snapshot_view.object_details_json(&object).unwrap();
    let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
    let topology = doc.canvas_topology();
    for value in [0.2, 0.4, 0.7] {
        doc.update_property_edit(&object, serial, &patch(value))?;
        let index_view = doc.view();
        let index = index_view.object_index();
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
        assert_eq!(snapshot_view.object_details_json(&object).unwrap(), old);
        for info in snapshot
            .objects
            .iter()
            .filter(|info| info.reference != object && info.reference.id != node_id)
        {
            assert!(std::ptr::eq(info, index.get(&info.reference).unwrap()));
        }
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        assert_eq!(
            index_view.object_details_json(&object).unwrap(),
            rebuilt.details_json(&doc.model(), &object).unwrap()
        );
        assert_eq!(doc.property_values(&object)?[&key], initial[&key]);
    }
    doc.cancel_edit();
    assert_eq!(doc.property_values(&object)?, initial);
    assert_eq!(doc.object_details_json(&object).unwrap(), old);
    assert_eq!(
        doc.projections.object_index_builds.load(Ordering::Relaxed),
        builds
    );
    for finish in [false, true] {
        let patch = doc.object_property_patch(&object, "fps", &serde_json::json!(60.))?;
        let serial = doc.begin_property_edit(&object, &patch)?;
        doc.update_property_edit(&object, serial, &patch)?;
        let other = ObjectRef::new(ObjectKind::PhysicsGroup, &other_id);
        assert_eq!(doc.object_details_json(&other).unwrap()["fps"], 60.);
        if finish {
            doc.finish_edit()?;
        } else {
            doc.cancel_edit();
        }
        let index_view = doc.view();
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        for target in [
            &object,
            &other,
            &ObjectRef::new(ObjectKind::Physics, &asset_id),
        ] {
            assert_eq!(
                index_view.object_details_json(target).unwrap(),
                rebuilt.details_json(&doc.model(), target).unwrap()
            );
        }
        assert_eq!(snapshot_view.object_details_json(&object).unwrap(), old);
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
    }
    doc.set_object_properties(&object, &patch(0.3))?;
    let node = ObjectRef::new(ObjectKind::PhysicsNode, node_id);
    let changed_view = doc.view();
    let rebuilt = crate::ObjectIndex::build(&doc.model());
    for target in [&object, &node] {
        assert_eq!(
            changed_view.object_details_json(target).unwrap(),
            rebuilt.details_json(&doc.model(), target).unwrap()
        );
    }
    doc.undo()?;
    assert_eq!(
        doc.object_details_json(&node).unwrap(),
        snapshot_view.object_details_json(&node).unwrap()
    );
    doc.redo()?;
    assert_eq!(
        doc.object_details_json(&node).unwrap(),
        changed_view.object_details_json(&node).unwrap()
    );
    assert_eq!(
        doc.projections.object_index_builds.load(Ordering::Relaxed),
        builds
    );
    Ok(())
}

#[test]
fn bound_mesh_opacity_text_and_preview_use_local_payload_publication() -> Result<()> {
    let mut doc = Document::new_blank()?;
    let object = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::new_v4().to_string());
    let peer = uuid::Uuid::new_v4().to_string();
    let parameter = uuid::Uuid::new_v4().to_string();
    let binding = uuid::Uuid::new_v4().to_string();
    let peer_binding = uuid::Uuid::new_v4().to_string();
    doc.session.edit("Bound Mesh fixture", None, |edit| {
        edit.create_parameter(zipzi_core::Parameter {
            id: parameter.clone(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        for (mesh, binding) in [(&object.id, &binding), (&peer, &peer_binding)] {
            let positions = vec![
                zipzi_core::Vec2::new(0., 0.),
                zipzi_core::Vec2::new(1., 0.),
                zipzi_core::Vec2::new(0., 1.),
            ];
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: mesh.clone(),
                    name: "Bound Mesh".into(),
                    vertex_ids: vec![0, 1, 2],
                    base_positions: positions.clone(),
                    uvs: vec![zipzi_core::Vec2::new(0., 0.); 3],
                    triangles: vec![[0, 1, 2]],
                    ..Default::default()
                },
            )?;
            edit.create_binding(zipzi_core::MeshBinding {
                id: binding.clone(),
                mesh_id: mesh.clone(),
                axes: vec![zipzi_core::BindingAxis::new(
                    parameter.clone(),
                    vec![0., 1.],
                )],
                columns: [0., 1.]
                    .into_iter()
                    .map(|_| (positions.clone(), Default::default(), None))
                    .collect(),
            })?;
        }
        Ok(())
    })?;
    doc.invalidate_projection(true);
    assert!(matches!(
        doc.property_scope(&object),
        PropertyScope::MeshCell { .. }
    ));
    let retained = doc.session.read_snapshot();
    for preview in [false, true] {
        let old_view = doc.view();
        let old = old_view.object_index();
        let old_payload = old_view.object_details_json(&object).unwrap();
        let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
        let history = doc.session.history_lengths().0;
        #[cfg(feature = "bench-instrumentation")]
        let capture = {
            doc.model().prepared_evaluation().unwrap();
            zipzi_core::benchmark::Capture::start()
        };
        if preview {
            let initial =
                doc.object_property_patch(&object, "appearance.opacity", &serde_json::json!(0.4))?;
            let serial = doc.begin_property_edit(&object, &initial)?;
            for value in [0.25, 0.5, 0.4] {
                let patch = doc.object_property_patch(
                    &object,
                    "appearance.opacity",
                    &serde_json::json!(value),
                )?;
                doc.update_property_edit(&object, serial, &patch)?;
            }
            doc.finish_edit()?;
        } else {
            doc.set_object_property(&object, "appearance.opacity", serde_json::json!(0.4))?;
        }
        #[cfg(feature = "bench-instrumentation")]
        {
            let work = capture.finish();
            let entry = if preview {
                "editor.finish_edit"
            } else {
                "editor.set_properties"
            };
            assert!(work.contains_key(entry), "{work:?}");
            for key in [
                "editor.object_index_build",
                "core.prepare_evaluation",
                "core.validate_structure.full.mesh_geometry_checks",
            ] {
                assert!(!work.contains_key(key), "unexpected {key}: {work:?}");
            }
        }
        assert_eq!(doc.session.history_lengths().0, history + 1);
        assert_eq!(
            doc.session
                .document()
                .binding(&binding)
                .unwrap()
                .columns
                .components[0]
                .as_ref()
                .unwrap()[0],
            0.4
        );
        assert_eq!(
            doc.session
                .document()
                .mesh(&object.id)
                .unwrap()
                .appearance
                .opacity,
            1.
        );
        assert_eq!(
            doc.session.document().binding(&peer_binding),
            retained.document().binding(&peer_binding)
        );
        assert_eq!(
            retained
                .document()
                .binding(&binding)
                .unwrap()
                .columns
                .components[0]
                .as_ref()
                .unwrap()[0],
            1.
        );
        assert_eq!(old_view.object_details_json(&object).unwrap(), old_payload);
        let index_view = doc.view();
        let index = index_view.object_index();
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        assert_eq!(
            index_view.object_details_json(&object).unwrap(),
            rebuilt.details_json(&doc.model(), &object).unwrap()
        );
        assert_eq!(
            format!("{:?}", index.bindings),
            format!("{:?}", rebuilt.bindings)
        );
        assert_eq!(
            format!("{:?}", index.relations().collect::<Vec<_>>()),
            format!("{:?}", rebuilt.relations().collect::<Vec<_>>())
        );
        doc.undo()?;
        assert_eq!(
            doc.session
                .document()
                .binding(&binding)
                .unwrap()
                .columns
                .components[0]
                .as_ref()
                .unwrap()[0],
            1.
        );
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        let binding_row = ObjectRef::new(ObjectKind::MeshBinding, &binding);
        assert!(std::ptr::eq(
            old.get(&binding_row).unwrap(),
            doc.object_index().get(&binding_row).unwrap(),
        ));
    }
    Ok(())
}

#[test]
fn mesh_presentation_commits_preserve_index_snapshots_and_relations() -> Result<()> {
    let mut doc = Document::new_blank()?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("texture.png");
    std::fs::write(&path, include_bytes!("../../../tests/fixtures/accent.png"))?;
    let asset = uuid::Uuid::new_v4().to_string();
    let object = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::new_v4().to_string());
    doc.session.edit("Mesh fixture", None, |edit| {
        crate::test_sdk::insert_image(
            edit,
            crate::test_sdk::image_fixture(&asset, "Texture", &path)?,
        )?;
        crate::test_sdk::insert_fixture_mesh(
            edit,
            zipzi_core::Mesh {
                id: object.id.clone(),
                name: "Original".into(),
                texture_asset_id: asset.into(),
                vertex_ids: vec![0, 1, 2],
                base_positions: vec![
                    zipzi_core::Vec2::new(0., 0.),
                    zipzi_core::Vec2::new(1., 0.),
                    zipzi_core::Vec2::new(0., 1.),
                ],
                uvs: vec![zipzi_core::Vec2::new(0., 0.); 3],
                triangles: vec![[0, 1, 2]],
                ..Default::default()
            },
        )
    })?;
    doc.invalidate_projection(true);
    for (field, value) in [
        ("name", serde_json::json!("Renamed")),
        ("enabled", serde_json::json!(false)),
        ("appearance.opacity", serde_json::json!(0.5)),
    ] {
        let old_view = doc.view();
        let old = old_view.object_index();
        let old_payload = old_view.object_details_json(&object).unwrap();
        let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
        let topology = doc.canvas_topology();
        #[cfg(feature = "bench-instrumentation")]
        let capture = zipzi_core::benchmark::Capture::start();
        doc.set_object_property(&object, field, value)?;
        #[cfg(feature = "bench-instrumentation")]
        {
            let stages = capture.finish();
            for key in ["editor.object_index_build", "core.validate_document"] {
                assert!(!stages.contains_key(key), "{field}: {stages:?}");
            }
        }
        let index = doc.object_index();
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        assert_eq!(old_view.object_details_json(&object).unwrap(), old_payload);
        // Only the edited record detaches; large descriptor payloads,
        // relation records, bindings and lookup paths stay shared.
        for info in old.objects.iter().filter(|info| info.reference != object) {
            assert!(std::ptr::eq(info, index.get(&info.reference).unwrap()));
        }
        assert_eq!(old.bindings.as_ptr(), index.bindings.as_ptr());
        for (before, after) in old.relations().zip(index.relations()) {
            assert!(std::ptr::eq(before, after));
        }
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        let actual = index.get(&object).unwrap();
        let expected = rebuilt.get(&object).unwrap();
        assert_eq!(actual.name, expected.name);
        assert_eq!(actual.enabled, expected.enabled);
        assert_eq!(
            doc.object_details_json(&object),
            rebuilt.details_json(&doc.model(), &object)
        );
        assert_eq!(index.draw_groups, rebuilt.draw_groups);
        assert_eq!(
            format!("{:?}", index.relations().collect::<Vec<_>>()),
            format!("{:?}", rebuilt.relations().collect::<Vec<_>>())
        );
        assert_eq!(
            Arc::ptr_eq(&topology, &doc.canvas_topology()),
            field != "name"
        );
        let committed = doc.object_details_json(&object).unwrap();
        doc.undo()?;
        assert_eq!(doc.object_details_json(&object).unwrap(), old_payload);
        doc.redo()?;
        assert_eq!(doc.object_details_json(&object).unwrap(), committed);
    }
    // Mixed presentation and order edits update both projections.
    let old_index_view = doc.view();
    let old_index = old_index_view.object_index();
    let old_topology = doc.canvas_topology();
    let old = old_index.get(&object).unwrap();
    let old_payload = old_index_view.object_details_json(&object).unwrap();
    let patch = PropertyPatch {
        scope: PropertyScope::Object,
        expected: doc.property_values(&object)?,
        changes: [
            (
                crate::property::mesh::NAME.key,
                crate::PropertyValue::Text("Mixed update".into()),
            ),
            (
                crate::property::mesh::ENABLED.key,
                crate::PropertyValue::Bool(true),
            ),
            (
                crate::property::mesh::DRAW_ORDER.key,
                crate::PropertyValue::OptionalFloat(Some(42.)),
            ),
        ]
        .into(),
    };
    doc.set_object_properties(&object, &patch)?;
    let rebuilt = crate::ObjectIndex::build(&doc.model());
    let index = doc.object_index();
    let actual = index.get(&object).unwrap();
    let expected = rebuilt.get(&object).unwrap();
    assert_eq!(actual.name, expected.name);
    assert_eq!(actual.enabled, expected.enabled);
    assert_eq!(
        doc.object_details_json(&object),
        rebuilt.details_json(&doc.model(), &object)
    );
    assert_eq!(index.draw_groups, rebuilt.draw_groups);
    assert_eq!(doc.canvas_topology().index.name(&object), "Mixed update");
    assert_eq!(
        old_index_view.object_details_json(&object).unwrap(),
        old_payload
    );
    assert_eq!(old_topology.index.name(&object), old.name);
    doc.undo()?;
    assert_eq!(doc.object_details_json(&object).unwrap(), old_payload);
    doc.redo()?;
    assert_eq!(
        doc.object_details_json(&object).unwrap(),
        rebuilt.details_json(&doc.model(), &object).unwrap()
    );
    assert_eq!(doc.canvas_topology().index.name(&object), "Mixed update");
    Ok(())
}

#[test]
fn mesh_layer_properties_refresh_index_and_mask_diagnostics_through_history() -> Result<()> {
    use crate::property::mesh;
    use crate::{HierarchyKind, RelationKind};
    use serde_json::json;

    let mut doc = Document::new_blank()?;
    let directory = tempfile::tempdir()?;
    let path = directory.path().join("texture.png");
    std::fs::write(&path, include_bytes!("../../../tests/fixtures/accent.png"))?;
    let asset = Uuid::new_v4().to_string();
    let [object, mask, dependent] =
        std::array::from_fn(|_| ObjectRef::new(ObjectKind::Mesh, Uuid::new_v4().to_string()));
    doc.session.edit("Mask fixture", None, |edit| {
        crate::test_sdk::insert_image(
            edit,
            crate::test_sdk::image_fixture(&asset, "Texture", &path)?,
        )?;
        for target in [&object, &mask, &dependent] {
            crate::test_sdk::insert_fixture_mesh(
                edit,
                zipzi_core::Mesh {
                    id: target.id.clone(),
                    name: target.id.clone(),
                    texture_asset_id: if target == &mask {
                        Default::default()
                    } else {
                        asset.clone().into()
                    },
                    vertex_ids: vec![0, 1, 2],
                    base_positions: vec![
                        zipzi_core::Vec2::new(0., 0.),
                        zipzi_core::Vec2::new(1., 0.),
                        zipzi_core::Vec2::new(0., 1.),
                    ],
                    uvs: vec![zipzi_core::Vec2::new(0., 0.); 3],
                    triangles: vec![[0, 1, 2]],
                    masks: (target == &dependent)
                        .then(|| object.id.clone())
                        .into_iter()
                        .collect(),
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    })?;
    doc.invalidate_projection(true);
    let baseline = doc.object_index();
    let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
    for (field, value) in [
        (mesh::RUNTIME_ID, json!("renamed_mesh")),
        (mesh::COLOR_BLEND, json!("add")),
        (mesh::ALPHA_BLEND, json!("atop")),
        (mesh::CULLING, json!(true)),
        (mesh::INVERTED_MASK, json!(true)),
        (mesh::MULTIPLY, json!([0.2, 0.4, 0.6])),
        (mesh::SCREEN, json!([0.5, 0.3, 0.1])),
        (mesh::DRAW_ORDER, json!(42)),
        (mesh::MASKS, json!([mask.id])),
    ] {
        let before_view = doc.view();
        let before = before_view.object_index();
        let animation_revision = doc.animation_generation();
        doc.structure_tree(HierarchyKind::Part);
        let tree_nodes = || {
            doc.projections.trees.lock().unwrap()[HierarchyKind::Part as usize]
                .as_ref()
                .unwrap()
                .nodes
                .as_ptr()
        };
        let tree_before = tree_nodes();
        doc.set_object_property(&object, field.path, value)?;
        assert_ne!(doc.animation_generation(), animation_revision);
        let after_view = doc.view();
        let after = after_view.object_index();
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        for target in [&object, &dependent] {
            let actual = after.get(target).unwrap();
            let expected = rebuilt.get(target).unwrap();
            assert_eq!(
                after_view.object_details_json(target),
                rebuilt.details_json(&doc.model(), target),
                "{}",
                field.path
            );
            assert_eq!(actual.diagnostic, expected.diagnostic);
        }
        assert_eq!(after.draw_groups, rebuilt.draw_groups);
        assert_ne!(
            before_view.object_details_json(&object).unwrap(),
            after_view.object_details_json(&object).unwrap()
        );
        assert!(std::ptr::eq(
            baseline.get(&mask).unwrap(),
            after.get(&mask).unwrap()
        ));
        let masked = field.key == mesh::MASKS.key;
        if !masked && field.key != mesh::DRAW_ORDER.key {
            assert!(Arc::ptr_eq(&before, &after), "{}", field.path);
        }
        assert_eq!(
            after
                .outgoing(&object)
                .any(|edge| edge.kind == RelationKind::Mask && edge.target == mask),
            masked
        );
        assert_eq!(
            after
                .incoming(&mask)
                .any(|edge| edge.kind == RelationKind::Mask && edge.source == object),
            masked
        );
        assert_eq!(after.get(&dependent).unwrap().diagnostic.is_some(), masked);
        if !masked {
            doc.structure_tree(HierarchyKind::Part);
            assert_eq!(
                doc.projections.trees.lock().unwrap()[HierarchyKind::Part as usize]
                    .as_ref()
                    .unwrap()
                    .nodes
                    .as_ptr(),
                tree_before,
            );
        }
        doc.undo()?;
        assert_eq!(
            doc.object_details_json(&object).unwrap(),
            before_view.object_details_json(&object).unwrap()
        );
        assert!(
            doc.object_index()
                .get(&dependent)
                .unwrap()
                .diagnostic
                .is_none()
        );
        doc.redo()?;
        assert_eq!(
            doc.object_details_json(&object).unwrap(),
            after_view.object_details_json(&object).unwrap()
        );
        assert_eq!(
            doc.object_index()
                .get(&dependent)
                .unwrap()
                .diagnostic
                .is_some(),
            masked
        );
    }
    assert_eq!(
        doc.projections.object_index_builds.load(Ordering::Relaxed),
        builds
    );
    Ok(())
}

#[test]
fn offscreen_opacity_moves_reuse_the_gesture_draft_and_reject_invalid_values() -> Result<()> {
    use crate::property::part::{OFFSCREEN, OPACITY};
    let mut doc = Document::new_blank()?;
    let part = ObjectRef::new(ObjectKind::Part, uuid::Uuid::new_v4().to_string());
    doc.session.edit("Part fixture", None, |edit| {
        crate::test_sdk::insert_fixture_part(
            edit,
            zipzi_core::Part {
                id: part.id.clone(),
                ..Default::default()
            },
        )
    })?;
    doc.invalidate_projection(true);
    doc.set_object_property(&part, OFFSCREEN.path, serde_json::json!(true))?;
    let history = doc.history_lengths();
    let mut patch = doc.object_property_patch(&part, OPACITY.path, &serde_json::json!(0.8))?;
    let serial = doc.begin_property_edit(&part, &patch)?;
    let source = |doc: &Document| {
        let zipzi_sdk::QuerySource::Draft(source) = doc.animation_source().snapshot.source else {
            panic!("expected the inspector draft")
        };
        source
    };
    let mut previous = source(&doc);
    let _ = doc.object_index();
    let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
    let topology = doc.canvas_topology();
    for value in [0.8, 0.4, 1.0, 0.6] {
        patch
            .changes
            .insert(OPACITY.key, crate::PropertyValue::Float(value));
        doc.update_property_edit(&part, serial, &patch)?;
        assert_eq!(
            doc.model().offscreen_for_part(&part.id).unwrap().keyforms[0].opacity,
            value
        );
        let offscreen = ObjectRef::new(
            ObjectKind::Offscreen,
            &doc.model().offscreen_for_part(&part.id).unwrap().id,
        );
        let index_view = doc.view();
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        assert_eq!(
            index_view.object_details_json(&offscreen).unwrap(),
            rebuilt.details_json(&doc.model(), &offscreen).unwrap()
        );
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
        assert_eq!(source(&doc), previous.next_sequence().unwrap());
        previous = source(&doc);
    }
    patch
        .changes
        .insert(OPACITY.key, crate::PropertyValue::Float(-1.));
    assert!(doc.update_property_edit(&part, serial, &patch).is_err());
    assert_eq!(source(&doc), previous);
    assert_eq!(
        doc.model().offscreen_for_part(&part.id).unwrap().keyforms[0].opacity,
        0.6
    );
    patch.changes.clear();
    doc.update_property_edit(&part, serial, &patch)?;
    assert_eq!(
        doc.model().offscreen_for_part(&part.id),
        doc.session.document().offscreen_for_part(&part.id)
    );
    assert_eq!(source(&doc), previous.next_sequence().unwrap());
    doc.cancel_edit();
    assert_eq!(doc.history_lengths(), history);
    assert_eq!(
        doc.property_values(&part)?[&OPACITY.key],
        crate::PropertyValue::Float(1.)
    );
    Ok(())
}

#[test]
fn numeric_candidates_refresh_payloads_without_rebuilding_indexes() -> Result<()> {
    let mut doc = Document::new_blank()?;
    let parameter = ObjectRef::new(
        ObjectKind::Parameter,
        doc.create_parameter(ParameterDraft::default())?,
    );
    let part = ObjectRef::new(ObjectKind::Part, uuid::Uuid::new_v4().to_string());
    doc.session.edit("Part fixture", None, |edit| {
        crate::test_sdk::insert_fixture_part(
            edit,
            zipzi_core::Part {
                id: part.id.clone(),
                name: "Part".into(),
                ..Default::default()
            },
        )
    })?;
    doc.invalidate_projection(true);
    for (object, spec) in [
        (parameter, crate::property::parameter::DEFAULT_VALUE),
        (part, crate::property::part::DRAW_ORDER),
    ] {
        let field = spec.key;
        let baseline = doc.property_values(&object)?;
        let initial = doc.object_property_patch(&object, spec.path, &serde_json::json!(0.))?;
        let serial = doc.begin_property_edit(&object, &initial)?;
        let topology = doc.canvas_topology();
        // Keep an old snapshot alive too: copy-on-write must preserve it.
        let old_view = doc.view();
        let old_payload = old_view.object_details_json(&object).unwrap();
        let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
        for sample in 1..=12 {
            let value = sample as f32 / 16.;
            let patch = doc.object_property_patch(&object, spec.path, &serde_json::json!(value))?;
            doc.update_property_edit(&object, serial, &patch)?;
            let index_view = doc.view();
            let index = index_view.object_index();
            assert_eq!(
                doc.projections.object_index_builds.load(Ordering::Relaxed),
                builds
            );
            assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
            assert_eq!(old_view.object_details_json(&object).unwrap(), old_payload);
            let rebuilt = crate::ObjectIndex::build(&doc.model());
            assert_eq!(
                index_view.object_details_json(&object).unwrap(),
                rebuilt.details_json(&doc.model(), &object).unwrap()
            );
            assert_eq!(index.draw_groups, rebuilt.draw_groups);
            assert_eq!(
                format!("{:?}", index.relations().collect::<Vec<_>>()),
                format!("{:?}", rebuilt.relations().collect::<Vec<_>>())
            );
            assert_eq!(doc.property_values(&object)?, baseline);
            if field == crate::property::parameter::DEFAULT_VALUE.key {
                assert_eq!(
                    index_view.object_details_json(&object).unwrap()["default_value"],
                    serde_json::json!(value)
                );
            }
        }
        doc.cancel_edit();
        assert_eq!(doc.object_details_json(&object).unwrap(), old_payload);
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
        let patch = doc.object_property_patch(&object, spec.path, &serde_json::json!(0.5))?;
        let serial = doc.begin_property_edit(&object, &patch)?;
        doc.update_property_edit(&object, serial, &patch)?;
        doc.finish_edit()?;
        let rebuilt = crate::ObjectIndex::build(&doc.model());
        assert_eq!(
            doc.object_details_json(&object).unwrap(),
            rebuilt.details_json(&doc.model(), &object).unwrap()
        );
        assert_eq!(doc.object_index().draw_groups, rebuilt.draw_groups);
        assert_eq!(
            doc.projections.object_index_builds.load(Ordering::Relaxed),
            builds
        );
        assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
        assert_eq!(
            doc.property_values(&object)?[&field],
            PropertyValue::Float(0.5)
        );
        doc.undo()?;
        assert_eq!(doc.property_values(&object)?, baseline);
        assert_eq!(doc.object_details_json(&object).unwrap(), old_payload);
        if object.kind == ObjectKind::Parameter {
            assert_eq!(
                doc.projections.object_index_builds.load(Ordering::Relaxed),
                builds
            );
            doc.redo()?;
            assert_eq!(
                doc.property_values(&object)?[&field],
                PropertyValue::Float(0.5)
            );
            assert_eq!(
                doc.projections.object_index_builds.load(Ordering::Relaxed),
                builds
            );
        }
    }
    Ok(())
}

#[test]
fn function_mix_inspector_undo_and_redo() -> Result<()> {
    use zipzi_core::function::MixMode;
    let mut doc = Document::new_blank()?;
    let id = doc.create_parameter(ParameterDraft::default())?;
    let object = ObjectRef::new(ObjectKind::Parameter, id.clone());
    doc.set_object_property(&object, "mix_mode", serde_json::json!("multiply"))?;
    assert_eq!(
        doc.model()
            .function_mix(zipzi_core::state::PropertyHost::Parameter(&id)),
        Some(MixMode::Multiply)
    );
    doc.undo()?;
    assert_eq!(
        doc.model()
            .function_mix(zipzi_core::state::PropertyHost::Parameter(&id)),
        None
    );
    doc.redo()?;
    assert_eq!(
        doc.model()
            .function_mix(zipzi_core::state::PropertyHost::Parameter(&id)),
        Some(MixMode::Multiply)
    );
    doc.set_object_property(&object, "mix_mode", serde_json::json!("override"))?;
    assert_eq!(
        doc.model()
            .function_mix(zipzi_core::state::PropertyHost::Parameter(&id)),
        Some(MixMode::Override)
    );
    Ok(())
}

#[test]
fn motion_function_mix_changes_key_limits_and_neutral_without_rewriting_tracks() -> Result<()> {
    use crate::timeline::{TimelineChannelId, TimelineProjection};
    use zipzi_core::{
        document::{MotionContainer, MotionEdit},
        function::PropertyKey,
    };
    let mut doc = Document::new_blank()?;
    let parameter = doc.create_parameter(ParameterDraft {
        minimum: 0.,
        maximum: 1.,
        default_value: 0.4,
        ..Default::default()
    })?;
    let motion = ObjectRef::new(ObjectKind::Motion, Uuid::new_v4().to_string());
    doc.session.edit("Motion fixture", None, |edit| {
        edit.edit_motion(MotionEdit::Create {
            id: motion.id.clone(),
            name: "Mix".into(),
            registration_id: Uuid::new_v4().to_string(),
            destination: MotionContainer::Root,
        })
    })?;
    doc.invalidate_projection(false);
    let original = doc.motion_definition(&motion.id).unwrap().clone();
    let key = TimelineChannelId::Property(PropertyKey::Parameter { parameter });
    for (mode, range, neutral) in [
        ("additive", Some((-1., 1.)), 0.),
        ("multiply", None, 1.),
        ("override", Some((0., 1.)), 0.4),
    ] {
        doc.set_object_property(&motion, "mix_mode", serde_json::json!(mode))?;
        let projection = TimelineProjection::new(&doc, &motion.id)?;
        let channel = projection.channel(&key).unwrap();
        assert_eq!(channel.input_range(), range);
        assert_eq!(channel.default_value, neutral);
        assert!(channel.editable);
        assert_eq!(doc.motion_definition(&motion.id).unwrap(), original);
    }
    Ok(())
}

#[test]
fn motion_function_mix_accepts_signed_offsets_and_factors_in_the_timeline() -> Result<()> {
    use crate::{AnimationPreviewMode, Editor, LayoutTemplate, MotionSelection, TimelineChannelId};
    use zipzi_core::{
        document::{MotionContainer, MotionEdit},
        function::PropertyKey,
    };
    for (mode, value) in [("additive", -0.25), ("multiply", 1.5)] {
        let mut doc = Document::new_blank()?;
        let parameter = doc.create_parameter(ParameterDraft {
            minimum: 0.,
            maximum: 1.,
            default_value: 0.5,
            ..Default::default()
        })?;
        let motion = ObjectRef::new(ObjectKind::Motion, Uuid::new_v4().to_string());
        doc.session.edit("Motion", None, |edit| {
            edit.edit_motion(MotionEdit::Create {
                id: motion.id.clone(),
                name: "Mix".into(),
                registration_id: Uuid::new_v4().to_string(),
                destination: MotionContainer::Root,
            })
        })?;
        doc.invalidate_projection(false);
        doc.set_object_property(&motion, "mix_mode", serde_json::json!(mode))?;
        let mut editor = Editor::from_document(doc);
        let id = editor.active_id().unwrap();
        editor.set_workspace(LayoutTemplate::Animation)?;
        editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
        editor.select_motion(
            id,
            MotionSelection {
                clip_id: motion.id.clone(),
                entry: None,
            },
        )?;
        let channel = TimelineChannelId::Property(PropertyKey::Parameter { parameter });
        let cmd = editor.motion_field_command(&channel, Some(value))?;
        editor.execute_timeline(id, cmd)?;
        assert_eq!(editor.motion_field_value(&channel), Some(value));
        assert_eq!(
            editor
                .document()
                .unwrap()
                .motion_definition(&motion.id)
                .unwrap()
                .tracks[0]
                .initial
                .value,
            value
        );
    }
    Ok(())
}
