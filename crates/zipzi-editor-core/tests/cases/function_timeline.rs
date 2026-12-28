use super::support;
use std::sync::Arc;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::*;

const IDLE: &str = "440fc326-bb8d-4cb9-a885-becc3f56bca9";
const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
const LID: &str = "54000000-0000-4000-8000-000000000022";
const BLINK: &str = "54000000-0000-4000-8000-000000000003";
const X: &str = "54000000-0000-0000-0000-000000000001";
const Y: &str = "54000000-0000-0000-0000-000000000002";

fn open(name: &str) -> anyhow::Result<(Document, tempfile::TempDir)> {
    open_fixture(&format!("{name}-v53"))
}

fn open_fixture(name: &str) -> anyhow::Result<(Document, tempfile::TempDir)> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("original.zipzi");
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("../../fixtures/function/calls/{name}.zipzi")),
        &path,
    )?;
    let doc = Document::open(&path)?;
    assert_eq!(doc.history_lengths(), (0, 0));
    Ok((doc, dir))
}

#[test]
fn shared_time_sources_and_public_input_views_have_separate_identities() -> anyhow::Result<()> {
    for name in ["single", "shared", "cat"] {
        let (mut doc, _dir) = open(name)?;
        let model = doc.skeletal_document();
        for id in model.motion_order() {
            let p = TimelineProjection::new(&doc, id)?;
            let s = model.motion_source(id).unwrap();
            assert_eq!(p.context.instance.as_ref(), Some(id));
            assert_eq!(p.context.definition, s.function_id);
            assert_eq!(p.context.axis, s.time);
            assert!(p.context.path.is_empty());
        }
        let id = &model.parameter_order()[0];
        doc.open_parameter_timeline(id)?;
        let p = doc.parameter_timeline().unwrap();
        assert_eq!(p.context.axis.id, *id);
        assert!(p.rows.len() >= 2);
        assert_ne!(p.rows[0].definition, p.rows[1].definition);
        assert_eq!(doc.history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn both_slices_share_one_cell_and_one_publication() -> anyhow::Result<()> {
    let (mut doc, dir) = open("face")?;
    let original = doc.skeletal_document();
    let id = &original.binding_order()[0];
    let before = original.mesh_shape(id).unwrap();
    doc.open_parameter_timeline(X)?;
    let x = doc.parameter_timeline().unwrap();
    let target = x.rows[0].target.clone();
    assert_eq!(x.value_at(0.25), -15.);
    assert_eq!(x.value_at(0.751), 15.06);
    assert!(!x.interpolated_slice(0));
    doc.select_object(target.clone())?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    assert_eq!(doc.snapshot()?.runtime_frame.drawables[0].opacity, 0.75);
    assert_eq!(doc.property_scope(&target), PropertyScope::Interpolated);
    let at = doc.parameter_timeline().unwrap();
    assert!(Arc::ptr_eq(&x.rows, &at.rows));
    assert_eq!(at.context.fixed[Y], 15.);
    assert!(at.interpolated_slice(0));
    let cancelled = at.cell(at.selected.unwrap()).unwrap();
    assert_eq!((cancelled.row().size, cancelled.new_size()), (9, 16));
    doc.open_parameter_timeline(Y)?;
    doc.open_parameter_timeline(X)?;
    assert!(doc.write_grid_cell(&cancelled, Some(0.25)).is_err());
    assert_eq!(doc.skeletal_document().mesh_shape(id), Some(before));
    let write = doc.parameter_timeline().unwrap().cell(0).unwrap();
    assert!(doc.write_grid_cell(&write, Some(f32::NAN)).is_err());
    assert_eq!(doc.history_lengths(), (0, 0));
    doc.write_grid_cell(&write, Some(0.25))?;
    assert!(doc.write_grid_cell(&write, Some(0.75)).is_err());
    let edited = doc.skeletal_document();
    let grid = edited.mesh_shape(id).unwrap();
    assert_eq!(grid.call, before.call);
    assert!(
        grid.definition
            .outputs
            .values()
            .all(|col| col.cells() == 16)
    );
    let old = original.binding(id).unwrap();
    let new = edited.binding(id).unwrap();
    let layout = zipzi_core::function::GridLayout::new(&old.axes);
    for i in 0..old.columns.len() {
        let samples = layout.sample_ids(i).unwrap();
        let j = zipzi_core::function::GridLayout::new(&new.axes)
            .column_slot(&samples)
            .unwrap();
        assert_eq!(old.columns.positions(i), new.columns.positions(j));
        assert_eq!(
            old.columns.appearance(i, Default::default()),
            new.columns.appearance(j, Default::default())
        );
        assert_eq!(old.columns.draw_order(i), new.columns.draw_order(j));
    }
    doc.open_parameter_timeline(Y)?;
    let y = doc.parameter_timeline().unwrap();
    assert_eq!(y.context.fixed[X], 15.);
    assert!(!y.interpolated_slice(0));
    let same = y.cell(0).unwrap();
    let samples = |p: &GridCellEdit| {
        p.coordinates()
            .iter()
            .map(|c| c.sample.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(samples(&write), samples(&same));
    assert_eq!(
        doc.property_scope(&target),
        PropertyScope::MeshCell {
            binding: id.clone(),
            samples: samples(&same)
        }
    );
    assert_eq!(doc.snapshot()?.runtime_frame.drawables[0].opacity, 0.25);
    doc.write_grid_cell(&same, None)?;
    assert_eq!(doc.history_lengths(), (1, 0));
    doc.undo()?;
    assert_eq!(doc.skeletal_document().mesh_shape(id), Some(before));
    assert_eq!(doc.snapshot()?.runtime_frame.drawables[0].opacity, 0.75);
    doc.redo()?;
    let saved = doc.save(&dir.path().join("face-edited.zipzi"))?;
    let mut reopened = Document::open(&saved.path)?;
    assert_eq!(reopened.skeletal_document().mesh_shape(id), Some(grid));
    reopened.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    assert_eq!(
        reopened.snapshot()?.runtime_frame.drawables[0].opacity,
        0.25
    );
    Ok(())
}

#[test]
fn drag_capture_expires_when_axis_or_selection_changes() -> anyhow::Result<()> {
    let (doc, _dir) = open("face")?;
    let mut e = support::editor_from_document(doc);
    e.execute(EditorCommand::OpenParameterTimeline(X.into()))?;
    let mut capture = e.parameter_preview_input().unwrap();
    assert!(e.apply_parameter_preview_input(&mut capture, vec![(X.into(), 15.)])?);
    e.execute(EditorCommand::OpenParameterTimeline(Y.into()))?;
    assert!(!e.apply_parameter_preview_input(&mut capture, vec![(X.into(), -12.)])?);
    let doc = e.document().unwrap();
    assert_eq!(doc.parameter_timeline().unwrap().context.fixed[X], 15.);
    assert_eq!(doc.history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn hosted_draft_changes_only_the_selected_sampling_position() -> anyhow::Result<()> {
    use zipzi_core::function::FunctionEdit;
    let (mut doc, dir) = open_fixture("blink-v53")?;
    let key = FunctionEdit::ArgumentKey {
        owner: format!("motion/{HAPPY}"),
        call: "blink".into(),
        port: "time".into(),
        axis: "time".into(),
        curve: format!("pace/{HAPPY}"),
        create: false,
        coordinate: 48. / 30.,
        value: 5. / 30.,
    };
    let value = |doc: &Document| {
        doc.skeletal_document()
            .sample_motion_calls(HAPPY, 48. / 30.)
            .unwrap()[1]
            .1
            .scalar()
            .unwrap()
    };
    assert_eq!(value(&doc), 18.);
    let plan = doc.plan_function(key.clone())?;
    assert_eq!(doc.history_lengths(), (0, 0));
    assert_eq!(value(&doc), 18.);
    doc.execute_function(&plan)?;
    assert_eq!(value(&doc), 9.);
    assert!(doc.execute_function(&plan).is_err());
    doc.undo()?;
    assert_eq!(value(&doc), 18.);
    doc.redo()?;
    assert_eq!(value(&doc), 9.);
    let saved = doc.save(&dir.path().join("edited.zipzi"))?;
    let mut next = Document::open(&saved.path)?;
    assert_eq!(value(&next), 9.);
    assert!(next.plan_function(key)?.is_noop());
    let second = next.save(&dir.path().join("second.zipzi"))?;
    assert_eq!(value(&Document::open(&second.path)?), 9.);
    Ok(())
}

#[test]
fn happy_enters_blink_at_local_time_and_returns_to_the_same_parent_view() -> anyhow::Result<()> {
    use zipzi_core::skeleton::BoneChannel;
    let (doc, _dir) = open_fixture("blink-v53")?;
    let mut e = Editor::from_document(doc);
    e.set_workspace(LayoutTemplate::Animation)?;
    let doc = e.active_id().unwrap();
    e.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
    e.select_motion(
        doc,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    e.set_timeline_visible(TimelineId::new(), true);
    e.seek_timeline(doc, 1.)?;
    e.update_timeline_view(doc, |v| v.time_range = (0.1, 1.8))?;
    let before = e.document().unwrap().skeletal_document();
    let eye = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: before.parameter_order()[0].clone(),
    });
    let lid = TimelineChannelId::Property(StateProperty::Bone {
        bone: LID.into(),
        channel: BoneChannel::Rotation,
    });
    assert_eq!(e.motion_field_value(&eye), Some(0.));
    assert_eq!(e.motion_field_value(&lid), Some(18.));
    assert!(
        e.toggle_motion_key(&eye, None)
            .unwrap_err()
            .to_string()
            .contains("blink")
    );
    assert!(e.motion_field_command(&lid, Some(7.)).is_err());
    e.enter_function(doc, "blink")?;
    assert!(e.toggle_motion_key(&eye, None).is_ok());
    assert_eq!(e.current_function_name().as_deref(), Some("Blink"));
    assert_eq!(e.timeline_projection().unwrap().context.path, ["blink"]);
    assert_eq!(e.animation().unwrap().edit_time, 10. / 30.);
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    e.seek_timeline(doc, 5. / 30.)?;
    assert!(
        e.function_context_values()?
            .iter()
            .any(|(_, s)| s.scalar() == Some(9.))
    );
    e.seek_timeline(doc, 10. / 30.)?;
    e.execute_timeline(
        doc,
        TimelineCommand::WriteValue {
            channel: TimelineChannelId::Property(StateProperty::Bone {
                bone: LID.into(),
                channel: BoneChannel::Rotation,
            }),
            track_id: Some("54000000-0000-4000-8000-000000000008".into()),
            selected_key: None,
            value: 24.,
        },
    )?;
    e.activate_function_tab(doc, &before.motion_source(HAPPY).unwrap().function_id)?;
    assert_eq!(e.motion_field_value(&lid), Some(24.));
    assert_eq!(e.timeline_view().unwrap().time_range, (0.1, 1.8));
    assert_eq!(e.animation().unwrap().edit_time, 1.);
    assert_eq!(e.current_function_name().as_deref(), Some("Happy"));
    assert!(!e.animation().unwrap().playing);
    let after = e.document().unwrap().skeletal_document();
    for (parent, time) in [(HAPPY, 1.), (HAPPY, 48. / 30.), (IDLE, 20. / 30.)] {
        let pace = format!("pace/{parent}");
        assert_eq!(
            before.function_definition(&pace),
            after.function_definition(&pace)
        );
        assert_eq!(
            after.sample_motion_calls(parent, time)?[1].1.scalar(),
            Some(24.)
        );
    }
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    Ok(())
}

#[test]
fn committing_a_mapped_key_refreshes_the_cached_modeling_scene() -> anyhow::Result<()> {
    let (mut doc, _dir) = open_fixture("blink-v53")?;
    let base = doc.skeletal_document();
    let eye = &base.parameter_order()[0];
    let smile = &base.parameter_order()[1];
    doc.open_parameter_timeline(smile)?;
    let view = doc.parameter_timeline().unwrap();
    let source = view
        .mapping_choices(&base)
        .into_iter()
        .find(|s| s.clip == BLINK && s.control.as_ref() == Some(eye))
        .unwrap();
    let plan = doc.plan_functions(view.mapping_edits(&source, false))?;
    doc.execute_function(&plan)?;
    let call = doc
        .parameter_timeline()
        .unwrap()
        .mapped_motions(&doc.skeletal_document())
        .remove(0)
        .call;
    let mut editor = Editor::from_document(doc);
    for kind in zipzi_editor_core::LayoutTemplate::ALL {
        editor.register_primary_viewport(ViewportId::new(), kind)?;
    }
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, smile)?;
    assert_eq!(
        editor.preview()?.scene.runtime_frame.parameters[0].value,
        1.
    );
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.enter_mapped_motion(id, &call)?;
    let cmd = editor.motion_field_command(
        &TimelineChannelId::Property(StateProperty::Parameter {
            parameter: eye.clone(),
        }),
        Some(0.375),
    )?;
    editor.execute_timeline(id, cmd)?;
    editor.activate_function_tab(id, &format!("parameter/{smile}"))?;
    assert_eq!(editor.workspace(), LayoutTemplate::Animation);
    let axis = editor.document().unwrap().parameter_timeline().unwrap();
    assert_eq!(axis.context.fixed[eye], 0.375);
    assert_eq!(
        editor.preview()?.scene.runtime_frame.parameters[0].value,
        0.375
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor.preview()?.scene.runtime_frame.parameters[0].value,
        1.
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(
        editor.preview()?.scene.runtime_frame.parameters[0].value,
        0.375
    );
    Ok(())
}

#[test]
fn shape_slice_overrides_geometry_and_writes_without_baking_the_link() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/playback/joy-v53.zipzi"),
    )?;
    let mut doc = Document::open(&path)?;
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    doc.set_preview_parameter("55000000-0000-4000-8000-000000000001", 1.)?;
    doc.set_preview_parameter(&eye, 0.5)?;
    doc.open_parameter_timeline(&eye)?;
    let view = doc.parameter_timeline().unwrap();
    assert!(view.isolated);
    assert_eq!((view.input_cursor, view.cursor), (0.5, 0.3));
    let mesh = view.rows[0].target.clone();
    doc.select_object(mesh.clone())?;
    let original = doc.snapshot()?.runtime_frame;
    doc.set_linked_preview(true)?;
    assert!(doc.parameter_timeline().unwrap().cell(0).is_none());
    doc.set_linked_preview(false)?;
    assert_eq!(doc.history_lengths(), (0, 0));
    let stale = doc.parameter_timeline().unwrap().cell(0).unwrap();
    doc.set_linked_preview(true)?;
    assert!(doc.write_grid_cell(&stale, None).is_err());
    doc.set_linked_preview(false)?;
    assert_eq!(
        doc.snapshot()?.runtime_frame.parameters,
        original.parameters
    );
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &eye)?;
    editor.locate_function_input(id, 0.5)?;
    let axis = editor.document().unwrap().parameter_timeline().unwrap();
    assert_eq!(
        (axis.input_cursor, axis.linked_cursor, axis.cursor),
        (0.5, 0.3, 0.5)
    );
    editor.execute(EditorCommand::SelectObject(mesh.clone()))?;
    let cell = editor
        .document()
        .unwrap()
        .parameter_timeline()
        .unwrap()
        .cell(0)
        .unwrap();
    assert_eq!(cell.coordinates()[0].value, 0.5);
    editor.write_grid_cell(id, &cell, None)?;
    assert!(matches!(
        editor.document().unwrap().property_scope(&mesh),
        PropertyScope::MeshCell { .. }
    ));
    editor.set_linked_preview(id, true)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .cursor,
        0.3
    );
    assert!(editor.write_grid_cell(id, &cell, None).is_err());
    let history = editor.document().unwrap().history_lengths();
    let viewport = editor.primary_viewport_binding().unwrap();
    assert!(editor.key_viewport_selection(viewport).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    assert!(editor.document().unwrap().sampling_targets().is_empty());
    editor.enter_setup(id)?;
    editor.resume_function(id)?;
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .rows[0]
            .size,
        2
    );
    Ok(())
}

#[test]
fn linked_eye_properties_and_keyform_actions_use_the_resolved_coordinate() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("joy.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/controls/joy-v53.zipzi"),
    )?;
    let mut doc = Document::open(&path)?;
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    doc.set_preview_parameter("55000000-0000-4000-8000-000000000001", 1.)?;
    let model = doc.skeletal_document();
    let binding = model.binding(&model.binding_order()[0]).unwrap();
    doc.select_object(ObjectRef::new(ObjectKind::Mesh, &binding.mesh_id))?;
    doc.open_parameter_timeline(&eye)?;
    let view = doc.parameter_timeline().unwrap();
    assert_eq!((view.input_cursor, view.cursor), (1., 0.6));
    let mesh = &view.rows[0].target;
    assert_eq!(doc.property_scope(mesh), PropertyScope::Interpolated);
    doc.select_object(mesh.clone())?;
    doc.edit_selected_parameter_keyforms(&eye, ParameterKeyformAction::AddCurrent)?;
    assert!(matches!(
        doc.property_scope(mesh),
        PropertyScope::MeshCell { .. }
    ));
    let view = doc.parameter_timeline().unwrap();
    assert_eq!(view.rows[0].axes[0].keys, [0., 0.6, 1.]);
    doc.edit_selected_parameter_keyforms(&eye, ParameterKeyformAction::DeleteCurrent)?;
    assert_eq!(doc.property_scope(mesh), PropertyScope::Interpolated);
    assert_eq!(
        doc.parameter_timeline().unwrap().rows[0].axes[0].keys,
        [0., 1.]
    );
    Ok(())
}

