use super::support;
use zipzi_editor_core::{Document, ObjectKind, ObjectRef, TreeNodeKind};

#[test]
fn cached_dirty_state_tracks_preview_revert_save_and_history() -> anyhow::Result<()> {
    let (mut document, _source) = sample_document()?;
    let destination = tempfile::tempdir()?;
    let path = destination.path().join("model");
    document.save(&path)?;
    let name = document.selected_layer().unwrap().name;
    for _ in 0..2 {
        assert!(!document.modified());
        document.preview_name("Changed")?;
        assert!(document.modified());
        document.preview_name(&name)?;
        assert!(!document.modified());
        document.finish_edit()?;
        assert!(!document.modified());
    }
    document.preview_opacity(0.5)?;
    assert!(document.modified());
    document.preview_opacity(1.)?;
    assert!(!document.modified());
    document.preview_opacity(0.5)?;
    assert!(document.modified());
    document.cancel_edit();
    assert!(!document.modified());

    document.preview_name("Saved revision")?;
    document.finish_edit()?;
    assert!(document.modified());
    document.save(&path)?;
    assert!(!document.modified());
    document.undo()?;
    assert!(document.modified());
    document.redo()?;
    assert!(!document.modified());
    Ok(())
}
use support::sample_document;

#[test]
fn parameter_visuals_derive_keys_from_binding_and_selection() -> anyhow::Result<()> {
    let (document, _source) = support::sample_document_with_binding(true)?;
    let parameter = document.parameters().remove(0);
    let visual = &document.parameter_visuals()[&parameter.id];
    assert_eq!(visual.keys.len(), 2);
    assert_eq!(
        visual.keys.iter().map(|key| key.value).collect::<Vec<_>>(),
        vec![0., 1.]
    );
    assert!(visual.keys.iter().all(|key| key.selected));
    assert!(visual.keys.iter().all(|key| !key.base));
    let cleared = document.parameter_visuals_for_targets(&[]);
    let cleared = &cleared[&parameter.id];
    assert!(cleared.matches_filter());
    assert!(!cleared.directly_related && cleared.indirect_source.is_none());
    assert!(cleared.keys.iter().all(|key| !key.selected && !key.partial));
    Ok(())
}

