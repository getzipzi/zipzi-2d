//! Frozen v48 inputs, opened through the same document and commands as the Editor.
use super::support;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::*;

fn open_v48(name: &str) -> anyhow::Result<(Document, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/legacy")
        .join(format!("{name}-v48.zipzi"));
    let path = dir.path().join("source.zipzi");
    std::fs::copy(src, &path)?;
    let doc = Document::open(&path)?;
    assert_eq!(doc.history_lengths(), (0, 0));
    Ok((doc, dir))
}

fn save_reopen(editor: &mut Editor, dir: &tempfile::TempDir) -> anyhow::Result<Document> {
    let task = editor.prepare_save(
        editor.active_id().unwrap(),
        &dir.path().join("edited.zipzi"),
        false,
    )?;
    let saved = editor.finish_save(&mut task.run())?;
    Document::open(&saved.path)
}

#[test]
fn nearby_part_preserves_the_inserted_sample_id() -> anyhow::Result<()> {
    let (mut doc, dir) = open_v48("nearby")?;
    let part = support::object(ObjectKind::Part, 102);
    let parameter = doc.parameters()[0].id.clone();
    let binding = doc.ordinary_binding(&part).unwrap().reference;
    let expected = PropertyScope::DeformerKeyform {
        binding: binding.id.clone(),
        samples: vec!["88946933-592a-4292-b932-f206e34ddbd4".into()],
    };
    doc.set_preview_parameter(&parameter, 0.0000005)?;
    assert_eq!(doc.property_scope(&part), expected);
    let before = doc.skeletal_document();
    doc.set_object_property(&part, "draw_order", serde_json::json!(12.))?;
    let after = doc.skeletal_document();
    let original = before.part_grid(&binding.id).unwrap();
    let edited = after.part_grid(&binding.id).unwrap();
    assert_eq!(original.call, edited.call);
    assert_eq!(original.definition.table.axes, edited.definition.table.axes);
    let mut expected_grid = original.clone();
    let row = &mut expected_grid.definition.table.rows[1];
    assert_eq!(row.samples, ["88946933-592a-4292-b932-f206e34ddbd4"]);
    row.draw_order = 12.;
    assert_eq!(*edited, expected_grid);
    doc.undo()?;
    assert_eq!(
        doc.skeletal_document().part_grid(&binding.id),
        Some(original)
    );
    doc.redo()?;
    assert_eq!(doc.skeletal_document().part_grid(&binding.id), Some(edited));
    let saved = doc.save(&dir.path().join("edited.zipzi"))?;
    let mut reopened = Document::open(&saved.path)?;
    assert_eq!(
        reopened.skeletal_document().part_grid(&binding.id),
        Some(edited)
    );
    reopened.set_preview_parameter(&parameter, 0.0000005)?;
    assert_eq!(reopened.property_scope(&part), expected);
    assert_eq!(reopened.ordinary_part_draw_order(&binding)?, 12.);
    reopened.set_preview_parameter(&parameter, 0.)?;
    assert_eq!(reopened.ordinary_part_draw_order(&binding)?, 0.);
    Ok(())
}