#[test]
fn an_unlinked_repeat_axis_keeps_its_authored_upper_endpoint() -> anyhow::Result<()> {
    let (mut doc, _dir) = open_fixture("blink-v53")?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.layers()[0].id);
    let axis = doc.create_parameter(ParameterDraft {
        repeat: true,
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })?;
    doc.select_object(mesh.clone())?;
    doc.set_preview_parameter(&axis, 1.)?;
    doc.edit_selected_parameter_keyforms(&axis, ParameterKeyformAction::AddCurrent)?;
    let binding = doc.ordinary_binding(&mesh).unwrap();
    let keyed = binding
        .axes
        .iter()
        .find(|a| a.parameter_id == axis)
        .unwrap();
    assert_eq!(keyed.keys, [1.]);
    doc.open_parameter_timeline(&axis)?;
    let view = doc.parameter_timeline().unwrap();
    assert_eq!(
        (view.input_cursor, view.cursor, view.evaluated_cursor),
        (1., 1., 0.)
    );
    let row = view.selected.unwrap();
    assert!(view.has_keyform(row));
    let cell = view.cell(row).unwrap();
    let point = cell
        .coordinates()
        .iter()
        .find(|p| p.parameter == axis)
        .unwrap();
    assert_eq!(point.value, 1.);
    assert_eq!(point.sample, keyed.samples[0].id);
    Ok(())
}

#[test]
fn control_axis_writes_only_invertible_source_keys() -> anyhow::Result<()> {
    use zipzi_core::function::{CHARACTER_INSTANCE, FunctionEdit};
    for reverse in [false, true] {
        let (mut doc, _dir) = open_fixture("blink-v53")?;
        let model = doc.skeletal_document();
        let eye = model.parameter_order()[0].clone();
        doc.set_preview_parameter(&eye, 0.25)?;
        doc.open_parameter_timeline(&eye)?;
        let view = doc.parameter_timeline().unwrap();
        let source = view
            .mapping_choices(&model)
            .into_iter()
            .find(|s| s.name == "Blink")
            .unwrap();
        let plan = doc.plan_functions(view.mapping_edits(&source, reverse))?;
        doc.execute_function(&plan)?;
        let mapping = doc
            .parameter_timeline()
            .unwrap()
            .mapped_motions(&doc.skeletal_document())
            .remove(0);
        let track = &mapping.tracks[0];
        let keys = &track.projection.as_ref().unwrap().keys;
        assert_eq!((keys[0].time, keys[1].time), (0., 1.));
        assert_eq!(keys[0].value, if reverse { 18. } else { 0. });
        let position = if reverse { 0.75 } else { 0.25 };
        assert!((mapping.seconds - source.duration * position).abs() < 1e-6);
        assert!((track.value - 18. * position).abs() < 1e-5);
        let plan = doc.plan_mapped_key(&mapping.call, &track.track, 14.)?;
        doc.execute_function(&plan)?;
        let after = doc
            .parameter_timeline()
            .unwrap()
            .mapped_motions(&doc.skeletal_document())
            .remove(0);
        assert!((after.tracks[0].value - 14.).abs() < 0.0001);
        assert_eq!(after.tracks[0].projection.as_ref().unwrap().keys.len(), 3);
        let plan = doc.plan_function(FunctionEdit::ArgumentKey {
            owner: CHARACTER_INSTANCE.into(),
            call: mapping.call.clone(),
            port: "time".into(),
            curve: mapping.driver.clone(),
            axis: eye.clone(),
            create: false,
            coordinate: 0.5,
            value: 0.,
        })?;
        doc.execute_function(&plan)?;
        assert!(
            doc.plan_mapped_key(&mapping.call, &track.track, 20.)
                .is_err()
        );
        assert_eq!(doc.history_lengths(), (3, 0));
        let mut e = Editor::from_document(doc);
        let id = e.active_id().unwrap();
        e.set_workspace(LayoutTemplate::Animation)?;
        e.set_timeline_visible(TimelineId::new(), true);
        e.open_character_axis(id, &eye)?;
        e.enter_mapped_motion(id, &mapping.call)?;
        assert_eq!(
            e.timeline_projection().unwrap().context.instance.as_deref(),
            Some(CHARACTER_INSTANCE)
        );
        assert_eq!(
            e.timeline_projection().unwrap().context.path,
            [mapping.call]
        );
        e.seek_timeline(id, mapping.seconds)?;
        assert!(
            e.function_context_values()?
                .iter()
                .any(|(_, s)| s.scalar() == Some(14.))
        );
        e.activate_function_tab(id, &format!("parameter/{eye}"))?;
        assert_eq!(e.workspace(), LayoutTemplate::Animation);
        assert_eq!(
            e.document().unwrap().parameter_timeline().unwrap().cursor,
            0.25
        );
    }
    Ok(())
}