#[test]
fn parameter_visuals_include_scene_binding_keyforms() -> anyhow::Result<()> {
    use uuid::Uuid;
    use zipzi_core::{
        BindingAxis, Canvas, Parameter, Part, PartKeyform, SceneBinding, SceneTrack, Vec2,
    };

    let directory = tempfile::tempdir()?;
    let parameter_id = Uuid::new_v4().to_string();
    let part_id = Uuid::new_v4().to_string();
    let opacity = Uuid::new_v4().to_string();
    let mut session = crate::support::fixture_session(
        &Uuid::new_v4().to_string(),
        Canvas::new(256., 256., Vec2::new(0., 0.), 1.),
    )?;
    crate::support::publish_fixture(&mut session, "Scene keys", |edit| {
        edit.create_parameter(Parameter {
            id: opacity.clone(),
            runtime_id: "PartEye".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        edit.create_parameter(Parameter {
            id: parameter_id.clone(),
            runtime_id: "Order".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: part_id.clone(),
                runtime_id: "PartEye".into(),
                ..Default::default()
            },
        )?;
        edit.create_scene_binding(SceneBinding {
            id: Uuid::new_v4().to_string(),
            axes: vec![BindingAxis {
                id: Default::default(),
                samples: Default::default(),
                parameter_id: parameter_id.clone(),
                keys: vec![0., 1.],
            }],
            track: SceneTrack::Part {
                target_id: part_id.clone().into(),
                keyforms: vec![
                    PartKeyform {
                        samples: Default::default(),
                        keys: vec![0.],
                        draw_order: 0.,
                    },
                    PartKeyform {
                        samples: Default::default(),
                        keys: vec![1.],
                        draw_order: 1.,
                    },
                ],
            },
        })?;
        Ok(())
    })?;
    let receipt =
        crate::support::save_fixture(&mut session, &directory.path().join("scene.zipzi"))?;
    let document = Document::open(&receipt.path)?;
    let visual = &document.parameter_visuals()[&parameter_id];
    assert_eq!(
        visual.keys.iter().map(|key| key.value).collect::<Vec<_>>(),
        vec![0., 1.]
    );
    assert!(visual.keys.iter().all(|key| !key.selected));
    let part = ObjectRef::new(ObjectKind::Part, part_id);
    let selected = document.parameter_visuals_for_targets(std::slice::from_ref(&part));
    assert!(selected[&opacity].directly_related && selected[&opacity].matches_filter());
    assert!(selected[&opacity].keys.is_empty());
    assert!(
        selected[&parameter_id]
            .keys
            .iter()
            .all(|key| key.selected && !key.partial && key.targets == vec![part.clone()])
    );
    // Order belongs to the Part only. An opacity contribution resolves
    // to the real parameter and is addressable through either identity.
    let alias = ObjectRef::new(ObjectKind::Parameter, &opacity);
    assert!(
        !document.parameter_visuals_for_targets(std::slice::from_ref(&alias))[&parameter_id]
            .matches_filter()
    );
    let mut editor = support::editor_from_document(document);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &parameter_id)?;
    editor.execute(zipzi_editor_core::EditorCommand::SetPreviewParameter {
        parameter_id: parameter_id.clone(),
        value: 0.5,
    })?;
    let view = editor.document().unwrap().parameter_timeline().unwrap();
    editor.add_parameter_property(
        id,
        view.source(),
        &zipzi_editor_core::TimelineChannelId::Property(
            zipzi_core::function::PropertyKey::PartOpacity {
                part: part.id.clone(),
            },
        ),
    )?;
    let doc = editor.document().unwrap();
    let positions = |target| {
        doc.parameter_visuals_for_targets(&[target])[&parameter_id]
            .keys
            .iter()
            .filter(|key| key.selected)
            .map(|key| key.value)
            .collect::<Vec<_>>()
    };
    assert_eq!(positions(part), [0., 0.5, 1.]);
    assert_eq!(positions(alias), [0.5]);
    Ok(())
}

#[test]
fn batch_parameter_preview_is_atomic_and_updates_both_values() -> anyhow::Result<()> {
    let (mut document, _source) = support::sample_document_with_parameters(2)?;
    let before = document.parameters();
    assert!(
        document
            .set_preview_parameters(&[(before[0].id.clone(), 0.3), (before[1].id.clone(), 1.3)])
            .is_err()
    );
    assert_eq!(document.parameters(), before);

    document.set_preview_parameters(&[(before[0].id.clone(), 0.3), (before[1].id.clone(), 0.7)])?;
    let after = document.parameters();
    assert_eq!(after[0].value, 0.3);
    assert_eq!(after[1].value, 0.7);
    Ok(())
}

#[test]
fn blank_document_starts_clean_and_can_be_saved() -> anyhow::Result<()> {
    let mut document = Document::new_blank()?;
    assert!(document.path().is_none());
    assert!(document.layers().is_empty());
    assert!(document.selected_layer().is_none());
    assert_eq!(document.history_lengths(), (0, 0));
    assert!(!document.modified());
    let snapshot = document.snapshot()?;
    assert!(snapshot.viewport_frame.drawables.is_empty());
    assert!(snapshot.textures.is_empty());

    let output = tempfile::tempdir()?;
    let receipt = document.save(&output.path().join("blank.zipzi"))?;
    assert!(!document.modified());
    let mut reopened = Document::open(&receipt.path)?;
    assert!(reopened.layers().is_empty());
    assert!(reopened.snapshot()?.viewport_frame.drawables.is_empty());
    Ok(())
}

#[test]
fn sdk_imports_create_editable_documents_with_textures() -> anyhow::Result<()> {
    let sdk_root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let model3 = sdk_root.join("fixtures/external_v50/model.model3.json");
    let (mut model, notices) = Document::import_model3(&model3)?;
    assert!(!model.layers().is_empty());
    assert!(model.path().is_none());
    assert_no_selection(&model);
    assert_eq!(model.import_name(), Some("external_v50"));
    let imported_model = model.snapshot()?;
    assert!(!imported_model.textures.is_empty());
    let images: std::collections::HashSet<_> = imported_model
        .viewport_frame
        .drawables
        .iter()
        .map(|mesh| &mesh.texture_asset_id)
        .collect();
    assert_eq!(
        images.len(),
        imported_model.viewport_frame.drawables.len(),
        "Editor imports must receive independent Mesh artwork, not shared atlas pages"
    );
    assert!(!notices.is_empty()); // Missing optional model3 attachments are reported.
    let output = tempfile::tempdir()?;
    model.save(&output.path().join("model.zipzi"))?;
    assert!(!model.modified());

    let psd = sdk_root.join("crates/zipzi-psd/tests/fixtures/layered.psd");
    let (mut psd_document, notices) = Document::import_psd(&psd)?;
    assert!(!psd_document.layers().is_empty());
    assert!(psd_document.path().is_none());
    assert_no_selection(&psd_document);
    assert!(psd_document.modified());
    assert_eq!(psd_document.import_name(), Some("layered"));
    assert!(notices.is_empty());
    let imported = psd_document.snapshot()?;
    assert!(!imported.textures.is_empty());
    let layer = psd_document.layers()[0].id.clone();
    psd_document.select(&layer)?;
    psd_document.preview_name("Edited PSD layer")?;
    let destination = output.path().join("layers.zipzi");
    let receipt = psd_document.save(&destination)?;
    assert!(!psd_document.modified());
    assert_eq!(psd_document.history_lengths(), (1, 0));
    psd_document.undo()?;
    assert_eq!(psd_document.selected_layer().unwrap().name, "face");
    psd_document.redo()?;
    let mut reopened = Document::open(&receipt.path)?;
    assert_no_selection(&reopened);
    reopened.select(&layer)?;
    assert_eq!(reopened.selected_layer().unwrap().name, "Edited PSD layer");
    assert_eq!(
        reopened.snapshot()?.textures[0].rgba,
        imported.textures[0].rgba
    );
    Ok(())
}

#[test]
fn opacity_gesture_previews_then_commits_one_undo_step() -> anyhow::Result<()> {
    let (mut document, _source) = sample_document()?;
    let original = document.snapshot()?;
    let history = document.history_lengths();
    for opacity in [0.9, 0.7, 0.4] {
        document.preview_opacity(opacity)?;
    }
    assert_eq!(document.history_lengths(), history);
    assert_eq!(document.selected_layer().unwrap().opacity, 0.4);
    assert_eq!(
        document.snapshot()?.viewport_frame.drawables[0].opacity,
        0.4
    );
    assert_eq!(original.viewport_frame.drawables[0].opacity, 1.);
    document.finish_edit()?;
    assert_eq!(document.history_lengths(), (history.0 + 1, 0));
    document.undo()?;
    assert_eq!(document.selected_layer().unwrap().opacity, 1.);
    assert_eq!(document.snapshot()?.viewport_frame.drawables[0].opacity, 1.);
    document.redo()?;
    assert_eq!(document.selected_layer().unwrap().opacity, 0.4);
    Ok(())
}

#[test]
fn cancelled_and_unchanged_gestures_preserve_history_and_redo() -> anyhow::Result<()> {
    let (mut document, _source) = sample_document()?;
    document.set_object_visible(&document.context().selection.clone().unwrap(), false)?;
    document.undo()?;
    let history = document.history_lengths();
    document.preview_name("New name")?;
    document.cancel_edit();
    assert_eq!(document.selected_layer().unwrap().name, "Diamond");
    document.preview_opacity(0.25)?;
    document.preview_opacity(1.)?;
    document.finish_edit()?;
    assert_eq!(document.history_lengths(), history);
    assert!(document.preview_opacity(f32::NAN).is_err());
    assert_eq!(document.history_lengths(), history);
    document.redo()?;
    assert!(!document.selected_layer().unwrap().visible);
    Ok(())
}

#[test]
fn rename_and_visibility_are_real_model_edits() -> anyhow::Result<()> {
    let (mut document, _source) = sample_document()?;
    document.preview_name("Face")?;
    document.finish_edit()?;
    document.set_object_visible(&document.context().selection.clone().unwrap(), false)?;
    assert!(
        document
            .snapshot()?
            .viewport_frame
            .drawables
            .iter()
            .all(|drawable| !drawable.visible)
    );
    document.undo()?;
    assert!(document.selected_layer().unwrap().visible);
    document.undo()?;
    assert_eq!(document.selected_layer().unwrap().name, "Diamond");
    assert_eq!(document.history_lengths(), (0, 2));
    Ok(())
}

#[test]
fn project_round_trip_preserves_edits_and_copies_source_texture() -> anyhow::Result<()> {
    let output = tempfile::tempdir()?;
    let (mut document, source_fixture) = sample_document()?;
    document.preview_name("Saved face")?;
    document.finish_edit()?;
    document.preview_opacity(0.35)?;
    // Saving also commits an active gesture.
    let receipt = document.save(&output.path().join("model.zipzi"))?;
    assert!(!document.modified());
    let history = document.history_lengths();
    let snapshot = document.snapshot()?;
    let id = document.selected_id().unwrap().to_owned();
    document.select(&id)?;
    assert!(!document.modified());
    assert_eq!(document.history_lengths(), history);
    document.undo()?;
    assert!(document.modified());
    assert_eq!(document.selected_layer().unwrap().opacity, 1.);
    document.redo()?;
    document.save(&receipt.path)?;
    drop(document);
    drop(source_fixture); // Reopening must use the copied asset, not the test fixture.
    let mut reopened = Document::open(&receipt.path)?;
    assert_no_selection(&reopened);
    reopened.select(&id)?;
    assert_eq!(reopened.selected_layer().unwrap().name, "Saved face");
    assert_eq!(reopened.selected_layer().unwrap().opacity, 0.35);
    assert_eq!(reopened.history_lengths(), (0, 0));
    assert!(!reopened.modified());
    assert_eq!(
        reopened.snapshot()?.textures[0].rgba.as_ref(),
        &[100, 205, 230, 255]
    );
    assert_eq!(snapshot.viewport_frame.drawables[0].opacity, 0.35);
    assert_eq!(snapshot.textures[0].rgba.as_ref(), &[100, 205, 230, 255]);
    Ok(())
}

#[test]
fn failed_save_keeps_live_document_and_bad_open_does_not_require_replacing_it() -> anyhow::Result<()>
{
    let output = tempfile::tempdir()?;
    let (mut document, _source) = sample_document()?;
    let receipt = document.save(&output.path().join("existing"))?;
    let (mut other, _other_source) = sample_document()?;
    other.preview_name("Unsaved")?;
    other.finish_edit()?;
    let original_path = other.path().unwrap().to_path_buf();
    assert!(other.save(&receipt.path).is_err());
    assert!(other.modified());
    assert_eq!(other.path(), Some(original_path.as_path()));
    assert_eq!(other.selected_layer().unwrap().name, "Unsaved");
    let broken = output.path().join("broken.json");
    std::fs::write(&broken, b"not a project")?;
    assert!(Document::open(&broken).is_err());
    assert!(!document.modified());
    assert_eq!(document.snapshot()?.viewport_frame.drawables.len(), 1);
    Ok(())
}

#[test]
fn opening_multiple_layers_edits_only_the_selected_mesh() -> anyhow::Result<()> {
    use uuid::Uuid;
    use zipzi_core::Vec2;
    use zipzi_sdk::rectangle_mesh;

    let output = tempfile::tempdir()?;
    let (mut source_document, _source) = sample_document()?;
    let receipt = source_document.save(&output.path().join("multiple"))?;
    let mut session = crate::support::open_fixture(&receipt.path)?;
    let first = session.snapshot().document().mesh_order()[0].clone();
    let second = Uuid::new_v4().to_string();
    let mesh = rectangle_mesh(
        &second,
        "Second",
        &session.snapshot().document().asset_order()[0],
        Vec2::new(20., 20.),
        Vec2::new(80., 80.),
    )?;
    crate::support::publish_fixture(&mut session, "second layer", |edit| {
        crate::support::insert_fixture_mesh(edit, mesh)
    })?;
    crate::support::save_fixture(&mut session, &receipt.path)?;

    let mut document = Document::open(&receipt.path)?;
    assert_eq!(document.layers().len(), 2);
    assert_no_selection(&document);
    document.select(&second)?;
    document.preview_name("Edited second")?;
    document.preview_opacity(0.2)?; // Changing gesture commits the rename first.
    document.select(&first)?; // Changing selection commits the opacity gesture.
    assert_eq!(document.selected_layer().unwrap().name, "Diamond");
    assert_eq!(document.selected_layer().unwrap().opacity, 1.);
    assert_eq!(document.history_lengths(), (2, 0));
    let frame = document.snapshot()?;
    assert_eq!(
        frame
            .viewport_frame
            .drawables
            .iter()
            .find(|d| d.id == second)
            .unwrap()
            .opacity,
        0.2
    );
    document.save(&receipt.path)?;
    let mut reopened = Document::open(&receipt.path)?;
    reopened.select(&second)?;
    assert_eq!(reopened.selected_layer().unwrap().name, "Edited second");
    assert_eq!(reopened.selected_layer().unwrap().opacity, 0.2);
    Ok(())
}

fn assert_no_selection(document: &Document) {
    assert!(document.selected_id().is_none());
    assert!(document.selected_layer().is_none());
    assert!(document.context().selection.is_none());
    assert!(document.context().selections.is_empty());
    assert!(document.context().inspected.is_none());
}

#[test]
fn parts_and_deformer_trees_follow_their_distinct_parent_links() -> anyhow::Result<()> {
    use uuid::Uuid;
    use zipzi_core::{Part, Transform, Vec2, WarpTransform};

    let output = tempfile::tempdir()?;
    let (mut source, _texture) = support::sample_document_with_two_layers()?;
    let receipt = source.save(&output.path().join("trees"))?;
    let mut session = crate::support::open_fixture(&receipt.path)?;
    let mesh = session.snapshot().document().mesh_order()[0].clone();
    let unassigned_mesh = session.snapshot().document().mesh_order()[1].clone();
    let root_part = Uuid::new_v4().to_string();
    let child_part = Uuid::new_v4().to_string();
    let rotation = Uuid::new_v4().to_string();
    let warp = Uuid::new_v4().to_string();
    crate::support::publish_fixture(&mut session, "tree relationships", |edit| {
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: root_part.clone(),
                name: "Head".into(),
                ..Default::default()
            },
        )?;
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: child_part.clone(),
                parent_id: root_part.clone(),
                name: "Eye".into(),
                ..Default::default()
            },
        )?;
        edit.create_bone(
            Some(root_part.clone().into()),
            zipzi_core::skeleton::Bone {
                id: rotation.clone(),
                name: "Head turn".into(),
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
        )?;
        crate::support::insert_transform(
            edit,
            Transform {
                id: warp.clone(),
                name: "Eye bend".into(),
                part_id: Some(child_part.clone().into()),
                parent_id: zipzi_core::SpaceParentId::bone(rotation.clone()),
                warp: WarpTransform {
                    bezier: None,
                    rows: 1,
                    columns: 1,
                    quad: true,
                    points: vec![
                        Vec2::new(0., 0.),
                        Vec2::new(1., 0.),
                        Vec2::new(0., 1.),
                        Vec2::new(1., 1.),
                    ],
                },
                ..Default::default()
            },
        )?;
        crate::support::organize_mesh(edit, &mesh, &child_part)?;
        crate::support::reparent_local(edit, &mesh, &warp)?;
        Ok(())
    })?;
    crate::support::save_fixture(&mut session, &receipt.path)?;

    let document = Document::open(&receipt.path)?;
    let parts = document.part_tree();
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].id, root_part);
    assert_eq!(parts[0].kind, TreeNodeKind::Part);
    assert_eq!(parts[0].children[0].id, child_part);
    assert_eq!(parts[0].children[0].children[0].id, warp);
    assert_eq!(parts[0].children[0].children[1].id, mesh);
    assert_eq!(parts[0].children[1].id, rotation);
    assert_eq!(parts[1].kind, TreeNodeKind::Group);
    assert_eq!(parts[1].children[0].id, unassigned_mesh);

    let deformers = document.deformer_tree();
    assert_eq!(deformers.len(), 2);
    assert_eq!(deformers[0].id, rotation);
    assert_eq!(
        deformers[0].kind,
        TreeNodeKind::Skeletal(zipzi_editor_core::ObjectKind::Bone)
    );
    assert_eq!(deformers[0].children[0].id, warp);
    assert_eq!(deformers[0].children[0].kind, TreeNodeKind::WarpDeformer);
    assert_eq!(deformers[0].children[0].children[0].id, mesh);
    assert_eq!(deformers[1].kind, TreeNodeKind::Group);
    assert_eq!(deformers[1].children[0].id, unassigned_mesh);
    Ok(())
}

