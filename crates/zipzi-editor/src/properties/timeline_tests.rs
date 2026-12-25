//! Shared-form acceptance for transient animation selections.
use super::*;
use form::{PropertyForm, PropertyForms};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::{EditorCommand, LayoutTemplate, TimelineCommand};

fn fixture() -> (Editor, tempfile::TempDir) {
    let (document, assets) = crate::test_fixture::animation_document().unwrap();
    let mut editor = Editor::from_document(document);
    editor.set_workspace(LayoutTemplate::Animation).unwrap();
    let document = editor.active_id().unwrap();
    let motion = editor.document().unwrap().animation_catalog().motions[0]
        .selection
        .clone();
    editor.select_motion(document, motion).unwrap();
    (editor, assets)
}

#[test]
fn mesh_inspector_selects_a_vertex_and_writes_from_an_empty_motion() {
    let (mut editor, _assets) = fixture();
    let document = editor.active_id().unwrap();
    let clip = editor.create_timeline_motion(document).unwrap();
    let model = editor.document().unwrap().skeletal_document();
    let mesh = model.mesh(&model.mesh_order()[0]).unwrap();
    let row = zipzi_editor_core::TimelineRowId::Channel(
        zipzi_editor_core::TimelineChannelId::Property(StateProperty::MeshGeometry {
            mesh: mesh.id.clone(),
        }),
    );
    let vertex = mesh.vertex_ids[1];
    editor.seek_timeline(document, 0.5).unwrap();
    editor
        .inspect_animation_resource(document, ObjectRef::new(ObjectKind::Mesh, &mesh.id))
        .unwrap();
    let initial = target(&editor).unwrap();
    assert!(initial.editable(&editor));
    let choices = initial
        .timeline()
        .unwrap()
        .choices(editor.document().unwrap(), timeline::MESH_VERTEX.key)
        .unwrap();
    assert!(
        choices
            .iter()
            .any(|choice| choice.value == vertex.to_string())
    );

    let mut form = PropertyForm::default();
    form.sync_definition(
        initial.definition(&editor),
        initial.values(&editor).unwrap(),
    );
    form.set_value(
        &timeline::MESH_VERTEX,
        PropertyValue::Text(vertex.to_string()),
    );
    let select = form
        .patch(initial.object.kind, timeline::MESH_VERTEX.key)
        .unwrap();
    let history = editor.document().unwrap().history_lengths();
    initial.commit(&mut editor, select).unwrap();
    assert_eq!(editor.document().unwrap().history_lengths(), history);

    let selected = target(&editor).unwrap();
    let values = selected.values(&editor).unwrap();
    assert_eq!(
        values[&timeline::MESH_VERTEX.key],
        PropertyValue::Text(vertex.to_string())
    );
    let position = values[&timeline::MESH_X.key].number().unwrap();
    form.sync_definition(selected.definition(&editor), values);
    form.set_value(
        &timeline::MESH_X,
        PropertyValue::Float(position as f32 + 2.),
    );
    let patch = form
        .patch(selected.object.kind, timeline::MESH_X.key)
        .unwrap();
    let token = begin_edit(&mut editor, &selected, timeline::MESH_X, &patch).unwrap();
    update_edit(&mut editor, &token, &patch).unwrap();
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .rows
            .iter()
            .any(|r| r.id == row && r.keys.len() == 1)
    );
    assert!(
        editor
            .document()
            .unwrap()
            .motion_definition(&clip)
            .unwrap()
            .skeletal
            .is_none()
    );
    token.cancel(&mut editor);
    assert!(editor.timeline_projection().unwrap().tracks.is_empty());

    let selected = target(&editor).unwrap();
    selected.commit(&mut editor, patch).unwrap();
    editor.inspect_timeline_selection(document).unwrap();
    let projection = editor.timeline_projection().unwrap();
    let reference = projection.rows.iter().find(|r| r.id == row).unwrap().keys[0].clone();
    editor
        .reveal_timeline_keys(document, std::slice::from_ref(&reference))
        .unwrap();
    let key_target = target(&editor).unwrap();
    let values = key_target.values(&editor).unwrap();
    assert_eq!(
        values[&timeline::MESH_X.key],
        PropertyValue::Float(position as f32 + 2.)
    );
    assert_eq!(values[&timeline::TIME.key], PropertyValue::Float(0.5));
    assert!(
        !key_target
            .definition(&editor)
            .fields
            .iter()
            .any(|spec| spec.binding.key == timeline::INTERPOLATION.key)
    );
}
fn select_key(editor: &mut Editor) -> zipzi_editor_core::TimelineKeyRef {
    let projection = editor.timeline_projection().unwrap();
    let key = projection.tracks.values().next().unwrap().keys[0]
        .reference
        .clone();
    editor
        .reveal_timeline_keys(editor.active_id().unwrap(), std::slice::from_ref(&key))
        .unwrap();
    key
}