#[test]
fn motion_fields_use_the_character_function_pose() -> anyhow::Result<()> {
    use zipzi_animation::MotionEditingPreview;
    use zipzi_core::function::{
        CHARACTER_INSTANCE, ControlDomain, FunctionArgument, FunctionEdit, FunctionValue, Unit,
    };
    use zipzi_core::skeleton::BoneChannel;
    let (mut doc, _dir) = open_fixture("blink-v53")?;
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let plan = doc.plan_functions(vec![
        FunctionEdit::Create {
            id: "turn".into(),
            name: "Turn".into(),
            domain: ControlDomain {
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                decimal_places: 2,
                repeat: false,
            },
            unit: Unit::Control,
        },
        FunctionEdit::BoneKey {
            channel: zipzi_core::skeleton::BoneChannel::Rotation,
            owner: "turn".into(),
            bone: LID.into(),
            coordinate: 0.,
            value: 7.,
        },
        FunctionEdit::AddCall {
            owner: CHARACTER_INSTANCE.into(),
            id: "ear".into(),
            function: "turn".into(),
            arguments: vec![FunctionArgument {
                port: "x".into(),
                value: FunctionValue::Input { input: eye },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: CHARACTER_INSTANCE.into(),
            call: "ear".into(),
            source_instance: None,
            presets: None,
        },
    ])?;
    doc.execute_function(&plan)?;
    let mut editor = Editor::from_document(doc);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let id = editor.active_id().unwrap();
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
    editor.select_motion(
        id,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    editor.set_timeline_visible(TimelineId::new(), true);
    editor.seek_timeline(id, 1.)?;
    let lid = TimelineChannelId::Property(StateProperty::Bone {
        bone: LID.into(),
        channel: BoneChannel::Rotation,
    });
    let measure = |editor: &Editor, clip: &str| -> anyhow::Result<_> {
        let model = editor.document().unwrap().skeletal_document();
        let mut preview = MotionEditingPreview::new(&model);
        preview.sample(Some(clip), editor.animation().unwrap().edit_time)?;
        let (_, pose) = preview.evaluate_drawables_with_pose()?;
        Ok((
            editor.motion_field_value(&lid).unwrap(),
            pose.locals[0].rotation,
        ))
    };
    let parent = measure(&editor, HAPPY)?;
    editor.enter_function(id, "blink")?;
    let before = measure(&editor, BLINK)?;
    editor.execute_timeline(id, editor.motion_field_command(&lid, Some(30.))?)?;
    let after = measure(&editor, BLINK)?;
    assert_eq!(
        [parent, before, after],
        [(25., 25.), (25., 25.), (30., 30.)]
    );
    Ok(())
}

#[test]
fn function_tabs_preserve_fractional_keys_and_never_fall_back_to_setup() -> anyhow::Result<()> {
    use zipzi_core::{function::FunctionEdit, skeleton::BoneChannel};
    let (doc, dir) = open_fixture("blink-v53")?;
    let mut e = Editor::from_document(doc);
    e.set_workspace(LayoutTemplate::Modeling)?;
    let id = e.active_id().unwrap();
    let panel = TimelineId::new();
    e.set_timeline_visible(panel, true);
    assert_eq!(e.edit_target(), EditTarget::ChooseFunction);
    e.select_motion(
        id,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    assert_eq!(e.workspace(), LayoutTemplate::Modeling);
    assert_eq!(e.edit_target(), EditTarget::Motion);
    e.seek_timeline(id, 48. / 30.)?;
    e.update_timeline_view(id, |v| v.time_range = (0.2, 1.9))?;
    let happy = e.function_tabs()[0].definition.clone();
    let eye = TimelineChannelId::Property(StateProperty::Parameter {
        parameter: e.document().unwrap().skeletal_document().parameter_order()[0].clone(),
    });
    let lid = TimelineChannelId::Property(StateProperty::Bone {
        bone: LID.into(),
        channel: BoneChannel::Rotation,
    });
    for (frame, angle) in [(5., 9.), (3.25, 5.85)] {
        let plan = e
            .document()
            .unwrap()
            .plan_function(FunctionEdit::ArgumentKey {
                owner: happy.clone(),
                call: "blink".into(),
                port: "time".into(),
                axis: "time".into(),
                curve: format!("pace/{HAPPY}"),
                create: false,
                coordinate: 48. / 30.,
                value: frame / 30.,
            })?;
        e.execute_function(id, &plan)?;
        assert!((e.motion_field_value(&lid).unwrap() - angle).abs() < 0.00001);
        assert_eq!(e.function_tabs().len(), 1);
        let rows = e.function_contributions(&ObjectRef::new(ObjectKind::Bone, LID))?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].source, "Blink");
        assert_eq!(rows[0].call, "blink");
        assert!((rows[0].after.unwrap() - angle).abs() < 0.00001);
    }
    e.enter_function(id, "blink")?;
    let blink = e.function_tabs()[1].definition.clone();
    let at = 3.25 / 30.;
    assert_eq!(e.animation().unwrap().edit_time, at);
    assert!(!e.timeline_view().unwrap().snap);
    assert!((e.motion_field_value(&eye).unwrap() - 0.675).abs() < 0.00001);
    e.update_timeline_view(id, |v| v.snap = true)?;
    let key = e.motion_field_command(&eye, None)?;
    e.execute_timeline(id, key)?;
    let projection = e.timeline_projection().unwrap();
    let track = &projection.channel(&eye).unwrap().tracks[0];
    assert_eq!(
        projection.tracks[track]
            .visible_keys(at.into(), at.into())
            .len(),
        1
    );
    e.execute_timeline(id, e.motion_field_command(&eye, None)?)?;
    assert_eq!(e.document().unwrap().history_lengths(), (3, 0));
    e.execute(EditorCommand::Undo)?;
    e.seek_timeline(id, 7. / 30.)?;
    e.activate_function_tab(id, &happy)?;
    assert_eq!(e.animation().unwrap().edit_time, 48. / 30.);
    assert_eq!(e.timeline_view().unwrap().time_range, (0.2, 1.9));
    e.execute(EditorCommand::Undo)?;
    e.execute(EditorCommand::Undo)?;
    e.activate_function_tab(id, &blink)?;
    assert_eq!(e.animation().unwrap().edit_time, 7. / 30.);
    assert_eq!(e.timeline_projection().unwrap().context.path, ["blink"]);
    e.activate_function_tab(id, &happy)?;
    e.enter_function(id, "blink")?;
    assert!(e.timeline_view().unwrap().snap);
    assert_eq!(e.animation().unwrap().edit_time, 10. / 30.);
    assert_eq!(e.function_tabs().len(), 2);
    let rotation = e.motion_field_command(&lid, Some(24.))?;
    e.set_workspace(LayoutTemplate::Animation)?;
    e.set_workspace(LayoutTemplate::Modeling)?;
    assert_eq!(e.edit_target(), EditTarget::Motion);
    e.execute_timeline(id, rotation.clone())?;
    assert_eq!(e.motion_field_value(&lid), Some(24.));
    e.enter_setup(id)?;
    assert_eq!(e.edit_target(), EditTarget::Setup);
    assert!(e.execute_timeline(id, rotation.clone()).is_err());
    e.resume_function(id)?;
    e.close_function_tab(id, &blink)?;
    assert_eq!(e.animation().unwrap().edit_time, 48. / 30.);
    let binding = e.timeline_binding(panel).unwrap();
    let token = e.editing_context_token().unwrap();
    e.close_function_tab(id, &happy)?;
    assert_eq!(e.edit_target(), EditTarget::ChooseFunction);
    assert!(!e.editing_context_token_valid(token));
    assert!(e.begin_timeline_edit_for(binding, "late").is_err());
    assert!(e.execute_timeline(id, rotation).is_err());
    assert!(e.timeline_projection().is_none());
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    let save = e.prepare_save(id, &dir.path().join("tabs.zipzi"), false)?;
    let saved = e.finish_save(&mut save.run())?;
    let reopened = Document::open(&saved.path)?;
    let model = reopened.skeletal_document();
    for frame in [30., 48.] {
        assert_eq!(
            model.sample_motion_calls(HAPPY, frame / 30.)?[1].1.scalar(),
            Some(24.)
        );
    }
    Ok(())
}

#[test]
fn parameter_tabs_preserve_axes_across_layouts_without_enabling_setup() -> anyhow::Result<()> {
    let (doc, _dir) = open("face")?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.open_character_axis(id, X)?;
    assert_eq!(editor.edit_target(), EditTarget::Character);
    assert_eq!(editor.workspace(), LayoutTemplate::Animation);
    let mut capture = editor.parameter_preview_input().unwrap();
    assert!(
        editor
            .apply_parameter_preview_input(&mut capture, vec![(X.into(), 15.), (Y.into(), 15.)])?
    );
    editor.open_character_axis(id, Y)?;
    assert!(!editor.apply_parameter_preview_input(&mut capture, vec![(X.into(), 0.)])?);
    editor.open_character_axis(id, Y)?;
    let tabs = editor.function_tabs();
    assert_eq!(tabs.len(), 2);
    assert!(tabs[0].previous && tabs[1].active);
    editor.set_workspace(LayoutTemplate::Modeling)?;
    editor.enter_setup(id)?;
    assert!(!editor.function_tabs()[0].active);
    let mut setup = editor.parameter_preview_input().unwrap();
    assert!(editor.apply_parameter_preview_input(&mut setup, vec![(X.into(), -15.)])?);
    editor.resume_function(id)?;
    assert_eq!(editor.edit_target(), EditTarget::Character);
    let axis = editor.document().unwrap().parameter_timeline().unwrap();
    assert_eq!(axis.context.axis.id, Y);
    assert_eq!(axis.context.fixed[X], 15.);
    editor.close_function_tab(id, &tabs[1].definition)?;
    let axis = editor.document().unwrap().parameter_timeline().unwrap();
    assert_eq!(axis.context.axis.id, X);
    assert_eq!(axis.context.fixed[Y], 15.);
    editor.close_function_tab(id, &tabs[0].definition)?;
    assert_eq!(editor.edit_target(), EditTarget::ChooseFunction);
    assert!(editor.parameter_preview_input().is_none());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn standalone_definition_and_character_occurrence_share_source_without_a_motion()
-> anyhow::Result<()> {
    use zipzi_core::function::{
        CHARACTER_INSTANCE, ControlDomain, FunctionArgument, FunctionEdit, FunctionValue, Unit,
    };
    let (mut doc, dir) = open_fixture("blink-v53")?;
    let eye = doc.skeletal_document().parameter_order()[0].clone();
    let plan = doc.plan_functions(vec![
        FunctionEdit::Create {
            id: "turn".into(),
            name: "Turn".into(),
            domain: ControlDomain {
                minimum: 0.,
                maximum: 1.,
                default_value: 0.,
                decimal_places: 2,
                repeat: false,
            },
            unit: Unit::Control,
        },
        FunctionEdit::BoneKey {
            channel: zipzi_core::skeleton::BoneChannel::Rotation,
            owner: "turn".into(),
            bone: LID.into(),
            coordinate: 0.,
            value: 7.,
        },
        FunctionEdit::AddCall {
            owner: CHARACTER_INSTANCE.into(),
            id: "ear".into(),
            function: "turn".into(),
            arguments: vec![FunctionArgument {
                port: "x".into(),
                value: FunctionValue::Input { input: eye.clone() },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: CHARACTER_INSTANCE.into(),
            call: "ear".into(),
            source_instance: None,
            presets: None,
        },
    ])?;
    doc.execute_function(&plan)?;
    let mut e = Editor::from_document(doc);
    let id = e.active_id().unwrap();
    e.open_function_definition(id, "turn")?;
    assert_eq!(e.edit_target(), EditTarget::Definition);
    assert!(!e.animation_playable());
    assert!(e.timeline_projection().is_none());
    assert!(
        e.definition_view()
            .unwrap()
            .axis_view()
            .unwrap()
            .0
            .instance
            .is_none()
    );
    assert!(e.set_function_input(id, "x", -1., true).is_err());
    e.set_function_input(id, "x", 0.25, true)?;
    let sample = e.definition_samples(false)?.remove(0).1;
    assert_eq!(sample.scalar(), Some(7.));
    let edit = e.definition_key(&sample.path[0], 15.)?;
    let plan = e.document().unwrap().plan_function(edit)?;
    e.execute_function(id, &plan)?;
    e.open_character_axis(id, &eye)?;
    let mut cursor = e.parameter_preview_input().unwrap();
    e.apply_parameter_preview_input(&mut cursor, vec![(eye.clone(), 0.25)])?;
    e.open_definition_call(id, "ear")?;
    assert_eq!(e.function_tabs().len(), 2);
    let view = e.definition_view().unwrap();
    assert_eq!(view.values["x"], 0.25);
    assert_eq!(view.path, ["ear"]);
    assert!(
        e.definition_samples(true)?
            .iter()
            .any(|(_, s)| s.scalar() == Some(15.))
    );
    let model = e.document().unwrap().skeletal_document();
    let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
    preview.sample_template("turn", &view.values)?;
    assert_eq!(
        preview.evaluate_drawables_with_pose()?.1.locals[0].rotation,
        15.
    );
    let entry = zipzi_core::function::Arguments::from([(eye.clone(), 0.25)]);
    let local = zipzi_core::function::Arguments::from([("x".into(), 0.)]);
    let shown = preview.sample_character_call(&entry, &view.path, &local)?;
    assert_eq!(shown.parameters[&eye], 0.25);
    assert!(shown.active_motions.is_empty() && shown.fired_events.is_empty());
    assert_eq!(
        preview.evaluate_drawables_with_pose()?.1.locals[0].rotation,
        7.
    );
    preview.sample_character_call(&entry, &view.path, &view.values)?;
    assert_eq!(
        preview.evaluate_drawables_with_pose()?.1.locals[0].rotation,
        15.
    );
    let Some(zipzi_core::function::FunctionDef::Composite(body)) =
        model.function_program().unwrap().definition("turn")
    else {
        panic!()
    };
    let source = &body.calls[0].function_id;
    let Some(zipzi_core::function::FunctionDef::Curve(curve)) =
        model.function_program().unwrap().definition(source)
    else {
        panic!()
    };
    let panel = TimelineId::new();
    e.set_timeline_visible(panel, true);
    let binding = e.timeline_binding(panel).unwrap();
    {
        let token = e.begin_function_curve(binding, source)?;
        e.update_function_curve(
            binding,
            token,
            source,
            &[curve.segments[0].end.id.clone()],
            FunctionCurveEdit::Move {
                coordinate: 0.25,
                value: 21.,
            },
        )?;
        assert_eq!(e.definition_samples(false)?[0].1.scalar(), Some(21.));
        e.set_timeline_visible(panel, false);
        e.set_timeline_visible(panel, true);
        assert!(e.finish_function_curve(binding, token).is_err());
        assert_eq!(e.definition_samples(false)?[0].1.scalar(), Some(15.));
    }
    let binding = e.timeline_binding(panel).unwrap();
    let token = e.begin_function_curve(binding, source)?;
    e.update_function_curve(
        binding,
        token,
        source,
        &[curve.segments[0].end.id.clone()],
        FunctionCurveEdit::Move {
            coordinate: 0.25,
            value: 22.,
        },
    )?;
    let save = e.prepare_save(id, &dir.path().join("turn.zipzi"), false)?;
    let second = e.new_document()?;
    assert_eq!(e.edit_target(), EditTarget::ChooseFunction);
    e.enter_setup(second)?;
    e.set_workspace(LayoutTemplate::Animation)?;
    let saved = e.finish_save(&mut save.run())?;
    assert_eq!(e.edit_target(), EditTarget::Setup);
    assert_eq!(e.workspace(), LayoutTemplate::Animation);
    e.activate(id)?;
    assert_eq!(e.edit_target(), EditTarget::Definition);
    assert_eq!(e.definition_view().unwrap().values["x"], 0.25);
    assert!(e.finish_function_curve(binding, token).is_err());
    assert_eq!(e.definition_samples(false)?[0].1.scalar(), Some(15.));
    let mut reopened = Editor::from_document(Document::open(&saved.path)?);
    assert_eq!(reopened.edit_target(), EditTarget::ChooseFunction);
    let doc = reopened.active_id().unwrap();
    reopened.open_function_definition(doc, "turn")?;
    reopened.set_function_input(doc, "x", 0.25, true)?;
    assert_eq!(reopened.definition_samples(false)?[0].1.scalar(), Some(15.));
    e.execute(EditorCommand::Undo)?;
    assert_eq!(e.definition_samples(false)?[0].1.scalar(), Some(7.));
    Ok(())
}

#[test]
fn function_drafts_expire_across_documents_even_after_restoring_the_same_tab() -> anyhow::Result<()>
{
    let (doc, dir) = open_fixture("blink-v53")?;
    let mut editor = Editor::from_document(doc);
    let first = editor.active_id().unwrap();
    editor.select_motion(
        first,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    editor.seek_timeline(first, 48. / 30.)?;
    let capture = editor.inspection_context_token();
    let edit = zipzi_core::function::FunctionEdit::ArgumentKey {
        owner: format!("motion/{HAPPY}"),
        call: "blink".into(),
        port: "time".into(),
        axis: "time".into(),
        curve: format!("pace/{HAPPY}"),
        create: false,
        coordinate: 48. / 30.,
        value: 5. / 30.,
    };
    let draft = editor.document().unwrap().plan_function(edit.clone())?;
    let second = editor.new_document()?;
    assert_eq!(editor.edit_target(), EditTarget::ChooseFunction);
    assert!(editor.function_tabs().is_empty());
    editor.enter_setup(second)?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    assert_eq!(editor.edit_target(), EditTarget::Setup);
    let save = editor.prepare_save(second, &dir.path().join("second.zipzi"), false)?;
    editor.activate(first)?;
    editor.finish_save(&mut save.run())?;
    assert_eq!(editor.edit_target(), EditTarget::Motion);
    assert_ne!(capture, editor.inspection_context_token());
    assert_eq!(editor.animation().unwrap().edit_time, 48. / 30.);
    assert!(editor.execute_function(first, &draft).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    let draft = editor.document().unwrap().plan_function(edit)?;
    editor.enter_function(first, "blink")?;
    assert!(editor.execute_function(first, &draft).is_err());
    editor.activate(second)?;
    assert_eq!(editor.edit_target(), EditTarget::Setup);
    editor.close_document(second, true)?;
    assert_eq!(editor.edit_target(), EditTarget::Motion);
    assert_eq!(editor.animation().unwrap().edit_time, 10. / 30.);
    assert_eq!(editor.function_tabs().len(), 2);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn function_editor_call_intervals_use_the_parent_clock_and_keep_source_keys() -> anyhow::Result<()>
{
    use FunctionCurveEdit as Edit;
    use zipzi_contract::kernel_commands::MotionInterpolation;
    use zipzi_core::{document::MotionPoint, function::FunctionDef};
    let (doc, dir) = open_fixture("blink-v53")?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.select_motion(
        id,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    let source = format!("pace/{HAPPY}");
    let model = editor.document().unwrap().skeletal_document();
    let Some(FunctionDef::Curve(curve)) = model.function_program().unwrap().definition(&source)
    else {
        panic!()
    };
    let key = curve
        .segments
        .iter()
        .find(|s| s.end.time == 44. / 30.)
        .unwrap()
        .end
        .id
        .clone();
    let sample = |doc: &Document, frame: f32| {
        doc.skeletal_document()
            .sample_motion_calls(HAPPY, frame / 30.)
            .unwrap()[1]
            .1
            .scalar()
            .unwrap()
    };
    editor.edit_function_curve(
        id,
        &source,
        &key,
        Edit::Interpolation(MotionInterpolation::Stepped),
    )?;
    assert_eq!(sample(editor.document().unwrap(), 46.), 0.);
    editor.edit_function_curve(
        id,
        &source,
        &key,
        Edit::Interpolation(MotionInterpolation::Bezier),
    )?;
    editor.edit_function_curve(
        id,
        &source,
        &key,
        Edit::Handle {
            second: false,
            point: MotionPoint {
                time: (44. + 4. / 3.) / 30.,
                value: 0.,
            },
        },
    )?;
    let middle = sample(editor.document().unwrap(), 46.);
    assert!(middle > 0. && middle < 9.);
    editor.edit_function_curve(id, &source, &key, Edit::FrameStep(3))?;
    assert_eq!(sample(editor.document().unwrap(), 46.), 0.);
    let history = editor.document().unwrap().history_lengths();
    assert!(
        editor
            .edit_function_curve(
                id,
                &source,
                &key,
                Edit::Move {
                    coordinate: 48. / 30.,
                    value: 0.
                }
            )
            .is_err()
    );
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(sample(editor.document().unwrap(), 46.), middle);
    let save = editor.prepare_save(id, &dir.path().join("curve.zipzi"), false)?;
    let saved = editor.finish_save(&mut save.run())?;
    assert_eq!(sample(&Document::open(&saved.path)?, 46.), middle);
    editor.edit_function_curve(id, &source, &key, Edit::Delete)?;
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(sample(editor.document().unwrap(), 46.), middle);
    editor.enter_function(id, "blink")?;
    assert!(
        editor
            .edit_function_curve(id, &source, &key, Edit::Delete)
            .is_err()
    );
    Ok(())
}

#[test]
fn function_editor_tree_state_follows_history_without_changing_the_motion() -> anyhow::Result<()> {
    let (doc, _dir) = open("blink")?;
    let mesh = ObjectRef::new(ObjectKind::Mesh, &doc.skeletal_document().mesh_order()[0]);
    let motions = doc.motion_resources();
    let motion = |clip: &str| {
        motions
            .iter()
            .find(|r| r.selection.clip_id == clip)
            .unwrap()
    };
    assert_eq!(
        doc.asset_index().direct_count(
            &doc.skeletal_document()
                .motion_source(&motion(HAPPY).selection.clip_id)
                .unwrap()
                .function_id
        ),
        Some(0)
    );
    assert_eq!(
        doc.asset_index().direct_count(
            &doc.skeletal_document()
                .motion_source(&motion(BLINK).selection.clip_id)
                .unwrap()
                .function_id
        ),
        Some(2)
    );
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.select_motion(id, motion(HAPPY).selection.clone())?;
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
    editor.set_timeline_visible(TimelineId::new(), true);
    editor.seek_timeline(id, 48. / 30.)?;
    let hide = || EditorCommand::SetObjectsVisible {
        objects: vec![mesh.clone()],
        visible: false,
    };
    let lock = || EditorCommand::SetObjectsLocked {
        objects: vec![mesh.clone()],
        locked: true,
    };
    editor.execute(hide())?;
    editor.execute(lock())?;
    let state = editor.document().unwrap().object_state(&mesh);
    assert!(!state.visible() && state.locked());
    editor.execute(EditorCommand::Undo)?;
    let state = editor.document().unwrap().object_state(&mesh);
    assert!(!state.visible() && !state.locked());
    editor.execute(EditorCommand::Undo)?;
    assert!(editor.document().unwrap().object_state(&mesh).visible());
    assert_eq!(editor.animation().unwrap().edit_time, 48. / 30.);
    assert_eq!(editor.current_function_name().as_deref(), Some("Happy"));
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Result)?;
    assert!(editor.execute(lock()).is_err());
    assert!(editor.execute(hide()).is_err());
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
    editor.enter_function(id, "blink")?;
    editor.toggle_parent_preview(id)?;
    assert!(editor.execute(hide()).is_err());
    assert!(editor.execute(lock()).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 2));
    Ok(())
}

#[test]
fn function_editor_result_rejects_resource_edits_and_setup_is_explicit() -> anyhow::Result<()> {
    let (doc, _dir) = open_fixture("blink-v53")?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    let physics = editor
        .document()
        .unwrap()
        .physics_group_creation("test".into());
    assert!(editor.plan_physics_authoring(id, physics.clone()).is_err());
    editor.select_motion(
        id,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    let object = ObjectRef::new(ObjectKind::Motion, HAPPY);
    assert!(editor.property_write_allowed(&object, &PropertyScope::Resource { revision: 0 }));
    assert!(!editor.property_write_allowed(
        &ObjectRef::new(ObjectKind::Motion, IDLE),
        &PropertyScope::Resource { revision: 0 }
    ));
    editor.seek_timeline(id, 1.)?;
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Result)?;
    editor.seek_timeline(id, 0.)?;
    assert!(!editor.property_write_allowed(&object, &PropertyScope::Resource { revision: 0 }));
    assert!(editor.execute(EditorCommand::Undo).is_err());
    assert!(editor.create_timeline_motion(id).is_err());
    assert!(editor.plan_physics_authoring(id, physics.clone()).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    editor.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
    assert_eq!(editor.animation().unwrap().edit_time, 1.);
    editor.enter_setup(id)?;
    let plan = editor.plan_physics_authoring(id, physics)?;
    editor.execute_physics_authoring(id, &plan)?;
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    editor.execute(EditorCommand::Undo)?;
    editor.resume_function(id)?;
    assert_eq!(editor.edit_target(), EditTarget::Motion);
    assert_eq!(editor.animation().unwrap().edit_time, 1.);
    Ok(())
}

#[test]
fn function_editor_parent_pose_overrides_only_one_call() -> anyhow::Result<()> {
    let (doc, _dir) = open_fixture("blink-v53")?;
    let model = doc.skeletal_document();
    let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
    let local = zipzi_core::function::Arguments::from([("time".into(), 3.25 / 30.)]);
    let snap = preview.sample_occurrence(HAPPY, 48. / 30., &["blink".into()], &local)?;
    assert_eq!(snap.time, 48. / 30.);
    assert!(snap.fired_events.is_empty());
    assert!((snap.parameters[&model.parameter_order()[0]] - 0.675).abs() < 0.00001);
    let (_, pose) = preview.evaluate_drawables_with_pose()?;
    assert!((pose.locals[0].rotation - 5.85).abs() < 0.00001);
    preview.sample(Some(HAPPY), 48. / 30.)?;
    let (_, pose) = preview.evaluate_drawables_with_pose()?;
    assert!((pose.locals[0].rotation - 18.).abs() < 0.00001);
    assert_eq!(doc.history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn function_editor_remembers_camera_and_search_per_input_without_changing_samples()
-> anyhow::Result<()> {
    let (doc, _dir) = open("face")?;
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, X)?;
    let first = editor.function_projection().unwrap();
    assert_eq!(first.view.time_range, (-30., 30.));
    let axis = first.axis.as_ref().unwrap();
    assert_eq!(axis.visible_range(-45., 12.), (-30., -18.));
    assert_eq!(axis.visible_range(24., 12.), (18., 30.));
    assert_eq!(axis.visible_range(4., 65.), (-30., 30.));
    assert!(!first.view.snap);
    let FunctionChannels::Character(grid) = first.channels else {
        panic!()
    };
    editor.update_function_view(id, |view| {
        view.time_range = (-23., -5.);
        view.search = "nose".into();
        view.mode = TimelineDisplayMode::Overview;
    })?;
    editor.locate_function_input(id, -12.5)?;
    let moved = editor.function_projection().unwrap();
    let FunctionChannels::Character(next) = moved.channels else {
        panic!()
    };
    assert!(Arc::ptr_eq(&next.rows, &grid.rows));
    editor.open_character_axis(id, Y)?;
    let y = editor.function_projection().unwrap();
    assert_eq!(y.view.time_range, first.view.time_range);
    assert!(y.view.search.is_empty());
    assert_eq!(y.axis.unwrap().fixed[X], -12.5);
    editor.open_character_axis(id, X)?;
    let restored = editor.function_projection().unwrap();
    assert_eq!(restored.view, moved.view);
    assert_eq!(restored.cursor, -12.5);
    assert!(
        editor
            .update_function_view(id, |v| v.time_range = (1., 1.))
            .is_err()
    );
    assert_eq!(editor.function_projection().unwrap().view, restored.view);
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn caller_return_is_scoped_to_the_drilled_tab_and_restores_its_camera() -> anyhow::Result<()> {
    let (doc, _dir) = open_fixture("blink-v53")?;
    let mut e = Editor::from_document(doc);
    e.set_workspace(LayoutTemplate::Animation)?;
    let id = e.active_id().unwrap();
    e.select_motion(
        id,
        MotionSelection {
            clip_id: HAPPY.into(),
            entry: None,
        },
    )?;
    e.set_animation_preview_mode(id, AnimationPreviewMode::Editing)?;
    e.set_timeline_visible(TimelineId::new(), true);
    e.seek_timeline(id, 48. / 30.)?;
    e.update_timeline_view(id, |v| v.time_range = (0.4, 1.9))?;
    e.enter_function(id, "blink")?;
    let blink = e.timeline_projection().unwrap().context.definition.clone();
    assert!(e.can_return_to_function_source());
    e.select_motion(
        id,
        MotionSelection {
            clip_id: IDLE.into(),
            entry: None,
        },
    )?;
    assert!(!e.can_return_to_function_source());
    e.activate_function_tab(id, &blink)?;
    e.seek_timeline(id, 2. / 30.)?;
    e.return_to_function_source(id)?;
    assert_eq!(e.animation().unwrap().edit_time, 48. / 30.);
    assert_eq!(e.timeline_view().unwrap().time_range, (0.4, 1.9));
    assert_eq!(e.current_function_name().as_deref(), Some("Happy"));
    assert!(!e.can_return_to_function_source());
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn mesh_cell_rejects_a_changed_selection_even_with_the_same_primary() -> anyhow::Result<()> {
    let (mut doc, _dir) = open("face")?;
    doc.open_parameter_timeline(X)?;
    let mesh = doc.parameter_timeline().unwrap().rows[0].target.clone();
    doc.select_object(mesh.clone())?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    let view = doc.parameter_timeline().unwrap();
    let edit = view.cell(view.selected.unwrap()).unwrap();
    doc.select_objects(vec![ObjectRef::new(ObjectKind::Parameter, Y), mesh.clone()])?;
    assert!(doc.parameter_timeline().unwrap().selected.is_none());
    assert!(doc.write_grid_cell(&edit, Some(0.25)).is_err());
    doc.select_object(mesh)?;
    assert!(doc.write_grid_cell(&edit, Some(0.25)).is_err());
    assert_eq!(doc.history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn parameter_row_shortcut_and_sampling_respect_mixed_selection_scope() -> anyhow::Result<()> {
    let (doc, _assets) = support::sample_document_with_bound_and_unbound_layers()?;
    let parameter = doc.parameters()[0].id.clone();
    let meshes = doc
        .skeletal_document()
        .mesh_order()
        .iter()
        .map(|id| ObjectRef::new(ObjectKind::Mesh, id))
        .collect();
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &parameter)?;
    editor.execute(EditorCommand::SelectObjects(meshes))?;
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: parameter.clone(),
        value: 0.5,
    })?;
    let axis = |editor: &Editor| editor.document().unwrap().parameter_timeline().unwrap();
    let before = axis(&editor);
    assert_eq!(before.rows.len(), 1);
    editor.key_parameter_rows(id, before.source())?;
    let keyed = axis(&editor);
    assert_eq!(keyed.rows.len(), 1);
    assert!(keyed.has_keyform(0));
    assert!(editor.key_parameter_rows(id, before.source()).is_err());
    editor.execute(EditorCommand::Undo)?;
    assert!(!axis(&editor).has_keyform(0));

    let doc = editor.document().unwrap();
    let targets = doc.context().selections.clone();
    let plan =
        doc.plan_parameter_sampling(axis(&editor).source(), &targets, SamplingAction::Current)?;
    assert_eq!(plan.changes().len(), 2);
    assert!(
        plan.changes()
            .iter()
            .any(|c| c.row.binding.is_none() && c.after == 1)
    );
    assert_eq!(doc.history_lengths(), (0, 1));
    editor.execute_parameter_sampling(id, &plan)?;
    assert!(editor.execute_parameter_sampling(id, &plan).is_err());
    let keyed = axis(&editor);
    assert_eq!(keyed.rows.len(), 2);
    assert!(keyed.has_keyform(0) && keyed.has_keyform(1));
    assert_eq!(editor.document().unwrap().history_lengths(), (1, 0));
    editor.execute(EditorCommand::Undo)?;
    let restored = axis(&editor);
    assert_eq!(restored.rows.len(), 1);
    assert!(!restored.has_keyform(0));
    Ok(())
}

#[test]
fn pad_keys_follow_real_slices_after_insert_and_undo() -> anyhow::Result<()> {
    let (mut doc, _dir) = open("face")?;
    doc.open_parameter_timeline(X)?;
    let x = doc.parameter_timeline().unwrap();
    doc.select_object(x.rows[0].target.clone())?;
    let points = |doc: &Document| {
        let visuals = doc.parameter_visuals();
        visuals[X].joint_keys(&visuals[Y])
    };
    assert_eq!(points(&doc).len(), 9);
    doc.set_preview_parameters(&[(X.into(), 0.), (Y.into(), 15.)])?;
    let plan = doc.parameter_timeline().unwrap().cell(0).unwrap();
    assert_eq!(plan.new_size(), 12);
    doc.write_grid_cell(&plan, None)?;
    let updated = points(&doc);
    assert_eq!(updated.len(), 12);
    assert_eq!(
        updated
            .iter()
            .filter(|p| p.y == 15. && p.selected && !p.partial)
            .count(),
        3
    );
    doc.undo()?;
    assert_eq!(points(&doc).len(), 9);
    Ok(())
}

#[test]
fn independent_property_and_grid_key_in_one_history_step() -> anyhow::Result<()> {
    let (mut doc, _dir) = open("face")?;
    let extra = doc.create_parameter(ParameterDraft {
        runtime_id: "ParamSmile".into(),
        name: "Smile".into(),
        ..Default::default()
    })?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, X)?;
    let axis = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let original = axis(&editor);
    let channel = TimelineChannelId::Property(StateProperty::Parameter { parameter: extra });
    editor.add_parameter_property(id, original.source(), &channel)?;
    let first = axis(&editor);
    let row = first
        .properties
        .iter()
        .find(|r| r.property.channel == channel)
        .unwrap();
    assert!(first.property_selected(row));
    let source = row.source.clone();
    let key_count = |e: &Editor| {
        let model = e.document().unwrap().skeletal_document();
        let Some(zipzi_core::function::FunctionDef::Curve(c)) =
            model.function_program().unwrap().definition(&source)
        else {
            panic!()
        };
        1 + c.segments.len()
    };
    assert_eq!(key_count(&editor), 1);
    editor.select_parameter_row(
        id,
        first.source(),
        ParameterRowId::Grid(first.rows[0].binding.clone()),
        true,
    )?;
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: X.into(),
        value: 15.,
    })?;
    let at = axis(&editor);
    assert_eq!(at.selected_ids().len(), 2);
    assert_eq!(at.rows[0].size, 9);
    let history = editor.document().unwrap().history_lengths();
    editor.key_function_selection(id)?;
    assert_eq!(key_count(&editor), 2);
    assert_eq!(axis(&editor).rows[0].size, 12);
    let mixed = editor.workspace_parameter_visuals().unwrap();
    let both = mixed[X].keys.iter().find(|k| k.value == 15.).unwrap();
    assert_eq!(mixed[X].keys.iter().filter(|k| k.value == 15.).count(), 1);
    assert!(both.properties.contains(&row.property.name));
    assert!(both.selected && !both.partial);
    editor.key_function_selection(id)?;
    assert_eq!(
        editor.document().unwrap().history_lengths(),
        (history.0 + 1, 0)
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(axis(&editor).rows[0].size, 9);
    editor.update_function_view(id, |v| v.search = "Smile".into())?;
    editor.open_character_axis(id, Y)?;
    let y = axis(&editor);
    editor.select_parameter_row(
        id,
        y.source(),
        ParameterRowId::Grid(y.rows[0].binding.clone()),
        false,
    )?;
    editor.activate_function_tab(id, &format!("parameter/{X}"))?;
    assert_eq!(axis(&editor).selected_ids(), at.selected_ids());
    let filtered = editor.workspace_parameter_visuals().unwrap();
    assert!(filtered[X].directly_related);
    assert!(!filtered[Y].matches_filter());
    assert_eq!(filtered[X].keys.iter().filter(|k| k.selected).count(), 1);

    editor.key_function_selection(id)?;
    assert_eq!(key_count(&editor), 2);
    assert_eq!(axis(&editor).rows[0].size, 9);
    let filtered = editor.workspace_parameter_visuals().unwrap();
    let property = filtered[X].keys.iter().find(|k| k.value == 15.).unwrap();
    assert_eq!(property.properties, [row.property.name.clone()]);
    assert!(property.selected && !property.partial);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(key_count(&editor), 1);
    Ok(())
}

#[test]
fn property_picker_resolves_rotation_constraint_and_existing_sources() -> anyhow::Result<()> {
    use zipzi_core::skeleton::{BoneChannel, ConstraintChannel};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slider.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )?;
    let doc = Document::open(&path)?;
    let state = doc.skeletal_document();
    let axis = &state.parameter_order()[0];
    let slider = state.skeletal_constraint_order()[0].clone();
    let time = TimelineChannelId::Property(StateProperty::Constraint {
        constraint: slider.clone(),
        channel: ConstraintChannel::Time,
    });
    let mix = TimelineChannelId::Property(StateProperty::Constraint {
        constraint: slider,
        channel: ConstraintChannel::Mix,
    });
    let rotation = TimelineChannelId::Property(StateProperty::Bone {
        bone: state.bone_order()[0].clone(),
        channel: BoneChannel::Rotation,
    });
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, axis)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let candidates = |e: &Editor| {
        e.document()
            .unwrap()
            .parameter_property_candidates(&view(e))
            .scalars
    };
    assert!(!candidates(&editor).iter().any(|c| c.channel == time));
    for property in [rotation, mix] {
        let before = view(&editor);
        let history = editor.document().unwrap().history_lengths();
        let available = candidates(&editor);
        assert!(
            available.iter().any(|p| p.channel == property),
            "{available:?}"
        );
        editor.add_parameter_property(id, before.source(), &property)?;
        let current = view(&editor);
        let row = current
            .properties
            .iter()
            .find(|r| r.property.channel == property)
            .unwrap();
        assert!(current.property_selected(row));
        assert!(row.local);
        assert!(!candidates(&editor).iter().any(|p| p.channel == property));
        assert!(
            editor
                .add_parameter_property(id, before.source(), &property)
                .is_err()
        );
        assert_eq!(
            editor.document().unwrap().history_lengths().0,
            history.0 + 1
        );
        let target = row.property.target.clone();
        let by_object = editor
            .document()
            .unwrap()
            .parameter_visuals_for_targets(std::slice::from_ref(&target));
        assert!(by_object[axis].directly_related && by_object[axis].matches_filter());
        assert!(by_object[axis].keys.iter().any(|k| k.selected));
        let wrong_kind = ObjectRef::new(ObjectKind::Mesh, &target.id);
        let unrelated = editor
            .document()
            .unwrap()
            .parameter_visuals_for_targets(&[wrong_kind]);
        assert!(!unrelated[axis].matches_filter());
        assert!(unrelated[axis].keys.iter().all(|k| !k.selected));
        if target.kind == ObjectKind::RigConstraint {
            let p = state.function_program().unwrap();
            let slider = &p.instances()[&zipzi_core::function::slider_instance(&target.id)];
            let driven = slider
                .applications
                .iter()
                .find_map(|a| match a.target.property_key()? {
                    StateProperty::Bone { bone, .. } => Some(bone),
                    _ => None,
                })
                .unwrap();
            let bone = ObjectRef::new(ObjectKind::Bone, driven);
            let indirect = editor
                .document()
                .unwrap()
                .parameter_visuals_for_targets(&[bone]);
            assert!(indirect[axis].matches_filter());
            assert_eq!(indirect[axis].indirect_source.as_ref(), Some(&target));
            assert!(!indirect[axis].directly_related);
            assert!(indirect[axis].keys.iter().all(|k| !k.selected));
        }
        let marks = editor.document().unwrap().parameter_visuals();
        assert!(
            marks[axis]
                .keys
                .iter()
                .any(|key| key.value == current.cursor
                    && key.properties.contains(&row.property.name)
                    && key.selected)
        );
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(view(&editor).properties.len(), before.properties.len());
    }
    Ok(())
}

#[test]
fn unrelated_axes_have_no_joint_grid_markers() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_bound_and_unbound_layers()?;
    let x = doc.parameters()[0].id.clone();
    let bound = doc.parameter_visuals()[&x].keys[0].targets[0].id.clone();
    let other = doc.layers().into_iter().find(|l| l.id != bound).unwrap().id;
    let y = doc.create_parameter(ParameterDraft {
        runtime_id: "SeparateAxis".into(),
        ..Default::default()
    })?;
    doc.select(&other)?;
    doc.edit_selected_parameter_keyforms(&y, ParameterKeyformAction::AddEndpoints)?;
    let points = doc.parameter_visuals();
    assert!(!points[&x].keys.is_empty() && !points[&y].keys.is_empty());
    assert!(points[&x].joint_keys(&points[&y]).is_empty());
    Ok(())
}

#[test]
fn ordinary_shape_sampling_reviews_scene_grids_and_reduces_only_the_chosen_axis()
-> anyhow::Result<()> {
    let (mut doc, _assets) = support::sample_document_with_scene_objects()?;
    let mut create = |name: &str| {
        doc.create_parameter(ParameterDraft {
            name: name.into(),
            runtime_id: name.into(),
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
    };
    let x = create("Horizontal")?;
    let y = create("Vertical")?;
    let targets = vec![
        support::object(ObjectKind::Deformer, 501),
        support::object(ObjectKind::Deformer, 502),
        support::object(ObjectKind::Part, 102),
    ];
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &x)?;
    editor.execute(EditorCommand::SelectObjects(targets.clone()))?;
    editor.locate_function_input(id, 0.25)?;
    let axis = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let plan = |e: &Editor, action| {
        e.document()
            .unwrap()
            .plan_parameter_sampling(axis(e).source(), &targets, action)
    };
    let history = editor.document().unwrap().history_lengths();
    let preview = plan(&editor, SamplingAction::Endpoints)?;
    assert!(
        preview
            .changes()
            .iter()
            .all(|c| c.row.binding.is_none() && c.after == 2 && c.values == [-1., 1.])
    );
    drop(preview);
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    let stale = plan(&editor, SamplingAction::Endpoints)?;
    editor.execute(EditorCommand::SelectObject(targets[0].clone()))?;
    assert!(editor.execute_parameter_sampling(id, &stale).is_err());
    editor.execute(EditorCommand::SelectObjects(targets.clone()))?;
    editor.execute_parameter_sampling(id, &plan(&editor, SamplingAction::Endpoints)?)?;
    assert_eq!(axis(&editor).rows.len(), 3);
    assert!(axis(&editor).rows.iter().all(|r| r.size == 2));
    editor.key_parameter_rows(id, axis(&editor).source())?;
    assert!(
        axis(&editor)
            .rows
            .iter()
            .all(|r| r.axes[0].keys == [-1., 0.25, 1.])
    );
    editor.execute(EditorCommand::Undo)?;
    assert!(axis(&editor).rows.iter().all(|r| r.size == 2));
    editor.open_character_axis(id, &y)?;
    editor.locate_function_input(id, 0.5)?;
    let add = plan(&editor, SamplingAction::Three)?;
    assert!(add.changes().iter().all(|c| c.row.binding.is_some()
        && c.row.samples.is_empty()
        && c.row.before == 2
        && c.after == 6));
    editor.execute_parameter_sampling(id, &add)?;
    assert!(
        axis(&editor)
            .rows
            .iter()
            .all(|r| r.axes[r.horizontal].keys == [-1., 0., 1.])
    );
    assert!(plan(&editor, SamplingAction::KeepSlice).is_err());
    let reduce = plan(&editor, SamplingAction::Resample)?;
    assert!(
        reduce
            .changes()
            .iter()
            .all(|c| c.row.before == 6 && c.after == 2 && c.values == [0.5])
    );
    editor.execute_parameter_sampling(id, &reduce)?;
    assert!(axis(&editor).rows.is_empty());
    editor.execute(EditorCommand::Undo)?;
    editor.locate_function_input(id, 0.)?;
    editor.execute_parameter_sampling(id, &plan(&editor, SamplingAction::KeepSlice)?)?;
    editor.open_character_axis(id, &x)?;
    assert!(
        axis(&editor)
            .rows
            .iter()
            .all(|r| r.size == 2 && r.axes.len() == 1)
    );
    Ok(())
}

#[test]
fn ordinary_bone_shapes_support_presets_and_explicit_row_keying() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("slider.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )?;
    let mut doc = Document::open(&path)?;
    let bone = ObjectRef::new(ObjectKind::Bone, &doc.skeletal_document().bone_order()[0]);
    let parameter = doc.create_parameter(ParameterDraft {
        runtime_id: "NewAxis".into(),
        name: "NewAxis".into(),
        minimum: -1.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    })?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &parameter)?;
    editor.execute(EditorCommand::SelectObject(bone.clone()))?;
    let axis = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let plan = editor.document().unwrap().plan_parameter_sampling(
        axis(&editor).source(),
        std::slice::from_ref(&bone),
        SamplingAction::Endpoints,
    )?;
    editor.execute_parameter_sampling(id, &plan)?;
    let view = axis(&editor);
    assert_eq!(view.rows[0].target, bone);
    editor.select_parameter_row(
        id,
        view.source(),
        ParameterRowId::Grid(view.rows[0].binding.clone()),
        false,
    )?;
    let view = axis(&editor);
    assert!(!view.has_keyform(0));
    editor.key_parameter_rows(id, view.source())?;
    assert!(axis(&editor).has_keyform(0));
    editor.execute(EditorCommand::Undo)?;
    assert!(!axis(&editor).has_keyform(0));
    Ok(())
}

#[test]
fn seven_bone_channels_keep_separate_keys_on_one_axis_and_one_grid() -> anyhow::Result<()> {
    use zipzi_core::{
        function::{FunctionDef, FunctionEdit},
        skeleton::BoneChannel as B,
    };
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("head.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/slider-v53.zipzi"),
    )?;
    let mut doc = Document::open(&path)?;
    let bone = ObjectRef::new(ObjectKind::Bone, &doc.skeletal_document().bone_order()[0]);
    let parameter = doc.create_parameter(ParameterDraft {
        runtime_id: "AngleX".into(),
        name: "Angle X".into(),
        minimum: -30.,
        maximum: 30.,
        default_value: 0.,
        ..Default::default()
    })?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &parameter)?;
    let axis = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    editor.execute(EditorCommand::SelectObject(bone.clone()))?;
    let grid = editor.document().unwrap().plan_parameter_sampling(
        axis(&editor).source(),
        std::slice::from_ref(&bone),
        SamplingAction::Three,
    )?;
    editor.execute_parameter_sampling(id, &grid)?;
    let channel = |c| {
        TimelineChannelId::Property(StateProperty::Bone {
            bone: bone.id.clone(),
            channel: c,
        })
    };
    let row = |e: &Editor, c| {
        axis(e)
            .properties
            .iter()
            .find(|p| p.property.channel == channel(c))
            .unwrap()
            .clone()
    };
    let curve = |doc: &Document, source: &str| {
        let model = doc.skeletal_document();
        let Some(FunctionDef::Curve(curve)) = model.function_program().unwrap().definition(source)
        else {
            panic!()
        };
        curve.clone()
    };
    for c in [
        B::Rotation,
        B::X,
        B::Y,
        B::ScaleX,
        B::ScaleY,
        B::ShearX,
        B::ShearY,
    ] {
        editor.locate_function_input(id, -30.)?;
        editor.add_parameter_property(id, axis(&editor).source(), &channel(c))?;
        let r = row(&editor, c);
        assert_eq!(r.property.neutral, c.neutral());
        assert_eq!(r.property.unit, c.unit());
        assert_eq!(axis(&editor).selected_ids(), vec![r.id()]);
        let keys: &[f32] = match c {
            B::Rotation => &[0., 30.],
            B::X => &[10.],
            _ => &[],
        };
        for &x in keys {
            editor.locate_function_input(id, x)?;
            editor.key_function_selection(id)?;
        }
        let stored = curve(editor.document().unwrap(), &r.source);
        assert_eq!(stored.initial.value, c.neutral());
        assert_eq!(
            stored
                .segments
                .iter()
                .map(|s| s.end.time)
                .collect::<Vec<_>>(),
            keys
        );
    }
    let view = axis(&editor);
    assert_eq!(view.properties.len(), 7);
    assert_eq!(view.rows[0].size, 3);
    let rot = row(&editor, B::Rotation);
    let x = row(&editor, B::X);
    let original = curve(editor.document().unwrap(), &rot.source);
    let key = curve(editor.document().unwrap(), &x.source).segments[0]
        .end
        .id
        .clone();
    editor.select_parameter_row(id, view.source(), x.id(), false)?;
    editor.edit_function_curve(
        id,
        &x.source,
        &key,
        FunctionCurveEdit::Move {
            coordinate: 20.,
            value: 5.,
        },
    )?;
    let moved = curve(editor.document().unwrap(), &x.source);
    assert_eq!(moved.segments[0].end.time, 20.);
    editor.edit_function_curve(id, &x.source, &key, FunctionCurveEdit::Delete)?;
    assert!(
        curve(editor.document().unwrap(), &x.source)
            .segments
            .is_empty()
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(curve(editor.document().unwrap(), &x.source), moved);
    assert_eq!(curve(editor.document().unwrap(), &rot.source), original);
    let plan = editor
        .document()
        .unwrap()
        .plan_function(FunctionEdit::SetProperty {
            address: x.property.address.clone(),
            source: None,
        })?;
    editor.execute_function(id, &plan)?;
    assert_eq!(axis(&editor).properties.len(), 6);
    assert_eq!(curve(editor.document().unwrap(), &rot.source), original);
    editor.execute(EditorCommand::Undo)?;
    let task = editor.prepare_save(id, &dir.path().join("channels.zipzi"), false)?;
    let saved = editor.finish_save(&mut task.run())?;
    let mut reopened = Document::open(&saved.path)?;
    reopened.open_parameter_timeline(&parameter)?;
    let restored = reopened.parameter_timeline().unwrap();
    assert_eq!(restored.properties.len(), 7);
    assert_eq!(restored.rows[0].size, 3);
    assert_eq!(curve(&reopened, &x.source), moved);
    assert_eq!(curve(&reopened, &rot.source), original);
    Ok(())
}

#[test]
fn face_independent_appearance_keeps_nine_ordinary_samples() -> anyhow::Result<()> {
    use zipzi_core::{
        document::MeshAppearanceChannel as C,
        function::{FunctionDef, FunctionEdit},
    };
    let (mut doc, dir) = open("face")?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    let mut editor = Editor::from_document(doc);
    for kind in LayoutTemplate::ALL {
        editor.register_primary_viewport(ViewportId::new(), kind)?;
    }
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, X)?;
    let axis = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let mesh = axis(&editor).rows[0].target.id.clone();
    let channel = |channel| {
        TimelineChannelId::Property(StateProperty::MeshAppearance {
            mesh: mesh.clone(),
            channel,
        })
    };
    let opacity = |e: &mut Editor| -> anyhow::Result<f32> {
        Ok(e.preview()?.scene.runtime_frame.drawables[0].opacity)
    };
    assert_eq!(opacity(&mut editor)?, 0.75);
    for c in C::ALL {
        editor.add_parameter_property(id, axis(&editor).source(), &channel(c))?;
        assert!(
            editor
                .add_parameter_property(id, axis(&editor).source(), &channel(c))
                .is_err()
        );
    }
    assert_eq!(opacity(&mut editor)?, 0.75);
    let view = axis(&editor);
    let row = view
        .properties
        .iter()
        .find(|r| r.property.channel == channel(C::Opacity))
        .unwrap();
    let model = editor.document().unwrap().skeletal_document();
    let Some(FunctionDef::Curve(curve)) = model.function_program().unwrap().definition(&row.source)
    else {
        panic!()
    };
    assert_eq!((curve.initial.time, curve.initial.value), (15., 0.));
    editor.select_parameter_row(id, view.source(), row.id(), false)?;
    let visuals = editor.workspace_parameter_visuals().unwrap();
    assert!(visuals[X].directly_related && visuals[X].matches_filter());
    assert!(!visuals[Y].matches_filter());
    assert_eq!(
        visuals[X]
            .keys
            .iter()
            .filter(|k| k.selected)
            .map(|k| k.value)
            .collect::<Vec<_>>(),
        vec![15.]
    );
    assert!(
        visuals[X]
            .joint_keys(&visuals[Y])
            .iter()
            .all(|k| !k.selected)
    );

    editor.edit_function_curve(
        id,
        &row.source,
        &curve.initial.id,
        FunctionCurveEdit::Move {
            coordinate: 15.,
            value: -0.5,
        },
    )?;
    assert_eq!(opacity(&mut editor)?, 0.25);
    assert_eq!(axis(&editor).rows[0].size, 9);
    assert!(
        model
            .function_sources(&mesh)?
            .iter()
            .any(|s| s.mesh_channel == Some(C::Opacity))
    );
    let plan = editor
        .document()
        .unwrap()
        .plan_function(FunctionEdit::SetProperty {
            address: row.property.address.clone(),
            source: None,
        })?;
    editor.execute_function(id, &plan)?;
    assert_eq!(opacity(&mut editor)?, 0.75);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(opacity(&mut editor)?, 0.25);
    editor.add_parameter_property(
        id,
        axis(&editor).source(),
        &TimelineChannelId::Property(StateProperty::MeshGeometry { mesh: mesh.clone() }),
    )?;
    let v = axis(&editor);
    assert_eq!((v.rows[0].size, v.rows[1].size), (9, 1));
    assert_eq!(opacity(&mut editor)?, 0.25);
    editor.select_parameter_row(
        id,
        v.source(),
        ParameterRowId::Grid(v.rows[0].binding.clone()),
        false,
    )?;
    editor.key_function_selection(id)?;
    let expanded = axis(&editor);
    assert_eq!((expanded.rows[0].size, expanded.rows[1].size), (16, 1));
    let expanded_model = editor.document().unwrap().skeletal_document();
    let Some(FunctionDef::Curve(current)) = expanded_model.function_definition(&row.source) else {
        panic!()
    };
    assert_eq!(current.initial.id, curve.initial.id);
    assert_eq!(current.initial.value, -0.5);
    assert!(current.segments.is_empty());
    assert!(
        expanded_model
            .check_flat_export(Some(zipzi_core::function::CHARACTER_INSTANCE))
            .unwrap_err()
            .message
            .contains("MeshAppearance")
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(axis(&editor).rows[0].size, 9);
    let task = editor.prepare_save(id, &dir.path().join("face.zipzi"), false)?;
    let saved = editor.finish_save(&mut task.run())?;
    let mut reopened = Document::open(&saved.path)?;
    reopened.open_parameter_timeline(X)?;
    reopened.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    let restored = reopened.parameter_timeline().unwrap();
    assert_eq!(restored.properties.len(), 7);
    assert_eq!(restored.rows[0].size, 9);
    assert_eq!(
        reopened.snapshot()?.runtime_frame.drawables[0].opacity,
        0.25
    );
    Ok(())
}

#[test]
fn face_independent_deform_uses_vertex_ids_and_separate_slices() -> anyhow::Result<()> {
    use zipzi_core::{Vec2, function::FunctionEdit as Edit, skeleton::MeshVertexOffset};
    let (mut doc, dir) = open("face")?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, X)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let mesh = view(&editor).rows[0].target.id.clone();
    let model = editor.document().unwrap().skeletal_document();
    let vertex_id = model.mesh(&mesh).unwrap().vertex_ids[0];
    let channel = TimelineChannelId::Property(StateProperty::MeshGeometry { mesh: mesh.clone() });
    let before = editor.preview()?.scene.runtime_frame;
    editor.add_parameter_property(id, view(&editor).source(), &channel)?;
    let v = view(&editor);
    assert_eq!(v.rows.len(), 2);
    assert!(v.row_selected(1) && !v.row_selected(0));
    let app = v.rows[1].binding.clone();
    assert_eq!(
        editor.preview()?.scene.runtime_frame.drawables,
        before.drawables
    );
    let write = |vertex_id| Edit::SetDeformCell {
        id: app.clone(),
        samples: v
            .cell(1)
            .unwrap()
            .coordinates()
            .iter()
            .map(|c| (c.axis.clone(), c.sample.clone()))
            .collect(),
        offsets: vec![MeshVertexOffset {
            vertex_id,
            offset: Vec2::new(3., 0.),
        }],
    };
    assert!(
        editor
            .document()
            .unwrap()
            .plan_function(write(u32::MAX))
            .is_err()
    );
    let plan = editor.document().unwrap().plan_function(write(vertex_id))?;
    editor.execute_function(id, &plan)?;
    let shifted = editor.preview()?.scene.runtime_frame;
    assert!(
        (shifted.drawables[0].positions[0].x - before.drawables[0].positions[0].x - 3.).abs()
            < 0.0001
    );
    assert_eq!(shifted.drawables[0].opacity, 0.75);
    editor.locate_function_input(id, 30.)?;
    editor.select_parameter_row(
        id,
        view(&editor).source(),
        ParameterRowId::Grid(app.clone()),
        false,
    )?;
    let outside = editor.preview()?.scene.runtime_frame;
    editor.key_function_selection(id)?;
    assert_eq!(view(&editor).rows[1].size, 2);
    assert_eq!(
        editor.preview()?.scene.runtime_frame.drawables,
        outside.drawables
    );
    editor.locate_function_input(id, 15.)?;
    editor.open_character_axis(id, Y)?;
    editor.locate_function_input(id, 0.)?;
    let other_slice = editor.preview()?.scene.runtime_frame;
    editor.locate_function_input(id, 15.)?;
    editor.add_parameter_property(id, view(&editor).source(), &channel)?;
    assert_eq!(view(&editor).rows[1].axes.len(), 2);
    assert_eq!(view(&editor).rows[1].size, 6);
    editor.locate_function_input(id, 0.)?;
    assert_eq!(
        editor.preview()?.scene.runtime_frame.drawables,
        other_slice.drawables
    );
    editor.key_function_selection(id)?;
    assert_eq!(
        editor.preview()?.scene.runtime_frame.drawables,
        other_slice.drawables
    );
    assert_eq!(view(&editor).rows[1].size, 8);
    assert_eq!(view(&editor).rows[0].size, 9);
    let task = editor.prepare_save(id, &dir.path().join("deformed.zipzi"), false)?;
    let saved = editor.finish_save(&mut task.run())?;
    let mut reopened = Document::open(&saved.path)?;
    reopened.open_parameter_timeline(X)?;
    reopened.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    assert_eq!(reopened.parameter_timeline().unwrap().rows[1].size, 8);
    assert_eq!(
        reopened.snapshot()?.runtime_frame.drawables,
        shifted.drawables
    );
    let plan = editor
        .document()
        .unwrap()
        .plan_function(Edit::RemoveDeformGrid { id: app })?;
    editor.execute_function(id, &plan)?;
    assert_eq!(view(&editor).rows.len(), 1);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(view(&editor).rows[1].size, 8);
    Ok(())
}

#[test]
fn face_independent_motion_offsets_are_local_and_signed() -> anyhow::Result<()> {
    use zipzi_core::document::MeshAppearanceChannel as C;
    let (doc, _dir) = open("face")?;
    let mesh = doc.skeletal_document().mesh_order()[0].clone();
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    let clip = editor.create_timeline_motion(id)?;
    for c in C::ALL {
        let channel = TimelineChannelId::Property(StateProperty::MeshAppearance {
            mesh: mesh.clone(),
            channel: c,
        });
        assert!(
            editor
                .timeline_projection()
                .unwrap()
                .channel(&channel)
                .is_some()
        );
        let cmd = editor.motion_field_command(&channel, Some(-0.1))?;
        editor.execute_timeline(id, cmd)?;
    }
    let model = editor.document().unwrap().skeletal_document();
    let motion = model.motion(&clip).unwrap();
    assert_eq!(motion.tracks.len(), 7);
    assert!(motion.tracks.iter().all(|t| t.initial.value == -0.1));
    let mut preview = zipzi_animation::MotionEditingPreview::new(&model);
    let (frame, trace) = preview.observe_elapsed(&clip, 0., Some(&mesh), None, None)?;
    let stages = &frame.local_appearance[&mesh];
    assert_eq!(stages.motion.opacity, stages.character.opacity - 0.1);
    assert_eq!(
        stages.motion.multiply[1],
        (stages.character.multiply[1] - 0.1).max(0.)
    );
    let trace = trace.unwrap();
    assert_eq!(
        trace
            .sources
            .iter()
            .filter(|s| s.mesh_channel.is_some())
            .count(),
        7
    );
    assert_eq!(
        trace
            .contributions
            .iter()
            .filter(|w| trace.sources[w.source].mesh_channel.is_some())
            .count(),
        7
    );
    let mut player = zipzi_animation::MotionPreview::new(&model);
    player.set_motion_fades_enabled(false);
    player.schedule_motion(&clip, 0.)?;
    let (played, _) = player.observe_with_trace(0., &mesh, |_, _| true, None, None)?;
    assert_eq!(played.local_appearance, frame.local_appearance);
    preview.sample(None, 0.)?;
    assert!(preview.evaluate_drawables()?.local_appearance.is_empty());
    Ok(())
}

#[test]
fn face_independent_joint_opacity_inserts_only_the_selected_table() -> anyhow::Result<()> {
    use zipzi_core::{document::MeshAppearanceChannel as C, function::FunctionEdit};
    let (mut doc, _) = open("face")?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, X)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let mesh = view(&e).rows[0].target.id.clone();
    let channel = TimelineChannelId::Property(StateProperty::MeshAppearance {
        mesh: mesh,
        channel: C::Opacity,
    });
    e.add_joint_property(id, view(&e).source(), &channel, Y)?;
    let v = view(&e);
    assert_eq!(v.rows[1].size, 9);
    let scalar = v
        .stored_scalar(&e.document().unwrap().skeletal_document(), 1)
        .unwrap();
    assert!(!scalar.is_absolute());
    assert_eq!(scalar.value, 0.);
    assert!(matches!(
        scalar.edit(-0.5),
        FunctionEdit::SetScalarCell { .. }
    ));
    let plan = e.document().unwrap().plan_function(scalar.edit(-0.5))?;
    e.execute_function(id, &plan)?;
    assert_eq!(e.preview()?.scene.runtime_frame.drawables[0].opacity, 0.25);
    e.locate_function_input(id, 0.)?;
    e.select_parameter_row(
        id,
        view(&e).source(),
        ParameterRowId::Grid(v.rows[1].binding.clone()),
        false,
    )?;
    e.key_function_selection(id)?;
    assert_eq!((view(&e).rows[0].size, view(&e).rows[1].size), (9, 12));
    let removal = view(&e).removal_at_cursor().unwrap();
    e.remove_grid_sample(id, &removal)?;
    assert_eq!((view(&e).rows[0].size, view(&e).rows[1].size), (9, 9));
    Ok(())
}

#[test]
fn parameter_order_steps_keep_grid_and_motion_ownership() -> anyhow::Result<()> {
    use zipzi_core::function::{FunctionEdit, StepTarget, StepValue};
    let (doc, _) = open("face")?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, X)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let mesh = view(&e).rows[0].target.id.clone();
    let target = StepTarget::MeshOrder { mesh: mesh.clone() };
    let c = TimelineChannelId::Property(StateProperty::Selection {
        member: target.clone(),
    });
    e.locate_function_input(id, 0.)?;
    e.add_parameter_property(id, view(&e).source(), &c)?;
    let v = view(&e);
    assert_eq!(v.rows[1].kind, ParameterGridKind::Steps);
    assert!(
        e.document().unwrap().parameter_visuals()[X]
            .keys
            .iter()
            .any(|k| k.value == 0. && k.properties.iter().any(|p| p.contains("Draw Order")))
    );
    let app = v.rows[1].binding.clone();
    let p = e.document().unwrap().plan_function(FunctionEdit::SetStep {
        id: app.clone(),
        property: target,
        axis: X.into(),
        coordinate: 0.,
        value: StepValue::Order { value: 42 },
    })?;
    e.execute_function(id, &p)?;
    assert_eq!(
        e.preview()?.scene.runtime_frame.mesh_draw_orders[0],
        Some(42)
    );
    e.locate_function_input(id, 15.)?;
    e.select_parameter_row(
        id,
        view(&e).source(),
        ParameterRowId::Grid(app.clone()),
        false,
    )?;
    e.key_function_selection(id)?;
    let v = view(&e);
    assert_eq!((v.rows[0].size, v.rows[1].size), (9, 2));
    let removal = v.removal_at_cursor().unwrap();
    e.remove_grid_sample(id, &removal)?;
    assert_eq!(view(&e).rows[1].size, 1);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(view(&e).rows[1].size, 2);
    let plan = e
        .document()
        .unwrap()
        .plan_function(FunctionEdit::RemoveDiscrete { id: app })?;
    e.execute_function(id, &plan)?;
    assert_eq!(view(&e).rows.len(), 1);
    e.set_workspace(LayoutTemplate::Animation)?;
    let clip = e.create_timeline_motion(id)?;
    e.execute_timeline(
        id,
        TimelineCommand::WriteDrawOrder {
            member: mesh.clone(),
            value: Some(12),
        },
    )?;
    let model = e.document().unwrap().skeletal_document();
    assert_eq!(
        model
            .motion(&clip)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .draw_order
            .keys[0]
            .mesh_values[&mesh],
        12
    );
    Ok(())
}

#[test]
fn joint_appearance_with_two_consumers_requires_shared_editing() -> anyhow::Result<()> {
    use zipzi_core::{document::MeshAppearanceChannel as C, function::FunctionEdit};
    let (doc, _dir) = open("face")?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, X)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let mesh = view(&e).rows[0].target.id.clone();
    let channel = TimelineChannelId::Property(StateProperty::MeshAppearance {
        mesh: mesh.clone(),
        channel: C::Opacity,
    });
    e.locate_function_input(id, 0.)?;
    e.add_joint_property(id, view(&e).source(), &channel, Y)?;
    let row = view(&e).rows[1].clone();
    let plan = e
        .document()
        .unwrap()
        .plan_function(FunctionEdit::ApplyMeshAppearance {
            id: uuid::Uuid::new_v4().to_string(),
            mesh,
            channel: C::MultiplyRed,
            call: row.call.clone(),
            output: row.output.clone(),
        })?;
    e.execute_function(id, &plan)?;
    e.select_parameter_row(
        id,
        view(&e).source(),
        ParameterRowId::Grid(row.binding.clone()),
        false,
    )?;
    assert!(view(&e).rows[1..].iter().all(|r| r.extracted));
    assert!(view(&e).removal_at_cursor().is_none());
    e.locate_function_input(id, 15.)?;
    let history = e.document().unwrap().history_lengths();
    assert!(e.key_function_selection(id).is_err());
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert!(view(&e).rows.iter().all(|r| r.size == 9));
    let plan = e
        .document()
        .unwrap()
        .plan_function(row.disconnect().unwrap())?;
    e.execute_function(id, &plan)?;
    let remaining = view(&e);
    assert_eq!(remaining.rows.len(), 2);
    assert_eq!(remaining.rows[1].call, row.call);
    assert!(!remaining.rows[1].extracted);
    Ok(())
}