#[test]
fn key_coverage_distinguishes_partial_selection_from_unselected_targets() -> anyhow::Result<()> {
    let (document, _assets) = support::sample_document_with_bound_and_unbound_layers()?;
    let ids: Vec<_> = document
        .layers()
        .iter()
        .map(|layer| ObjectRef::new(ObjectKind::Mesh, &layer.id))
        .collect();
    let parameter = document.parameters().remove(0);
    let visuals = document.parameter_visuals_for_targets(&ids);
    for key in &visuals[&parameter.id].keys {
        assert!(key.selected && key.partial);
        assert_eq!(key.targets.len(), 1);
    }
    let bound = visuals[&parameter.id].keys[0].targets[0].clone();
    let unbound = ids.into_iter().find(|id| id != &bound).unwrap();
    let visuals = document.parameter_visuals_for_targets(&[unbound]);
    assert!(
        visuals[&parameter.id]
            .keys
            .iter()
            .all(|key| !key.selected && !key.partial)
    );
    // Duplicate IDs in a selection must not incorrectly create partial coverage.
    let visuals = document.parameter_visuals_for_targets(&[bound.clone(), bound]);
    assert!(
        visuals[&parameter.id]
            .keys
            .iter()
            .all(|key| key.selected && !key.partial)
    );
    Ok(())
}