#[test]
fn key_inspector_links_a_curve_and_can_restore_the_previous_source() {
    let (mut editor, _assets) = fixture();
    let key = select_key(&mut editor);
    let set_source = |editor: &mut Editor, source: String| {
        let target = target(editor).unwrap();
        let mut form = PropertyForm::default();
        form.sync_definition(target.definition(editor), target.values(editor).unwrap());
        form.set_value(&timeline::CURVE_SOURCE, PropertyValue::Text(source));
        let patch = form
            .patch(ObjectKind::Motion, timeline::CURVE_SOURCE.key)
            .unwrap();
        target.commit(editor, patch).unwrap();
    };
    let current = target(&editor).unwrap();
    let choices = current
        .timeline()
        .unwrap()
        .choices(editor.document().unwrap(), timeline::CURVE_SOURCE.key)
        .unwrap();
    assert_eq!(choices.len(), 2);
    let peer = choices[1].value.clone();
    set_source(&mut editor, peer.clone());
    let state = |editor: &Editor| editor.document().unwrap().skeletal_document();
    assert_eq!(
        state(&editor).motion_curve_peer(&key.track_id),
        Some(peer.as_str())
    );
    select_key(&mut editor);
    assert_eq!(
        target(&editor).unwrap().values(&editor).unwrap()[&timeline::CURVE_SOURCE.key],
        PropertyValue::Text(peer.clone())
    );
    let rows = timeline::details(&target(&editor).unwrap(), &editor);
    assert!(
        rows.iter()
            .any(|row| matches!(row, DetailRow::Value {value, ..}
        if value.contains("Once") && value.contains("Loop")))
    );
    set_source(&mut editor, choices[0].value.clone());
    assert_eq!(state(&editor).motion_curve_peer(&key.track_id), None);
    editor.execute(EditorCommand::Undo).unwrap();
    assert_eq!(
        state(&editor).motion_curve_peer(&key.track_id),
        Some(peer.as_str())
    );
    editor.execute(EditorCommand::Undo).unwrap();
    assert_eq!(state(&editor).motion_curve_peer(&key.track_id), None);
    assert_eq!(select_key(&mut editor), key);
}