#[test]
fn step_key_identity_does_not_snap_to_a_nearby_key() -> anyhow::Result<()> {
    use zipzi_core::function::StepTarget;
    let (doc, _dir) = open("face")?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, X)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let mesh = view(&e).rows[0].target.id.clone();
    let channel = TimelineChannelId::Property(StateProperty::Selection {
        member: StepTarget::MeshOrder { mesh },
    });
    e.locate_function_input(id, 0.0000005)?;
    e.add_parameter_property(id, view(&e).source(), &channel)?;
    let first = view(&e).rows[1].axes[0].samples[0].clone();
    e.locate_function_input(id, 0.)?;
    assert!(!view(&e).has_keyform(1));
    e.key_function_selection(id)?;
    assert!(view(&e).has_keyform(1));
    assert_eq!(view(&e).rows[1].axes[0].samples[1], first);
    e.locate_function_input(id, first.value)?;
    assert!(view(&e).has_keyform(1));
    assert_eq!(view(&e).cell(1).unwrap().coordinates()[0].sample, first.id);
    Ok(())
}

#[test]
fn locked_mesh_rejects_step_creation_changes_and_removal() -> anyhow::Result<()> {
    use zipzi_core::function::{FunctionEdit, StepTarget, StepValue};
    let (doc, _dir) = open("face")?;
    let model = doc.skeletal_document();
    let mesh = model.mesh_order()[0].clone();
    let step = |value| FunctionEdit::SetStep {
        id: "order".into(),
        axis: X.into(),
        coordinate: 1.,
        property: StepTarget::MeshOrder { mesh: mesh.clone() },
        value: StepValue::Order { value },
    };
    for existing in [false, true] {
        let mut edit = model.builder();
        if existing {
            edit.edit_function(step(2))?;
            edit = edit.freeze()?.state.builder();
        }
        let mut flags = edit.editor_state().clone();
        flags.objects.entry(mesh.clone()).or_default().locked = true;
        edit.set_editor_state(flags)?;
        let locked = edit.freeze()?.state;
        let reject = |command| {
            let mut b = locked.builder();
            let result = b
                .edit_function(command)
                .and_then(|_| b.freeze().map(|_| ()));
            assert_eq!(result.unwrap_err().code, "OBJECT_LOCKED");
        };
        reject(step(88));
        if existing {
            reject(FunctionEdit::RemoveDiscrete { id: "order".into() });
        }
    }
    Ok(())
}