#[test]
fn unused_blend_key_table_does_not_claim_bound_keyforms() -> anyhow::Result<()> {
    use uuid::Uuid;
    use zipzi_core::{BlendShapeKeyTable, Canvas, Parameter, ParameterKind, Vec2};
    let assets = tempfile::tempdir()?;
    let parameter_id = Uuid::new_v4().to_string();
    let mut session = crate::support::fixture_session(
        &Uuid::new_v4().to_string(),
        Canvas::new(256., 256., Vec2::new(0., 0.), 1.),
    )?;
    crate::support::publish_fixture(&mut session, "Unused blend table", |edit| {
        edit.create_parameter(Parameter {
            id: parameter_id.clone(),
            kind: ParameterKind::BlendShape,
            minimum: 0.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })?;
        crate::support::insert_blend_table(
            edit,
            BlendShapeKeyTable {
                samples: Default::default(),
                base_sample_id: Default::default(),
                id: Uuid::new_v4().to_string(),
                parameter_id: parameter_id.clone(),
                keys: vec![0., 1.],
                base_key_idx: 0,
            },
        )?;
        Ok(())
    })?;
    let saved = crate::support::save_fixture(&mut session, &assets.path().join("unused.zipzi"))?;
    let doc = Document::open(&saved.path)?;
    assert!(doc.parameter_visuals()[&parameter_id].keys.is_empty());
    Ok(())
}