#[test]
fn remesh_changes_only_one_user_of_a_shared_blend_table() -> anyhow::Result<()> {
    use zipzi_core::DeltaKeyforms;
    let (doc, dir) = open_v48("shared-table")?;
    let before = doc.skeletal_document();
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    let target = ObjectRef::new(ObjectKind::Mesh, id(902));
    let old_grid = before.mesh_shape_for_target(&target.id).unwrap();
    let other = before
        .blend_binding_order()
        .iter()
        .find(|b| **b != id(908))
        .unwrap();
    let mut editor = support::editor_from_document(doc);
    let grid = |editor: &Editor, rows| EditorCommand::GenerateMeshGrid {
        object: target.clone(),
        options: MeshGridOptions { columns: 4, rows },
        expected_revision: editor.document().unwrap().mesh_generation_revision(),
    };
    assert!(editor.execute(grid(&editor, 3)).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh_shape_for_target(&target.id),
        Some(old_grid)
    );
    editor.execute(grid(&editor, 4))?;
    let transferred = editor.document().unwrap().skeletal_document();
    let new_grid = transferred.mesh_shape_for_target(&target.id).unwrap();
    assert_eq!(new_grid.call, old_grid.call);
    assert_eq!(new_grid.definition.axes, old_grid.definition.axes);
    let zipzi_core::function::Column::Positions { vertex_ids, values } =
        &new_grid.definition.outputs["positions"]
    else {
        panic!()
    };
    assert_eq!(
        **vertex_ids,
        transferred.mesh(&target.id).unwrap().vertex_ids
    );
    assert_eq!(vertex_ids.len(), 25);
    assert_eq!(values[1][12], zipzi_core::Vec2::new(138., 133.));
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh(&target.id),
        before.mesh(&target.id)
    );
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh_shape_for_target(&target.id),
        Some(old_grid)
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .mesh_shape_for_target(&target.id),
        Some(new_grid)
    );
    let after = save_reopen(&mut editor, &dir)?.skeletal_document();
    assert_eq!(after.mesh_shape_for_target(&target.id), Some(new_grid));
    let shared = after.weight_function(&id(907)).unwrap();
    assert_eq!(before.weight_function(&id(907)), Some(shared));
    assert_eq!(after.delta_function(other), before.delta_function(other));
    let remeshed = after.delta_function(&id(908)).unwrap();
    assert_eq!(remeshed.call, before.delta_function(&id(908)).unwrap().call);
    assert_eq!(
        remeshed.call.weights.as_ref().unwrap().table.as_deref(),
        Some(shared.call.id.as_str())
    );
    assert_eq!(
        after
            .delta_function(other)
            .unwrap()
            .call
            .weights
            .as_ref()
            .unwrap()
            .table
            .as_deref(),
        Some(shared.call.id.as_str())
    );
    assert_eq!(transferred.delta_function(&id(908)), Some(remeshed));
    let binding = after.blend_binding(&id(908)).unwrap();
    assert_eq!(remeshed.definition.rows, binding.keyforms);
    assert_eq!(binding.key_table_id, id(907));
    assert_eq!(after.blend_binding(other), before.blend_binding(other));
    assert_eq!(
        after.blend_binding(other).unwrap().key_table_id,
        binding.key_table_id
    );
    assert_eq!(
        after.blend_key_table(&id(907)),
        before.blend_key_table(&id(907))
    );
    let DeltaKeyforms::Mesh(forms) = &binding.keyforms else {
        panic!("expected Mesh deltas")
    };
    assert_eq!(forms[1].positions.len(), 25);
    assert_eq!(forms[1].positions[12], zipzi_core::Vec2::new(2., 3.));
    let ordinary = after.binding_for_mesh(&target.id).unwrap();
    assert_eq!(
        ordinary.columns.positions(1).unwrap()[12],
        zipzi_core::Vec2::new(138., 133.)
    );
    assert_eq!(after.glue(&id(910)).unwrap().pairs[0].vertex_a, Some(0));
    Ok(())
}

fn blink_editor(doc: Document) -> anyhow::Result<Editor> {
    let selection = doc.motion_resources()[0].selection.clone();
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 256.,
        height: 256.,
        scale_factor: 1.,
    });
    editor.resume_function(editor.active_id().unwrap())?;
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
    editor.select_motion(id, selection)?;
    editor.seek_timeline(id, 0.5)?;
    Ok(editor)
}