#[test]
fn disconnecting_deform_releases_its_parameter() -> anyhow::Result<()> {
    let (mut doc, _dir) = open("face")?;
    let axis = doc.create_parameter(ParameterDraft::default())?;
    let mesh = doc.skeletal_document().mesh_order()[0].clone();
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, &axis)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    e.add_parameter_property(
        id,
        view(&e).source(),
        &TimelineChannelId::Property(StateProperty::MeshGeometry { mesh }),
    )?;
    let row = view(&e).rows[0].clone();
    let plan = e
        .document()
        .unwrap()
        .plan_function(row.disconnect().unwrap())?;
    e.execute_function(id, &plan)?;
    e.enter_setup(id)?;
    let doc = e.document().unwrap();
    assert!(
        !doc.skeletal_document()
            .function_calls(zipzi_core::function::CHARACTER_INSTANCE)
            .any(|call| call.id == row.call)
    );
    e.execute(EditorCommand::DeleteParameter {
        id: axis.clone(),
        expected_version: doc.parameter_model_revision(),
    })?;
    assert!(
        e.document()
            .unwrap()
            .skeletal_document()
            .parameter(&axis)
            .is_none()
    );
    Ok(())
}

#[test]
fn selected_shared_meshes_remove_each_table_sample_once() -> anyhow::Result<()> {
    use zipzi_core::function::{CHARACTER_INSTANCE, FunctionDef};
    let (doc, _dir) = face_with_wiring(|graph| {
        let Some(FunctionDef::Composite(root)) = graph.functions.get_mut(CHARACTER_INSTANCE) else {
            unreachable!()
        };
        let unused = root.calls[1].function_id.clone();
        root.calls[1].function_id = root.calls[0].function_id.clone();
        root.calls[1].arguments = root.calls[0].arguments.clone();
        graph.functions.remove(&unused);
    })?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, X)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let targets = view(&e).rows.iter().map(|r| r.target.clone()).collect();
    e.execute(EditorCommand::SelectObjects(targets))?;
    let before = view(&e);
    assert_eq!(before.rows.len(), 2);
    assert!(before.rows.iter().all(|r| r.shared_layout() && r.size == 9));
    let removal = before.removal_at_cursor().unwrap();
    assert_eq!(removal.changes().len(), 1);
    assert!(
        before
            .rows
            .iter()
            .all(|r| removal.changes()[0].label.contains(&r.label))
    );
    e.remove_grid_sample(id, &removal)?;
    assert_eq!(removal.removed_count(), 3);
    assert!(view(&e).rows.iter().all(|r| r.size == 6));
    e.execute(EditorCommand::Undo)?;
    assert_eq!(view(&e).rows, before.rows);
    Ok(())
}