#[test]
fn interval_form_preserves_mixed_fields_and_previews_integer_n_and_explicit_handles() {
    use zipzi_contract::{
        kernel_commands::MotionInterpolation,
        motion_curve::{MotionEasingPreset, MotionFrameStep},
    };
    let (mut editor, _assets) = fixture();
    let key = select_key(&mut editor);
    let apply = |editor: &mut Editor, spec: PropertySpec, value: PropertyValue| {
        let target = target(editor).unwrap();
        let mut form = PropertyForm::default();
        form.sync_definition(target.definition(editor), target.values(editor).unwrap());
        form.set_value(&spec, value);
        let patch = form.patch(ObjectKind::Motion, spec.key).unwrap();
        target.commit(editor, patch)
    };
    apply(
        &mut editor,
        timeline::INTERPOLATION,
        PropertyValue::Text("auto_smooth".into()),
    )
    .unwrap();
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .outgoing,
        Some(MotionInterpolation::AutoSmooth)
    );
    apply(
        &mut editor,
        timeline::INTERPOLATION,
        PropertyValue::Text("bezier".into()),
    )
    .unwrap();
    apply(
        &mut editor,
        timeline::PRESET,
        PropertyValue::Text("cubic_out".into()),
    )
    .unwrap();
    apply(&mut editor, timeline::FRAME_STEP, PropertyValue::Double(7.)).unwrap();
    let target = target(&editor).unwrap();
    let definition = target.definition(&editor);
    for spec in definition.fields.iter().filter(|f| {
        ![
            timeline::TIME.key,
            timeline::VALUE.key,
            timeline::CURVE_SOURCE.key,
        ]
        .contains(&f.binding.key)
    }) {
        assert_eq!(spec.section, Some("timeline.interval_curve"));
    }
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .preset,
        Some(MotionEasingPreset::CubicOut)
    );
    assert!(
        apply(
            &mut editor,
            timeline::FRAME_STEP,
            PropertyValue::Double(2.5)
        )
        .is_err()
    );
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .frame_step,
        MotionFrameStep::EveryFrames { frames: 7 }
    );
    let target = super::target(&editor).unwrap();
    let mut form = PropertyForm::default();
    form.sync_definition(target.definition(&editor), target.values(&editor).unwrap());
    form.set_value(&timeline::FRAME_STEP, PropertyValue::Double(3.));
    let patch = form
        .patch(ObjectKind::Motion, timeline::FRAME_STEP.key)
        .unwrap();
    let token = begin_edit(&mut editor, &target, timeline::FRAME_STEP, &patch).unwrap();
    update_edit(&mut editor, &token, &patch).unwrap();
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .frame_step,
        MotionFrameStep::EveryFrames { frames: 3 }
    );
    token.cancel(&mut editor);
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .frame_step,
        MotionFrameStep::EveryFrames { frames: 7 }
    );
}

#[test]
fn explicit_resource_inspection_preserves_timeline_selection_and_time_navigation() {
    let (mut editor, _assets) = fixture();
    let document = editor.active_id().unwrap();
    let key = select_key(&mut editor);
    assert!(matches!(
        target(&editor).unwrap().timeline(),
        Some(timeline::TimelineTarget::Keys(_))
    ));
    let motion = ObjectRef::new(ObjectKind::Motion, &key.clip_id);
    editor
        .inspect_animation_resource(document, motion.clone())
        .unwrap();
    assert!(target(&editor).unwrap().timeline().is_none());
    assert!(editor.timeline_view().unwrap().keys.contains(&key));
    editor.seek_timeline(document, 0.5).unwrap();
    assert!(target(&editor).unwrap().timeline().is_none());
    assert_eq!(target(&editor).unwrap().object, motion);
    editor.inspect_timeline_selection(document).unwrap();
    assert!(matches!(
        target(&editor).unwrap().timeline(),
        Some(timeline::TimelineTarget::Keys(_))
    ));
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
}

#[test]
fn shared_form_previews_selection_values_and_rejects_stale_targets_and_releases() {
    let (mut editor, _assets) = fixture();
    let key = select_key(&mut editor);
    let target = target(&editor).unwrap();
    let original = target.values(&editor).unwrap()[&timeline::VALUE.key].clone();
    let mut form = PropertyForm::default();
    form.sync_definition(target.definition(&editor), target.values(&editor).unwrap());
    form.set_value(&timeline::VALUE, PropertyValue::Float(0.25));
    let patch = form.patch(ObjectKind::Motion, timeline::VALUE.key).unwrap();
    let token = begin_edit(&mut editor, &target, timeline::VALUE, &patch).unwrap();
    form.set_value(&timeline::TIME, PropertyValue::Float(0.5));
    let other = form.patch(ObjectKind::Motion, timeline::TIME.key).unwrap();
    assert!(update_edit(&mut editor, &token, &other).is_err());
    assert!(token.owned(&editor));
    update_edit(&mut editor, &token, &patch).unwrap();
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .value,
        0.25
    );
    assert_eq!(
        target.values(&editor).unwrap()[&timeline::VALUE.key],
        original
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    token.finish(&mut editor).unwrap();
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    editor.execute(EditorCommand::Undo).unwrap();
    let replacement = begin_edit(&mut editor, &target, timeline::VALUE, &patch).unwrap();
    token.cancel(&mut editor);
    assert!(replacement.owned(&editor));
    replacement.cancel(&mut editor);
    editor
        .inspect_animation_resource(editor.active_id().unwrap(), target.object.clone())
        .unwrap();
    assert!(target.commit(&mut editor, patch).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 1));
}