#[test]
fn draw_order_nudge_respects_selection_locks_bounds_and_document_switch() -> anyhow::Result<()> {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut doc, _assets) = support::sample_document_with_two_layers()?;
    let meshes: Vec<_> = doc
        .skeletal_document()
        .mesh_order()
        .iter()
        .map(|id| ObjectRef::new(ObjectKind::Mesh, id))
        .collect();
    let target = meshes[0].clone();
    doc.set_object_property(&target, "draw_order", 32756.into())?;
    doc.select_objects(meshes)?;
    let mut editor = support::editor_from_document(doc);
    assert!(editor.begin_draw_order_nudge(10)?.is_none());
    editor.execute(zipzi_editor_core::EditorCommand::SelectObject(
        target.clone(),
    ))?;
    let origin = editor.active_id().unwrap();
    let mut held = editor.begin_draw_order_nudge(10)?.unwrap();
    assert!(!held.advance(&mut editor, 10)?);
    editor.finish_property_edit(&held.token)?;
    let history = editor.document().unwrap().history_lengths();
    assert!(editor.begin_draw_order_nudge(10)?.is_none());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    let held = editor.begin_draw_order_nudge(-10)?.unwrap();
    editor.new_document()?;
    editor.activate(origin)?;
    assert!(!editor.property_edit_owned(&held.token));
    let doc = editor.document().unwrap();
    assert_eq!(
        doc.skeletal_document().mesh(&target.id).unwrap().draw_order,
        Some(32766.)
    );
    assert_eq!(doc.history_lengths(), history);
    editor.execute(zipzi_editor_core::EditorCommand::SetObjectsLocked {
        objects: vec![target],
        locked: true,
    })?;
    assert!(editor.begin_draw_order_nudge(-10)?.is_none());
    Ok(())
}