fn face_with_wiring(
    edit: impl FnOnce(&mut zipzi_core::function::FunctionGraph),
) -> anyhow::Result<(Document, tempfile::TempDir)> {
    use zipzi_core::state::{DocumentState, OwnedDocument, PasteDestination};
    use zipzi_project::{ProjectIo, ResourceStore};
    let dir = tempfile::tempdir()?;
    let io = ProjectIo::new(dir.path(), ResourceStore::default());
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/calls/face-v53.zipzi");
    let loaded = io.load(&path, || true)?;
    let doc = &loaded.document;
    let mut b = doc.builder();
    let clip = doc.capture_objects(doc.mesh_order())?;
    b.paste_objects(
        &clip,
        &PasteDestination::Original,
        &Default::default(),
        "copy",
    )?;
    let pair = b.freeze()?.state;
    let mut data = pair.function_data()?;
    edit(&mut data.function_graph);
    let scene = OwnedDocument {
        id: pair.id().into(),
        setup: pair.setup(),
        meshes: pair
            .mesh_order()
            .iter()
            .map(|id| pair.mesh(id).unwrap().clone())
            .collect(),
        assets: pair
            .asset_order()
            .iter()
            .map(|id| pair.asset(id).unwrap().clone())
            .collect(),
        ..Default::default()
    };
    let state = DocumentState::from_function_data(scene, data)?;
    let path = dir.path().join("pair.zipzi");
    io.save(&state, &loaded.resources, &path, None, || true)?;
    Ok((Document::open(&path)?, dir))
}

#[test]
fn sampling_follows_the_domain_export_even_if_its_name_differs() -> anyhow::Result<()> {
    use zipzi_core::function::{CHARACTER_INSTANCE, FunctionDef};
    let (doc, _dir) = face_with_wiring(|graph| {
        let Some(FunctionDef::Composite(root)) = graph.functions.get_mut(CHARACTER_INSTANCE) else {
            unreachable!()
        };
        let app = &mut graph
            .instances
            .get_mut(CHARACTER_INSTANCE)
            .unwrap()
            .applications[0];
        let export = root
            .outputs
            .iter_mut()
            .find(|e| e.id == app.output_id)
            .unwrap();
        app.output_id = "domain-export".into();
        export.id = app.output_id.clone();
    })?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    e.open_character_axis(id, X)?;
    e.locate_function_input(id, 10.)?;
    let target = e.document().unwrap().parameter_timeline().unwrap().rows[0]
        .target
        .clone();
    e.execute(EditorCommand::SelectObject(target.clone()))?;
    let doc = e.document().unwrap();
    let view = doc.parameter_timeline().unwrap();
    let plan = doc.plan_parameter_sampling(view.source(), &[target], SamplingAction::Current)?;
    assert_eq!(plan.changes()[0].after, 12);
    Ok(())
}

#[test]
fn ordinary_call_can_feed_an_offset_without_hiding_the_parameter_timeline() -> anyhow::Result<()> {
    use zipzi_core::{document::MeshAppearanceChannel as C, function::FunctionEdit};
    let (mut doc, _dir) = open("face")?;
    doc.open_parameter_timeline(X)?;
    let before = doc.parameter_timeline().unwrap();
    let group = &before.rows[0];
    let edit = doc.plan_function(FunctionEdit::ApplyMeshAppearance {
        id: "extra-reader".into(),
        mesh: group.target.id.clone(),
        channel: C::ScreenRed,
        call: group.call.clone(),
        output: "opacity".into(),
    })?;
    doc.execute_function(&edit)?;
    let view = doc
        .parameter_timeline()
        .expect("ordinary call is still addressable");
    assert_eq!(view.rows.len(), 2);
    assert!(view.rows[0].shared_layout());
    assert!(
        view.rows[0]
            .members
            .iter()
            .any(|m| m.output == "opacity" && m.shared)
    );
    assert_eq!(
        view.rows[1].kind,
        ParameterGridKind::Appearance(C::ScreenRed)
    );
    assert_eq!(view.rows[1].output, "opacity");
    assert!(view.rows[1].extracted);
    let split = doc.plan_function(FunctionEdit::IsolateColumn {
        application: view.rows[0]
            .members
            .iter()
            .find(|m| m.output == "opacity")
            .unwrap()
            .application
            .clone(),
    })?;
    doc.execute_function(&split)?;
    let after = doc.parameter_timeline().unwrap();
    assert!(after.rows[0].members.iter().all(|m| !m.shared));
    assert!(after.rows[0].shared_layout());
    assert!(
        after
            .rows
            .iter()
            .find(|r| r.binding == "extra-reader")
            .unwrap()
            .extracted
    );
    doc.undo()?;
    doc.undo()?;
    assert_eq!(doc.parameter_timeline().unwrap().rows, before.rows);
    Ok(())
}