#[test]
fn duration_is_an_ordinary_property_and_does_not_retime_keys() {
    let (mut editor, _assets) = fixture();
    let original = editor.timeline_projection().unwrap();
    let key = original
        .tracks
        .values()
        .next()
        .unwrap()
        .keys
        .last()
        .unwrap()
        .reference
        .clone();
    let time = original.key(&key).unwrap().time;
    let target = target(&editor).unwrap();
    let mut forms = PropertyForms::default();
    forms.sync(
        &target,
        target.definition(&editor),
        target.values(&editor).unwrap(),
    );
    forms.entries.get_mut(&target).unwrap().set_value(
        &zipzi_editor_core::property::motion::DURATION,
        PropertyValue::Float(3.),
    );
    forms
        .commit(
            &mut editor,
            &target,
            zipzi_editor_core::property::motion::DURATION.key,
        )
        .unwrap();
    assert_eq!(editor.timeline_projection().unwrap().duration, 3.);
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .time,
        time
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    let document = editor.active_id().unwrap();
    editor
        .execute_timeline(document, TimelineCommand::ScaleTime(6.))
        .unwrap();
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .time,
        time * 2.
    );
}

#[test]
fn locked_neighbour_keeps_compatible_presets_in_the_interval_form() -> anyhow::Result<()> {
    use zipzi_contract::motion_curve::MotionEasingPreset;
    let (mut editor, _assets) = fixture();
    let document = editor.active_id().unwrap();
    let first = select_key(&mut editor);
    let p = editor.timeline_projection().unwrap();
    editor.seek_timeline(document, p.duration as f32 / 2.)?;
    editor.execute_timeline(
        document,
        TimelineCommand::InsertKey {
            channel: p.tracks[&first.track_id].channel.clone(),
            track_id: Some(first.track_id.clone()),
            selected_key: None,
        },
    )?;
    let p = editor.timeline_projection().unwrap();
    let keys = &p.tracks[&first.track_id].keys;
    editor.execute_timeline(
        document,
        TimelineCommand::EasingPreset {
            keys: vec![first.clone(), keys[1].reference.clone()],
            preset: MotionEasingPreset::CubicIn,
        },
    )?;
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    crate::test_fixture::publish_host(&host, client, session, "Lock terminal key", |commands| {
        let mut flags = commands.read_document()?.editor_state().clone();
        flags
            .objects
            .entry(keys[2].reference.key_id.clone())
            .or_default()
            .locked = true;
        commands.replace_editor_state(flags)
    })?;
    editor.sync_runtime()?;
    editor.reveal_timeline_keys(document, std::slice::from_ref(&first))?;
    let t = target(&editor).unwrap();
    let definition = t.definition(&editor);
    let preset = definition
        .fields
        .iter()
        .find(|field| field.binding.key == timeline::PRESET.key)
        .unwrap();
    assert!(!preset.binding.readonly);
    let choices = preset.choices.unwrap()(editor.document().unwrap());
    assert!(choices.iter().any(|choice| choice.value == "cubic_out"));
    assert!(!choices.iter().any(|choice| choice.value == "ease"));
    let mut form = PropertyForm::default();
    form.sync_definition(definition, t.values(&editor)?);
    form.set_value(&timeline::PRESET, PropertyValue::Text("cubic_out".into()));
    t.commit(
        &mut editor,
        form.patch(ObjectKind::Motion, timeline::PRESET.key)
            .unwrap(),
    )?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&first)
            .unwrap()
            .preset,
        Some(MotionEasingPreset::CubicOut)
    );
    Ok(())
}