#[test]
fn blink_separates_shape_edits_from_motion_keys() -> anyhow::Result<()> {
    let (mut doc, dir) = open_v48("blink")?;
    let layer = |name| {
        doc.layers()
            .iter()
            .find(|m| m.name == name)
            .unwrap()
            .id
            .clone()
    };
    let lid = ObjectRef::new(ObjectKind::Mesh, layer("Lid"));
    let lash = layer("Lash");
    let parameter = doc.parameters()[0].id.clone();
    let clip = doc.motion_resources()[0].selection.clip_id.clone();
    let opacity = |scene: &SceneSnapshot| {
        let get = |id: &str| {
            scene
                .runtime_frame
                .drawables
                .iter()
                .find(|m| m.id == id)
                .unwrap()
                .opacity
        };
        [get(&lid.id), get(&lash)]
    };
    doc.select_object(lid.clone())?;
    doc.set_preview_parameter(&parameter, 0.5)?;
    assert_eq!(doc.history_lengths(), (0, 0));
    assert_eq!(doc.property_scope(&lid), PropertyScope::Interpolated);
    assert_eq!(opacity(&doc.snapshot()?), [0.5, 0.5]);
    doc.edit_selected_parameter_keyforms(&parameter, ParameterKeyformAction::AddCurrent)?;
    assert_eq!(opacity(&doc.snapshot()?), [0.5, 0.5]);
    doc.set_object_property(&lid, "appearance.opacity", serde_json::json!(0.2))?;
    assert_eq!(opacity(&doc.snapshot()?), [0.2, 0.5]);
    let shape = doc.property_scope(&lid);
    let mut editor = blink_editor(doc)?;
    let id = editor.active_id().unwrap();
    let channel = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: parameter.clone(),
    });
    let mut evaluator = AnimationEvaluator::default();
    let mut at_head = |editor: &mut Editor| -> anyhow::Result<_> {
        let frame = evaluator.evaluate(&editor.animation_request().unwrap(), |_, _| true)?;
        Ok((frame.snapshot.parameters[&parameter], opacity(&frame.scene)))
    };
    assert_eq!(at_head(&mut editor)?, (0.5, [0.2, 0.5]));
    let command = editor.toggle_motion_key(&channel, None)?;
    editor.execute_timeline(id, command)?;
    let middle = |editor: &Editor| {
        let motion = editor.document().unwrap().motion_definition(&clip).unwrap();
        assert_eq!(motion.tracks.len(), 1);
        let track = &motion.tracks[0];
        assert_eq!(
            track.keys().map(|k| k.time).collect::<Vec<_>>(),
            [0., 0.5, 1.]
        );
        let key = track.keys().nth(1).unwrap();
        let state = editor.document().unwrap().skeletal_document();
        let source = state.motion_source(&clip).unwrap();
        let usage = source.tracks.get(&track.id).unwrap();
        assert_eq!(&usage.curve().unwrap().segments[0].end, key);
        (
            track.id.clone(),
            key.id.clone(),
            key.value,
            usage.call.function_id.clone(),
        )
    };
    let inserted = middle(&editor);
    assert_eq!(inserted.2, 0.5);
    editor.execute_timeline(
        id,
        TimelineCommand::WriteValue {
            channel,
            track_id: Some(inserted.0.clone()),
            selected_key: None,
            value: 1.,
        },
    )?;
    let changed = middle(&editor);
    assert_eq!(
        (&changed.0, &changed.1, changed.2),
        (&inserted.0, &inserted.1, 1.)
    );
    assert_eq!(changed.3, inserted.3);
    assert_eq!(at_head(&mut editor)?, (1., [0., 0.]));
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(middle(&editor), inserted);
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(middle(&editor), changed);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(middle(&editor), inserted);
    assert_eq!(at_head(&mut editor)?, (0.5, [0.2, 0.5]));
    let mut reopened = save_reopen(&mut editor, &dir)?;
    reopened.set_preview_parameter(&parameter, 0.5)?;
    assert_eq!(reopened.property_scope(&lid), shape);
    let mut reopened = blink_editor(reopened)?;
    assert_eq!(middle(&reopened), inserted);
    assert_eq!(at_head(&mut reopened)?, (0.5, [0.2, 0.5]));
    Ok(())
}