#[test]
fn face_private_opacity_reopens_keys_and_combines_with_motion() -> anyhow::Result<()> {
    use zipzi_core::{
        document::MeshAppearanceChannel as C,
        function::{FunctionEdit, PropertyKey},
    };
    let (mut doc, dir) = open("face")?;
    doc.open_parameter_timeline(X)?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    let axis = doc.parameter_timeline().unwrap();
    assert_eq!(axis.rows[0].members.len(), 9);
    let mesh = axis.rows[0].target.id.clone();
    let opacity = axis.rows[0]
        .members
        .iter()
        .find(|m| {
            matches!(
                m.property,
                PropertyKey::MeshAppearance {
                    channel: C::Opacity,
                    ..
                }
            )
        })
        .unwrap();
    let plan = doc.plan_function(FunctionEdit::IsolateColumn {
        application: opacity.application.clone(),
    })?;
    assert_eq!(doc.history_lengths(), (0, 0));
    doc.execute_function(&plan)?;
    assert_eq!(doc.history_lengths(), (1, 0));
    assert_eq!(doc.snapshot()?.runtime_frame.drawables[0].opacity, 0.75);
    doc.undo()?;
    assert_eq!(doc.parameter_timeline().unwrap().rows, axis.rows);
    doc.redo()?;
    let saved = doc.save(&dir.path().join("split.zipzi"))?;
    let mut doc = Document::open(&saved.path)?;
    doc.open_parameter_timeline(X)?;
    doc.set_preview_parameters(&[(X.into(), 15.), (Y.into(), 15.)])?;
    doc.select_object(axis.rows[0].target.clone())?;
    let split = doc.parameter_timeline().unwrap();
    assert_eq!(split.rows.len(), 2);
    assert_eq!(split.rows[0].members.len(), 8);
    assert_eq!(split.rows[1].binding, opacity.application);
    assert!(split.rows[1].can_rejoin);
    assert!(split.stored_scalar(&doc.skeletal_document(), 1).is_none());
    let plan = split.cell(1).unwrap();
    assert_eq!((plan.row().size, plan.new_size()), (9, 16));
    doc.write_grid_cell(&plan, None)?;
    let marks = doc.parameter_visuals();
    for axis in [X, Y] {
        assert!(marks[axis].directly_related && marks[axis].matches_filter());
        assert_eq!(marks[axis].keys.len(), 4);
        assert!(
            marks[axis]
                .keys
                .iter()
                .any(|k| k.value == 15. && k.selected)
        );
    }
    let pad = marks[X].joint_keys(&marks[Y]);
    assert_eq!(pad.len(), 16);
    assert!(pad.iter().all(|p| p.selected));
    doc.undo()?;
    let restored = doc.parameter_visuals();
    assert_eq!(restored[X].joint_keys(&restored[Y]).len(), 9);
    doc.redo()?;
    assert_eq!(marks, doc.parameter_visuals());

    assert_eq!(doc.history_lengths(), (1, 0));
    let keyed = doc.parameter_timeline().unwrap();
    assert_eq!((keyed.rows[0].size, keyed.rows[1].size), (9, 16));
    assert_eq!(doc.snapshot()?.runtime_frame.drawables[0].opacity, 0.75);
    assert!(!keyed.rows[1].can_rejoin);
    let scalar = keyed.stored_scalar(&doc.skeletal_document(), 1).unwrap();
    assert!(scalar.is_absolute());
    assert_eq!(scalar.value, 0.75);
    assert!(
        matches!(scalar.edit(0.25), FunctionEdit::SetColumnScalar { application, .. }
        if application == opacity.application)
    );
    doc.write_grid_cell(&keyed.cell(1).unwrap(), Some(0.25))?;
    assert_eq!(doc.snapshot()?.runtime_frame.drawables[0].opacity, 0.25);
    doc.undo()?;
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    let clip = editor.create_timeline_motion(id)?;
    editor.seek_timeline(id, 0.5)?;
    let channel = TimelineChannelId::Property(StateProperty::MeshAppearance {
        mesh: mesh.clone(),
        channel: C::Opacity,
    });
    let cmd = editor.motion_field_command(&channel, Some(-0.1))?;
    editor.execute_timeline(id, cmd)?;
    let model = editor.document().unwrap().skeletal_document();
    let mut player = zipzi_animation::MotionPreview::new(&model);
    player.set_motion_fades_enabled(false);
    player.set_base_parameter(X, 15.)?;
    player.set_base_parameter(Y, 15.)?;
    player.schedule_motion(&clip, 0.)?;
    let (played, _) = player.observe_with_trace(0.5, &mesh, |_, _| true, None, None)?;
    assert_eq!(played.local_appearance[&mesh].character.opacity, 0.75);
    assert_eq!(played.local_appearance[&mesh].motion.opacity, 0.65);
    assert_eq!(played.drawables[0].opacity, 0.65);
    Ok(())
}

#[test]
fn model_opacity_on_character_axis_can_be_selected_keyed_and_undone() -> anyhow::Result<()> {
    let (doc, _dir) = open("face")?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, X)?;
    let axis = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let c = TimelineChannelId::Property(StateProperty::ModelOpacity);
    editor.add_parameter_property(id, axis(&editor).source(), &c)?;
    let view = axis(&editor);
    let p = view
        .properties
        .iter()
        .find(|p| p.property.channel == c)
        .unwrap();
    assert!(view.property_selected(p));
    let visuals = editor.workspace_parameter_visuals().unwrap();
    assert!(visuals[X].directly_related && visuals[X].matches_filter());
    assert!(!visuals[Y].matches_filter());
    assert_eq!(visuals[X].keys.iter().filter(|k| k.selected).count(), 1);
    assert_eq!(p.property.neutral, 1.);
    editor.execute(EditorCommand::SetPreviewParameter {
        parameter_id: X.into(),
        value: 15.,
    })?;
    editor.key_function_selection(id)?;
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::Undo)?;
    assert!(
        axis(&editor)
            .properties
            .iter()
            .all(|p| p.property.channel != c)
    );
    Ok(())
}

#[test]
fn parameter_relations_follow_nested_outputs_and_weight_axes_separately() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("grid.zipzi");
    std::fs::write(
        &path,
        include_bytes!("../../../../fixtures/function/scalar/grid-v53.zipzi"),
    )?;
    let doc = Document::open(&path)?;
    let state = doc.skeletal_document();
    let id = |runtime: &str| {
        state
            .parameter_order()
            .iter()
            .find(|p| state.parameter(p).unwrap().runtime_id == runtime)
            .unwrap()
    };
    let selected = |runtime: &str| {
        doc.parameter_visuals_for_targets(&[ObjectRef::new(ObjectKind::Parameter, id(runtime))])
    };
    let eyes = selected("EyeOpen");
    let cheek = selected("Cheek");
    let x = id("AngleX");
    let y = id("AngleY");
    for axis in [x, y] {
        assert!(eyes[axis].directly_related && eyes[axis].matches_filter());
        assert_eq!(eyes[axis].keys.len(), 2);
        assert!(eyes[axis].keys.iter().all(|k| k.selected));
        assert!(!cheek[axis].matches_filter());
        assert!(cheek[axis].keys.iter().all(|k| !k.selected));
    }
    let pad = eyes[x].joint_keys(&eyes[y]);
    assert_eq!(pad.len(), 4);
    assert!(pad.iter().all(|p| p.selected));
    let joy = id("Joy");
    let smile = selected("Smile");
    assert!(smile[joy].directly_related);
    assert!(smile[joy].keys.iter().all(|k| k.selected));
    assert_eq!(
        eyes[joy].indirect_source,
        Some(ObjectRef::new(ObjectKind::Parameter, id("Smile")))
    );
    assert!(!eyes[joy].directly_related && eyes[joy].matches_filter());
    assert!(eyes[joy].keys.iter().all(|k| !k.selected));
    Ok(())
}

#[test]
fn parameter_relations_follow_the_actual_input_of_an_extracted_grid() -> anyhow::Result<()> {
    use zipzi_core::function::{
        CHARACTER_INSTANCE, FunctionArgument, FunctionEdit, FunctionValue, Unit,
    };
    let (mut doc, dir) = open("face")?;
    let state = doc.skeletal_document();
    let binding = &state.binding_order()[0];
    let mesh = ObjectRef::new(ObjectKind::Mesh, &state.binding(binding).unwrap().mesh_id);
    let visuals = |doc: &Document| doc.parameter_visuals_for_targets(std::slice::from_ref(&mesh));
    let extract = doc.plan_function(FunctionEdit::ExtractShapes {
        definition: "face".into(),
        name: "Face".into(),
        call: "face-call".into(),
        bindings: vec![binding.clone()],
    })?;
    doc.execute_function(&extract)?;
    let original = visuals(&doc);
    assert_eq!(original[X].joint_keys(&original[Y]).len(), 9);
    let assign = |value| FunctionEdit::SetArgument {
        owner: CHARACTER_INSTANCE.into(),
        call: "face-call".into(),
        argument: FunctionArgument {
            port: X.into(),
            value,
        },
    };
    let fixed = doc.plan_function(assign(FunctionValue::Constant {
        unit: Unit::Control,
        value: 0.,
    }))?;
    doc.execute_function(&fixed)?;
    let check_fixed = |d: &Document| {
        let now = visuals(d);
        assert!(!now[X].matches_filter());
        assert!(now[X].keys.iter().all(|k| !k.selected));
        assert!(now[Y].directly_related);
        assert!(now[X].joint_keys(&now[Y]).iter().all(|k| !k.selected));
    };
    check_fixed(&doc);
    let saved = doc.save(&dir.path().join("fixed.zipzi"))?;
    check_fixed(&Document::open(&saved.path)?);
    doc.undo()?;
    assert!(visuals(&doc)[X].directly_related);
    let mapped = doc.plan_functions(vec![
        FunctionEdit::ScalarKey {
            owner: CHARACTER_INSTANCE.into(),
            call: "map".into(),
            axis: X.into(),
            unit: Unit::Control,
            coordinate: 0.,
            value: 0.,
        },
        assign(FunctionValue::Output {
            call: "map".into(),
            output: "value".into(),
        }),
    ])?;
    doc.execute_function(&mapped)?;
    let now = visuals(&doc);
    assert!(now[X].matches_filter() && !now[X].directly_related);
    assert!(now[X].keys.iter().all(|k| !k.selected));
    Ok(())
}

#[test]
fn explicit_parameter_row_keeps_only_its_own_axes_and_their_upstream_controls() -> anyhow::Result<()>
{
    let (mut doc, _dir) = open("face")?;
    let target = doc.create_parameter(ParameterDraft {
        runtime_id: "ParamOpacity".into(),
        name: "Opacity".into(),
        ..Default::default()
    })?;
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    let add = |editor: &mut Editor, axis: &str, key| -> anyhow::Result<()> {
        editor.open_character_axis(id, axis)?;
        let view = editor.document().unwrap().parameter_timeline().unwrap();
        editor.add_parameter_property(id, view.source(), &TimelineChannelId::Property(key))?;
        Ok(())
    };
    add(
        &mut editor,
        X,
        StateProperty::Parameter {
            parameter: target.clone(),
        },
    )?;
    add(&mut editor, &target, StateProperty::ModelOpacity)?;
    let selected = editor.workspace_parameter_visuals().unwrap();
    assert!(selected[&target].directly_related);
    assert!(selected[X].matches_filter() && !selected[X].directly_related);
    assert_eq!(
        selected[X].indirect_source,
        Some(ObjectRef::new(ObjectKind::Parameter, &target))
    );
    assert!(selected[X].keys.iter().all(|k| !k.selected));
    assert!(!selected[Y].matches_filter());
    Ok(())
}

#[test]
fn parameter_nested_source_keys_follow_the_library_input() -> anyhow::Result<()> {
    let (doc, _dir) = open_fixture("../scalar/smile-v53")?;
    let visuals = doc.parameter_visuals();
    let smile = &visuals["e81d428a-ca4c-4405-b0f8-47c9dbccc7b7"];
    assert!(smile.function_sources.iter().any(|source| {
        source.definition == "NarrowEyes" && source.input == "x" && source.values == [0., 1.]
    }));
    Ok(())
}

#[test]
fn parameter_preview_isolates_control_writes_and_keeps_only_visible_rows_for_k()
-> anyhow::Result<()> {
    use zipzi_contract::kernel_tasks::ClipSelectionMode;
    use zipzi_core::function::FunctionDef;
    let (mut doc, _dir) = open("face")?;
    let parameter = doc.create_parameter(ParameterDraft {
        runtime_id: "Smile".into(),
        name: "Smile".into(),
        minimum: 0.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    })?;
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, X)?;
    let axis = |editor: &Editor| editor.document().unwrap().parameter_timeline().unwrap();
    editor.add_parameter_property(
        id,
        axis(&editor).source(),
        &TimelineChannelId::Property(StateProperty::Parameter {
            parameter: parameter.clone(),
        }),
    )?;
    let view = axis(&editor);
    let row = &view.properties[0];
    assert_eq!(view.groups[0].id, TimelineRowId::Parameters);
    let model = editor.document().unwrap().skeletal_document();
    let Some(FunctionDef::Curve(curve)) = model.function_definition(&row.source) else {
        panic!()
    };
    editor.edit_function_curve(
        id,
        &row.source,
        &curve.initial.id,
        FunctionCurveEdit::Move {
            coordinate: view.cursor,
            value: 0.5,
        },
    )?;
    let value = |editor: &mut Editor| -> anyhow::Result<f32> {
        Ok(editor
            .preview()?
            .scene
            .runtime_frame
            .parameters
            .iter()
            .find(|p| p.id == parameter)
            .unwrap()
            .value)
    };
    assert_eq!(value(&mut editor)?, 0.5);
    let history = editor.document().unwrap().history_lengths();
    let current = axis(&editor);
    assert!(
        editor
            .toggle_parameter_items(
                id,
                current.source(),
                ClipSelectionMode::Only,
                &[ParameterRowId::Grid("missing".into())]
            )
            .is_err()
    );
    assert!(editor.document().unwrap().parameter_preview().is_none());
    editor.toggle_parameter_items(
        id,
        current.source(),
        ClipSelectionMode::Exclude,
        &current.groups[0].items,
    )?;
    assert_eq!(value(&mut editor)?, 0.);
    assert!(
        editor
            .toggle_parameter_items(
                id,
                current.source(),
                ClipSelectionMode::Only,
                &current.groups[0].items
            )
            .is_err()
    );
    editor.toggle_parameter_comparison(id)?;
    assert_eq!(value(&mut editor)?, 0.5);
    assert_eq!(axis(&editor).context.fixed[&parameter], 0.5);
    editor.toggle_parameter_comparison(id)?;
    editor.locate_function_input(id, 15.)?;
    assert_eq!(value(&mut editor)?, 0.);
    assert_eq!(axis(&editor).context.fixed[&parameter], 0.);
    editor.select_parameter_row(id, axis(&editor).source(), row.id(), false)?;
    editor.update_function_view(id, |state| {
        state.collapsed.insert(TimelineRowId::Parameters);
    })?;
    editor.key_function_selection(id)?;
    assert_eq!(editor.document().unwrap().history_lengths(), history);
    editor.update_function_view(id, |state| state.search = "smile".into())?;
    editor.key_function_selection(id)?;
    assert_eq!(
        editor.document().unwrap().history_lengths().0,
        history.0 + 1
    );
    assert_eq!(value(&mut editor)?, 0.);
    editor.clear_parameter_selection_preview(id)?;
    assert_eq!(value(&mut editor)?, 0.5);
    editor.execute(EditorCommand::Undo)?;
    editor.toggle_parameter_items(
        id,
        axis(&editor).source(),
        ClipSelectionMode::Only,
        &[row.id()],
    )?;
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::Undo)?;
    assert!(axis(&editor).properties.is_empty());
    assert!(editor.document().unwrap().parameter_preview().is_none());
    Ok(())
}