#[test]
fn active_binding_keeps_partial_coverage_in_multi_selection() -> anyhow::Result<()> {
    use zipzi_editor_core::{ObjectKind, ObjectRef};
    let (mut doc, _assets) = support::sample_document_with_bound_and_unbound_layers()?;
    let parameter = doc.parameters().remove(0);
    let binding = doc.object_index().parameter(&parameter.id).regular[0].clone();
    doc.open_binding(binding.clone())?;
    let primary = doc.context().selection.clone().unwrap();
    let other = doc
        .layers()
        .into_iter()
        .find(|l| l.id != primary.id)
        .unwrap();
    let secondary = ObjectRef::new(ObjectKind::Mesh, other.id);
    doc.select_objects(vec![secondary.clone(), primary.clone()])?;
    assert_eq!(doc.context().active_binding.as_ref(), Some(&binding));
    let first = doc.parameter_visuals();
    assert!(!first[&parameter.id].keys.is_empty());
    assert!(
        first[&parameter.id]
            .keys
            .iter()
            .all(|k| k.selected && k.partial)
    );
    doc.select_objects(vec![primary, secondary])?;
    assert_eq!(doc.context().active_binding, None);
    assert_eq!(first, doc.parameter_visuals());
    Ok(())
}

#[test]
fn parameter_relations_offscreen_keeps_sparse_slot_pairs() -> anyhow::Result<()> {
    use uuid::Uuid;
    use zipzi_core::{
        BindingAxis, Canvas, Offscreen, OffscreenKeyform, Parameter, Part, PartKeyform,
        SceneBinding, SceneTrack, Vec2,
    };
    let id = || Uuid::new_v4().to_string();
    let (x, y, part, os) = (id(), id(), id(), id());
    let dir = tempfile::tempdir()?;
    let mut session =
        support::fixture_session(&id(), Canvas::new(256., 256., Vec2::default(), 1.))?;
    support::publish_fixture(&mut session, "Sparse compositing", |edit| {
        for axis in [&x, &y] {
            edit.create_parameter(Parameter {
                id: axis.clone(),
                runtime_id: axis.clone(),
                ..Default::default()
            })?;
        }
        support::insert_fixture_part(
            edit,
            Part {
                id: part.clone(),
                runtime_id: part.clone(),
                ..Default::default()
            },
        )?;
        edit.create_scene_binding(SceneBinding {
            id: id(),
            axes: [&x, &y]
                .map(|axis| BindingAxis {
                    parameter_id: axis.clone(),
                    keys: vec![0., 1.],
                    id: Default::default(),
                    samples: Default::default(),
                })
                .into(),
            track: SceneTrack::Part {
                target_id: part.clone().into(),
                keyforms: (0..4)
                    .map(|i| PartKeyform {
                        keys: vec![(i % 2) as f32, (i / 2) as f32],
                        samples: vec![],
                        draw_order: i as f32,
                    })
                    .collect(),
            },
        })?;
        support::insert_offscreen(
            edit,
            Offscreen {
                id: os.clone(),
                runtime_id: os.clone(),
                name: "Layer".into(),
                enabled: true,
                part_id: part.clone(),
                masks: vec![],
                flags: 0,
                blend_mode: 0,
                part_keyform_indices: vec![0, -1, -1, 0],
                keyforms: vec![OffscreenKeyform {
                    opacity: 0.5,
                    ..Default::default()
                }],
            },
        )?;
        Ok(())
    })?;
    let path = support::save_fixture(&mut session, &dir.path().join("sparse.zipzi"))?.path;
    let mut doc = Document::open(&path)?;
    doc.open_parameter_timeline(&x)?;
    for (value, expected) in [
        (0., vec![true, false]),
        (0.5, vec![false, false]),
        (1., vec![false, true]),
    ] {
        doc.set_preview_parameter(&y, value)?;
        let axis = doc.parameter_timeline().unwrap();
        assert_eq!(
            axis.mapped_samples(&doc.skeletal_document(), &axis.shared[0]),
            Some(expected)
        );
    }
    let marks = doc.parameter_visuals_for_targets(&[ObjectRef::new(ObjectKind::Offscreen, os)]);
    assert!(marks[&x].directly_related && marks[&y].directly_related);
    let pad = marks[&x].joint_keys(&marks[&y]);
    assert_eq!(pad.len(), 4);
    assert!(pad.iter().all(|k| k.selected == (k.x == k.y)));
    Ok(())
}