#[test]
fn parameter_canvas_bone_rotation_preserves_the_other_axis_weighted_offset() -> anyhow::Result<()> {
    use zipzi_core::{
        function::{CHARACTER_INSTANCE, FunctionEdit, FunctionValue, PropertyAddress, Unit},
        skeleton::BoneChannel,
    };
    let (doc, _dir) = open("blink")?;
    let model = doc.skeletal_document();
    let active = &model.parameter_order()[0];
    let other = &model.parameter_order()[1];
    let mut editor = support::editor_from_document(doc);
    let id = editor.active_id().unwrap();
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    editor.open_character_axis(id, other)?;
    editor.add_parameter_property(
        id,
        view(&editor).source(),
        &TimelineChannelId::Property(StateProperty::Bone {
            bone: LID.into(),
            channel: BoneChannel::Rotation,
        }),
    )?;
    let row = view(&editor)
        .properties
        .iter()
        .find(|r| r.property.target.id == LID)
        .unwrap()
        .clone();
    let plan = editor.document().unwrap().plan_functions(vec![
        FunctionEdit::ScalarKey {
            owner: CHARACTER_INSTANCE.into(),
            call: row.call,
            axis: other.clone(),
            unit: Unit::Degrees,
            coordinate: view(&editor).cursor,
            value: 20.,
        },
        FunctionEdit::SetProperty {
            address: PropertyAddress::ApplicationWeight {
                application: row.application,
            },
            source: Some(FunctionValue::Constant {
                unit: Unit::Weight,
                value: 0.5,
            }),
        },
    ])?;
    editor.execute_function(id, &plan)?;
    let bone = ObjectRef::new(ObjectKind::Bone, LID);
    let displayed_angle = |e: &Editor| -> anyhow::Result<f64> {
        Ok(
            e.document().unwrap().property_values(&bone)?[&property::bone::ROTATION.key]
                .number()
                .unwrap(),
        )
    };
    assert_eq!(displayed_angle(&editor)?, 10.);
    let axis = view(&editor);
    editor.toggle_parameter_items(
        id,
        axis.source(),
        zipzi_contract::kernel_tasks::ClipSelectionMode::Exclude,
        &[axis
            .properties
            .iter()
            .find(|r| r.property.target == bone)
            .unwrap()
            .id()],
    )?;
    assert_eq!(displayed_angle(&editor)?, 0.);
    editor.open_character_axis(id, active)?;
    assert_eq!(displayed_angle(&editor)?, 10.);
    editor.execute(EditorCommand::SelectObject(bone))?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        height: 400.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    let state = |e: &Editor| e.document().unwrap().skeletal_document();
    let angle = |e: &Editor| {
        zipzi_core::evaluation::sample_bone_base(&state(e), |_| None).unwrap()[0].rotation
    };
    let before = state(&editor);
    assert_eq!(angle(&editor), 10.);
    for key_first in [false, true] {
        if key_first {
            editor.key_viewport_selection(binding)?;
            assert_eq!(angle(&editor), 10.);
        }
        let frame = editor.preview_for(binding)?.canvas.unwrap();
        assert!(editor.present_frame(frame));
        let overlay = editor.overlay_for_viewport(binding);
        assert!(overlay.feedback.bone_handle_restrictions.rotate.is_none());
        let p = overlay.bone_ring.unwrap().origin;
        let down = ViewportPoint { x: p.x + 22., ..p };
        let point = ViewportPoint { y: p.y - 22., ..p };
        let token = editor
            .begin_canvas_gesture(binding, down, false, false, false)?
            .capture
            .unwrap();
        editor.update_canvas_gesture(token, CanvasInput::Up { point })?;
        assert!((angle(&editor) - 100.).abs() < 0.001);
        let after = state(&editor);
        let key = zipzi_core::function::PropertyKey::Bone {
            bone: LID.into(),
            channel: zipzi_core::skeleton::BoneChannel::Rotation,
        };
        let grid = after.binding_for_property(&key).unwrap();
        assert_eq!(grid.axes[0].parameter_id, *active);
        assert!(
            (grid
                .track
                .properties()
                .unwrap()
                .bone_local(0, Default::default())?
                .rotation
                - 90.)
                .abs()
                < 0.001
        );
        assert_eq!(
            before.function_definition(&row.source),
            after.function_definition(&row.source)
        );
        editor.execute(EditorCommand::Undo)?;
        assert_eq!(angle(&editor), 10.);
        assert_eq!(
            state(&editor).binding_for_property(&key).is_some(),
            key_first
        );
    }
    Ok(())
}

#[test]
fn function_assets_distinguish_calls_paths_and_unpublished_sources() -> anyhow::Result<()> {
    let (doc, _dir) = open("../properties/happy")?;
    let assets = doc.asset_index();
    assert!(!assets.references_loaded());
    assert!(Arc::ptr_eq(&assets, &doc.asset_index()));
    assert_eq!(assets.direct_count("SmileResponse"), Some(2));
    let refs = doc.references();
    let narrow = ReferenceNode::Definition("NarrowEyes".into());
    let smile = ReferenceNode::Definition("SmileResponse".into());
    let users = refs.incoming(&narrow);
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].node, smile);
    assert!(refs.outgoing(&smile).iter().any(|r| r.node == narrow));
    assert_eq!(refs.incoming(&smile).len(), 2);
    assert_eq!(assets.direct_count("NarrowEyes"), Some(1));
    let paths = assets.paths("NarrowEyes", 0, 8);
    assert_eq!(paths.len(), 2);
    for (i, p) in paths.iter().enumerate() {
        assert!(matches!(p.host, AssetHost::Asset(AssetKey::Expression(_))));
        assert_eq!(p.path, ["face", "narrow"]);
        assert_eq!(assets.paths("NarrowEyes", i, 1)[0].host, p.host);
    }
    assert_eq!(doc.history_lengths(), (0, 0));
    for (name, n) in [("shared", 2), ("face", 0)] {
        let (doc, _dir) = open(name)?;
        assert_eq!(doc.asset_index().rows.len(), n);
    }
    let (doc, _dir) = open("blink")?;
    let assets = doc.asset_index();
    let blink = assets.rows.iter().find(|r| r.name == "Blink").unwrap();
    assert_eq!(
        assets.direct_count(blink.definition.as_ref().unwrap()),
        Some(2)
    );
    let (doc, _dir) = open("../playback/slider")?;
    let refs = doc.references();
    assert!(refs.assets.rows.iter().any(|r|refs.incoming(&ReferenceNode::from(&r.key)).iter().any(|edge|matches!(&edge.node,ReferenceNode::Object(o) if o.kind==ObjectKind::RigConstraint))));
    Ok(())
}

#[test]
fn function_assets_named_definition_edits_recheck_complete_graph_and_undo() -> anyhow::Result<()> {
    use DefinitionEdit::*;
    let (doc, _dir) = open("../properties/happy")?;
    let mut e = support::editor_from_document(doc);
    let id = e.active_id().unwrap();
    let source = "SmileResponse";
    assert!(
        e.edit_definition_asset(id, Delete(source.into()), "")
            .is_err()
    );
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    let copy = e.edit_definition_asset(id, Duplicate(source.into()), "Second")?;
    assert_ne!(copy, source);
    let index = e.document().unwrap().asset_index();
    assert_eq!(index.direct_count("NarrowEyes"), Some(2));
    assert_eq!(index.direct_count(&copy), Some(0));
    let key = AssetKey::Definition(copy.clone());
    assert_eq!(
        e.edit_definition_asset(id, Rename(copy.clone()), "Renamed")?,
        copy
    );
    assert_eq!(
        e.document().unwrap().asset_index().find(&key).unwrap().name,
        "Renamed"
    );
    e.edit_definition_asset(id, Delete(copy.clone()), "")?;
    assert!(e.document().unwrap().asset_index().find(&key).is_none());
    e.execute(EditorCommand::Undo)?;
    assert!(e.document().unwrap().asset_index().find(&key).is_some());
    let new = e.edit_definition_asset(id, Create, "Scalar")?;
    e.open_asset(id, &AssetKey::Definition(new))?;
    assert_eq!(e.current_function_name().as_deref(), Some("Scalar"));
    Ok(())
}

#[test]
fn function_assets_registration_identity_does_not_multiply_occurrences() -> anyhow::Result<()> {
    let (mut doc, _dir) = open("blink")?;
    let before = doc.asset_index();
    let source = before
        .rows
        .iter()
        .find(|r| r.name == "Blink")
        .unwrap()
        .definition
        .as_ref()
        .unwrap();
    let blink = before.rows.iter().find(|r| r.name == "Blink").unwrap();
    assert_eq!(
        doc.references()
            .incoming(&ReferenceNode::from(&blink.key))
            .len(),
        2
    );
    let edit = doc.plan_motion_reference(HAPPY, None)?;
    doc.execute_motion_copy(&edit)?;
    let after = doc.asset_index();
    assert_ne!(after.content, before.content);
    let registrations: Vec<_> = after.rows.iter().filter(|r| r.name == "Happy").collect();
    assert_eq!(registrations.len(), 2);
    assert_ne!(registrations[0].key, registrations[1].key);
    let ordered: Vec<_> = after
        .display_rows()
        .map(|(i, r)| {
            assert_eq!(r.key, after.rows[i].key);
            r.name.as_str()
        })
        .collect();
    assert_eq!(ordered, ["Idle", "Happy", "Happy", "Blink"]);
    assert_eq!(after.direct_count(source), Some(2));
    let paths = after.paths(source, 0, 3);
    assert_eq!(paths.len(), 2);
    assert_eq!(
        paths
            .iter()
            .map(|p| p.destinations().count())
            .sum::<usize>(),
        3
    );
    Ok(())
}

#[test]
fn function_assets_preserve_parameter_physics_and_constraint_owners() -> anyhow::Result<()> {
    let (doc, _dir) = open("../playback/strands")?;
    let assets = doc.asset_index();
    let refs = doc.references();
    assert!(!assets.rigs.is_empty());
    assert!(assets.rows.iter().any(|r| r.key.kind() == AssetKind::Pose));
    assert!(assets.rows.iter().any(|r| {
        r.key.kind() == AssetKind::Physics
            && refs
                .outgoing(&ReferenceNode::from(&r.key))
                .iter()
                .any(|edge| {
                    matches!(edge.node, ReferenceNode::Rig(_))
                        && refs.incoming(&edge.node).len() >= 2
                })
    }));
    for (name, expected) in [
        ("../properties/look-at", AssetKind::Functions),
        ("../playback/slider", AssetKind::Motions),
    ] {
        let (doc, _dir) = open(name)?;
        let refs = doc.references();
        assert!(
            doc.skeletal_document()
                .skeletal_constraint_order()
                .iter()
                .any(|k| {
                    let source =
                        ReferenceNode::Object(ObjectRef::new(ObjectKind::RigConstraint, k));
                    refs.outgoing(&source).iter().any(|edge| {
                        refs.asset(&edge.node)
                            .is_some_and(|key| key.kind() == expected)
                            && refs.incoming(&edge.node).iter().any(|r| r.node == source)
                    })
                }),
            "{name}"
        );
    }
    for name in ["../scalar/slider", "../properties/soften"] {
        let (doc, _dir) = open(name)?;
        let assets = doc.asset_index();
        assert!(
            assets
                .rows
                .iter()
                .filter_map(|r| r.definition.as_deref())
                .any(|d| assets.direct_count(d).is_some_and(|n| n > 0)
                    && !assets.paths(d, 0, 1).is_empty()),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn warp_properties_key_the_selected_table_and_undo_in_one_step() -> anyhow::Result<()> {
    use zipzi_core::function::FunctionEdit;
    let (mut doc, _dir) = support::sample_document_with_scene_objects()?;
    let mut create = |name: &str| {
        doc.create_parameter(ParameterDraft {
            name: name.into(),
            runtime_id: name.into(),
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
    };
    let (x, y, z) = (create("Horizontal")?, create("Vertical")?, create("Tint")?);
    let warp = support::object(ObjectKind::Deformer, 502);
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.open_character_axis(id, &x)?;
    editor.execute(EditorCommand::SelectObject(warp.clone()))?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let doc = editor.document().unwrap();
    let rows = doc.sampling_targets();
    assert_eq!(rows.len(), 8);
    let picked = rows
        .into_iter()
        .filter(|r| matches!(r.properties[0].shape_field(), Some("points" | "opacity")))
        .collect::<Vec<_>>();
    let plan = doc.plan_sampling_rows(view(&editor).source(), &picked, SamplingAction::Three)?;
    assert_eq!(plan.changes().len(), 1);
    editor.execute_parameter_sampling(id, &plan)?;
    editor.open_character_axis(id, &y)?;
    let doc = editor.document().unwrap();
    let group = doc
        .sampling_targets()
        .into_iter()
        .find(|t| t.binding.is_some())
        .unwrap();
    let plan = doc.plan_sampling_rows(view(&editor).source(), &[group], SamplingAction::Three)?;
    assert_eq!(plan.changes()[0].after, 9);
    editor.execute_parameter_sampling(id, &plan)?;
    let first = view(&editor);
    assert_eq!(first.rows.len(), 1);
    let grid = &first.rows[0];
    assert_eq!(grid.members.len(), 2);
    let alpha = grid
        .members
        .iter()
        .find(|m| m.property.shape_field() == Some("opacity"))
        .unwrap();
    let baseline = editor.document().unwrap().history_lengths().0;
    let split = editor
        .document()
        .unwrap()
        .plan_function(FunctionEdit::IsolateColumn {
            application: alpha.application.clone(),
        })?;
    editor.execute_function(id, &split)?;
    let after = view(&editor);
    assert_eq!(after.rows.len(), 2);
    let separate = after
        .rows
        .iter()
        .find(|r| r.binding != grid.binding)
        .unwrap();
    assert!(editor.document().unwrap().ordinary_binding(&warp).is_none());
    assert_eq!(separate.members[0].application, alpha.application);
    assert_eq!(separate.members[0].destinations[0].0, grid.binding);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(view(&editor).rows.len(), 1);
    editor.execute(EditorCommand::Redo)?;
    editor.open_character_axis(id, &z)?;
    let doc = editor.document().unwrap();
    let opacity = doc
        .sampling_targets()
        .into_iter()
        .find(|t| t.binding.as_ref().is_some_and(|b| b.id == separate.binding))
        .unwrap();
    let plan = doc.plan_sampling_rows(
        view(&editor).source(),
        &[opacity],
        SamplingAction::Endpoints,
    )?;
    editor.execute_parameter_sampling(id, &plan)?;
    let read = editor.document().unwrap().skeletal_document();
    assert_eq!(
        read.scene_binding(&separate.binding).unwrap().track.len(),
        18
    );
    assert_eq!(read.warp_binding(&warp.id).unwrap().track.len(), 9);
    assert_eq!(editor.document().unwrap().history_lengths().0, baseline + 2);
    let scope = editor.document().unwrap().property_scope(&warp);
    assert!(scope.member_editable("points"));
    assert!(!scope.member_editable("opacity"));
    assert!(scope.can_edit_original());
    // An interpolated tint doesn't prevent recording a stored lattice.
    let target = editor.deformer_original_target(&warp).unwrap();
    editor.execute(EditorCommand::DeformerOriginal {
        target,
        action: zipzi_core::DeformerOriginalAction::Update,
    })?;
    let model = editor.document().unwrap().skeletal_document();
    let record = model
        .transform(&warp.id)
        .unwrap()
        .original_shape
        .as_ref()
        .unwrap();
    assert_eq!(
        record.snapshot.as_ref().unwrap().source,
        zipzi_core::DeformerOriginalSource::Manual
    );
    editor.execute(EditorCommand::Undo)?;
    editor.execute(EditorCommand::Undo)?;
    editor.open_character_axis(id, &x)?;
    let join = editor
        .document()
        .unwrap()
        .plan_function(FunctionEdit::RejoinColumn {
            application: alpha.application.clone(),
            binding: Some(grid.binding.clone()),
        })?;
    editor.execute_function(id, &join)?;
    assert_eq!(view(&editor).rows.len(), 1);
    assert_eq!(view(&editor).rows[0].members.len(), 2);
    Ok(())
}

#[test]
fn joint_bone_and_lattice_candidates_create_one_property_at_a_time() -> anyhow::Result<()> {
    let (mut doc, _dir) = support::sample_document_with_scene_objects()?;
    let mut create = |name: &str| {
        doc.create_parameter(ParameterDraft {
            name: name.into(),
            runtime_id: name.into(),
            minimum: -1.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        })
    };
    let (x, y) = (create("A")?, create("B")?);
    let warp = support::object(ObjectKind::Deformer, 502);
    let mut editor = Editor::from_document(doc);
    let id = editor.active_id().unwrap();
    editor.enter_setup(id)?;
    let add = editor.plan_scene_object_creation_in(
        PaletteProjection::Organization,
        SceneObjectType::Bone,
        "Pivot".into(),
        &[],
    )?;
    editor.execute_scene_object_creation(id, &add)?;
    let bone = editor.document().unwrap().skeletal_document().bone_order()[0].clone();
    editor.open_character_axis(id, &x)?;
    let view = |e: &Editor| e.document().unwrap().parameter_timeline().unwrap();
    let fields = editor
        .document()
        .unwrap()
        .parameter_property_candidates(&view(&editor))
        .joint_shapes;
    let mut choices = fields
        .into_iter()
        .filter_map(|(_, _, c)| {
            let TimelineChannelId::Property(k) = &c else {
                return None;
            };
            (k.object() == Some(bone.as_str()) || k.object() == Some(warp.id.as_str())).then_some(c)
        })
        .collect::<Vec<_>>();
    assert_eq!(choices.len(), 22);
    for c in choices.drain(..) {
        let n = view(&editor).rows.len();
        let before = editor.document().unwrap().history_lengths();
        editor.add_joint_property(id, view(&editor).source(), &c, &y)?;
        let after = view(&editor);
        assert_eq!(after.rows.len(), n + 1);
        let row = after
            .rows
            .iter()
            .find(|r| {
                r.members
                    .iter()
                    .any(|m| TimelineChannelId::Property(m.property.clone()) == c)
            })
            .unwrap();
        assert_eq!(row.members.len(), 1);
        assert_eq!(row.size, 9);
        assert_eq!(editor.document().unwrap().history_lengths().0, before.0 + 1);
        assert!(
            editor
                .add_joint_property(id, after.source(), &c, &y)
                .is_err()
        );
    }
    Ok(())
}
