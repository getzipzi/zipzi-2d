use super::common::id;
use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::document::{MotionContainer, MotionEasingPreset, MotionEdit};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::skeleton::{Bone, BoneChannel, BoneLocal};
use zipzi_core::{Canvas, Part, Vec2};
use zipzi_editor_core::*;
use zipzi_sdk::{MotionCurveEdit, MotionInterpolation};

#[test]
fn bone_interval_choices_respect_coincident_and_close_key_times() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bone.json");
    std::fs::write(
        &path,
        r#"{"skeleton":{"spine":"4.3.26","images":"."},
        "bones":[{"name":"root"}],"animations":{"move":{"bones":{"root":{"translatex":[
        {"time":1,"value":4},{"time":1,"value":0},{"time":1.000000238418579,"value":100},
        {"time":2,"value":110}]}}}}}"#,
    )?;
    let (document, _) = Document::import_spine(&path)?;
    let motion = document.motion_resources()[0].selection.clone();
    let mut editor = Editor::from_document(document);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let document = editor.active_id().unwrap();
    editor.select_motion(document, motion)?;
    let projection = editor.timeline_projection().unwrap();
    let track = projection.tracks.values().next().unwrap();
    let keys = &track.keys;
    let zero = projection.curve_settings([&keys[0].reference, &keys[2].reference], false);
    assert_eq!(zero.disabled, Some(TimelineCurveDisabled::ReadOnly));
    let short = projection.curve_settings([&keys[1].reference, &keys[2].reference], false);
    assert!(short.enabled() && short.supports_interpolation(MotionInterpolation::Linear));
    assert!(!short.supports_interpolation(MotionInterpolation::Bezier));
    for i in [0, 1] {
        assert!(
            editor
                .execute_timeline(
                    document,
                    TimelineCommand::Interpolation {
                        keys: vec![keys[2].reference.clone(), keys[i].reference.clone()],
                        kind: MotionInterpolation::Bezier,
                    }
                )
                .is_err()
        );
    }
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn writes_local_bone_keys_from_an_empty_timeline_and_matches_sdk() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let mut sdk =
        crate::support::fixture_session(&id(1), Canvas::new(100., 100., Vec2::default(), 1.))?;
    let bone = Bone {
        id: id(3),
        name: "Forearm".into(),
        length: 20.,
        parent_id: None,
        surface_anchor: None,
        motion_space: None,
        inherit: Default::default(),
        setup: BoneLocal {
            rotation: 20.,
            ..Default::default()
        },
        ..Default::default()
    };
    crate::support::publish_fixture(&mut sdk, "Forearm and empty motions", |edit| {
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: id(2),
                ..Default::default()
            },
        )?;
        edit.create_bone(Some(id(2).into()), bone.clone())?;
        for (motion, name, entry) in [(4, "Timeline", 40), (5, "SDK", 50)] {
            edit.edit_motion(MotionEdit::Create {
                id: id(motion),
                name: name.into(),
                registration_id: id(entry),
                destination: MotionContainer::Root,
            })?;
        }
        Ok(())
    })?;
    crate::support::publish_fixture(&mut sdk, "SDK rotation", |edit| {
        for (frame, offset, key) in [(10, 10., 52), (20, 30., 53)] {
            edit.edit_motion_curve(
                &id(5),
                MotionCurveEdit::WriteBoneKey {
                    bone: id(3),
                    channel: BoneChannel::Rotation,
                    track_id: id(51),
                    key_id: id(key),
                    time: frame as f32 / 30.,
                    value: Some(offset),
                },
            )?;
        }
        Ok(())
    })?;
    let before = sdk.snapshot().document().motion(&id(5)).unwrap().clone();
    let bone = sdk.snapshot().document().bone(&id(3)).unwrap().clone();
    let path = temp.path().join("bone.zipzi");
    crate::support::save_fixture(&mut sdk, &path)?;
    let mut editor = crate::support::function_editor_from_document(Document::open(&path)?);
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 256.,
        height: 256.,
        scale_factor: 1.,
    });
    let document = editor.active_id().unwrap();
    editor.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: id(4),
            entry: None,
        },
    )?;
    let panel = TimelineId::new();
    editor.set_timeline_visible(panel, true);
    let channel = TimelineChannelId::Property(StateProperty::Bone {
        bone: id(3),
        channel: BoneChannel::Rotation,
    });
    let write = |value| TimelineCommand::WriteValue {
        channel: channel.clone(),
        track_id: None,
        selected_key: None,
        value,
    };
    let empty = editor.timeline_projection().unwrap();
    assert!(empty.channel(&channel).unwrap().tracks.is_empty());
    assert!(editor.timeline_rows().unwrap().is_empty());
    let object = ObjectRef::new(ObjectKind::Bone, id(3));
    let assert_unkeyed_bone = |editor: &Editor| {
        let projection = editor.timeline_projection().unwrap();
        assert!(projection.rows.is_empty());
        assert!(projection.channel(&channel).unwrap().tracks.is_empty());
        assert_eq!(editor.workspace_selection(), std::slice::from_ref(&object));
        let [row] = editor.timeline_rows().unwrap() else {
            panic!("Expected only the selected bone's timeline row");
        };
        assert_eq!(row.id, TimelineRowId::Object(object.clone()));
        assert!(row.track_id.is_none());
        assert!(row.keys.is_empty());
        assert!(row.summary.is_empty());
        assert!(editor.timeline_view().unwrap().keys.is_empty());
    };
    editor.select_workspace_objects(document, vec![object.clone()])?;
    assert_unkeyed_bone(&editor);
    editor.set_timeline_visible(panel, false);
    let address = editor
        .motion_field_channel(&object, property::bone::ROTATION.key)
        .unwrap();
    assert_eq!(address, channel);
    let insert = editor.motion_field_command(&address, None)?;
    editor.execute_timeline(document, insert)?;
    assert_eq!(editor.timeline_rows().unwrap().len(), 2);
    let edit = editor.motion_field_command(&address, Some(35.))?;
    editor.execute_timeline(document, edit)?;
    assert_eq!(editor.motion_field_value(&address), Some(35.));
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(editor.motion_field_value(&address), Some(20.));
    editor.execute(EditorCommand::Undo)?;
    assert_unkeyed_bone(&editor);
    editor.set_timeline_visible(panel, true);
    let binding = editor.timeline_binding(panel).unwrap();
    assert_eq!(empty.raw_value(&channel, None, 0.)?, 20.);

    editor.seek_timeline(document, 10. / 30.)?;
    let token = editor.begin_timeline_edit_for(binding, "Forearm rotation")?;
    editor.update_timeline_edit(document, token, write(30.))?;
    let request = editor.animation_request().unwrap();
    let draft = request
        .source
        .candidate
        .as_ref()
        .unwrap()
        .snapshot
        .document();
    assert_eq!(
        SkeletalClip::bind_motion(draft, &id(4))?
            .sample(10. / 30.)?
            .locals[0]
            .rotation,
        30.
    );
    assert!(
        editor
            .document()
            .unwrap()
            .motion_definition(&id(4))
            .unwrap()
            .skeletal
            .is_none()
    );
    editor.cancel_timeline_edit();
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .raw_value(&channel, None, 10. / 30.)?,
        20.
    );

    editor.execute_timeline(document, write(30.))?;
    let first_projection = editor.timeline_projection().unwrap();
    editor.seek_timeline(document, 20. / 30.)?;
    editor.execute_timeline(document, TimelineCommand::WriteSelection(vec![write(50.)]))?;
    let refreshed = editor.timeline_projection().unwrap();
    let group = &first_projection.rows[0].id;
    assert!(std::sync::Arc::ptr_eq(
        first_projection.preview_items(group).unwrap(),
        refreshed.preview_items(group).unwrap()
    ));
    let full = TimelineProjection::new(editor.document().unwrap(), &id(4))?;
    let view = editor.timeline_view().unwrap();
    assert_eq!(refreshed.visible_rows(view), full.visible_rows(view));
    let state = editor.document().unwrap().skeletal_document();
    let timeline = SkeletalClip::bind_motion(&state, &id(4))?;
    let authored = SkeletalClip::bind_motion(&state, &id(5))?;
    for (frame, expected) in [(5, 20.), (10, 30.), (15, 40.), (20, 50.)] {
        let time = frame as f32 / 30.;
        let local = timeline.sample(time)?.locals[0];
        assert!((local.rotation - expected).abs() < 1e-5);
        assert_eq!(local, authored.sample(time)?.locals[0]);
    }
    let projection = editor.timeline_projection().unwrap();
    let track = &projection.tracks[&projection.channel(&channel).unwrap().tracks[0]];
    assert_eq!((track.keys[0].value, track.keys[1].value), (10., 30.));
    assert_eq!(projection.key_input_value(&track.keys[1])?, 50.);
    assert_eq!(
        projection.channel(&channel).unwrap().curve_range,
        Some((0., 30.))
    );
    let first = track.keys[0].reference.clone();
    let key = track.keys[1].reference.clone();
    editor.seek_timeline(document, 5. / 30.)?;
    editor.execute_timeline(
        document,
        TimelineCommand::InsertKey {
            channel: channel.clone(),
            track_id: Some(track.id.clone()),
            selected_key: None,
        },
    )?;
    let inserted = editor.timeline_projection().unwrap();
    for frame in [0., 5., 7., 9., 10., 15., 20.] {
        let time = f64::from(frame / 30_f32);
        assert_eq!(
            inserted.raw_value(&channel, None, time)?,
            projection.raw_value(&channel, None, time)?
        );
    }
    assert_eq!(inserted.key(&first).unwrap().value, 10.);
    editor.execute(EditorCommand::Undo)?;
    editor.update_timeline_view(document, |view| {
        view.mode = TimelineDisplayMode::Curves;
        view.search = "Forearm".into();
    })?;
    assert!(
        editor
            .timeline_visible_rows()
            .unwrap()
            .iter()
            .any(|row| { row.channel.as_ref() == Some(&channel) })
    );
    editor.seek_timeline(document, 0.)?;
    for (command, expected) in [
        (CommandId::TimelineNextKey, &first),
        (CommandId::TimelineNextKey, &key),
        (CommandId::TimelinePreviousKey, &first),
    ] {
        editor.dispatch(editor.command(command))?;
        let view = editor.timeline_view().unwrap();
        assert_eq!(view.mode, TimelineDisplayMode::Curves);
        assert!(view.keys.contains(expected));
        assert_eq!(
            editor.animation().unwrap().edit_time,
            projection.key(expected).unwrap().time as f32
        );
    }
    editor.seek_timeline(document, 20. / 30.)?;
    editor.execute_timeline(document, write(55.))?;
    let updated = editor.timeline_projection().unwrap();
    assert_eq!(
        updated.channel(&channel).unwrap().curve_range,
        Some((0., 35.))
    );
    let index = updated.channel_index(&channel).unwrap();
    assert_eq!(updated.channels[index].curve_range, Some((0., 35.)));
    assert_eq!(
        updated
            .channels
            .iter()
            .find(|c| c.id == channel)
            .unwrap()
            .curve_range,
        Some((0., 35.))
    );
    assert_eq!(projection.channels[index].curve_range, Some((0., 30.)));
    assert_eq!(updated.key(&key).unwrap().value, 35.);
    assert_eq!(updated.tracks[&key.track_id].keys.len(), 2);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .value,
        30.
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key)
            .unwrap()
            .value,
        35.
    );

    let interpolate = |kind| TimelineCommand::Interpolation {
        keys: vec![first.clone(), key.clone()],
        kind,
    };
    let midpoint = |editor: &Editor| -> anyhow::Result<f32> {
        let projection = editor.timeline_projection().unwrap();
        projection.raw_value(&channel, Some(&key.track_id), 0.5)
    };
    assert!(
        editor
            .execute_timeline(document, interpolate(MotionInterpolation::AutoSmooth))
            .is_err()
    );
    editor.execute_timeline(document, interpolate(MotionInterpolation::Bezier))?;
    assert!((midpoint(&editor)? - 42.5).abs() < 1e-5);
    let bezier = editor.timeline_projection().unwrap();
    let settings = bezier.curve_settings([&first, &key], false);
    assert_eq!(
        settings.interpolation,
        TimelineMixed::Uniform(MotionInterpolation::Bezier)
    );
    assert!(
        settings.easing_presets() && !settings.handle_tools() && !settings.supports_frame_step()
    );
    let handles = bezier.display_handles(&key).unwrap();
    assert!(handles.horizontal_editable && handles.value_editable);
    assert!(!handles.supports_alignment);
    // The graph and handle fields use the authored contribution, while the key
    // field represents the bone's local pose.
    assert!((handles.control1.value - (10. + 25. / 3.)).abs() < 1e-5);
    assert!((handles.control2.value - (35. - 25. / 3.)).abs() < 1e-5);

    editor.execute_timeline(
        document,
        TimelineCommand::EasingPreset {
            keys: vec![first.clone()],
            preset: MotionEasingPreset::CubicIn,
        },
    )?;
    assert!(midpoint(&editor)? < 42.5);
    editor.execute(EditorCommand::Undo)?;
    assert!((midpoint(&editor)? - 42.5).abs() < 1e-5);

    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(
        document,
        TimelineCommand::InsertKey {
            channel: channel.clone(),
            track_id: Some(key.track_id.clone()),
            selected_key: None,
        },
    )?;
    let split = editor.timeline_projection().unwrap();
    let inserted = &split.tracks[&key.track_id].keys[1].reference;
    let settings = split.curve_settings([&first, inserted], false);
    assert!(!settings.sampled);
    assert!(settings.supports_interpolation(MotionInterpolation::Bezier));
    assert!(split.display_handles(inserted).is_some() && split.display_handles(&key).is_some());
    for time in [0.25, 0.5, 0.75] {
        let sample = |p: &TimelineProjection| p.raw_value(&channel, Some(&key.track_id), time);
        assert!((sample(&split)? - sample(&bezier)?).abs() < 1e-4);
    }
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .display_handles(&key)
            .unwrap()
            .control2,
        handles.control2,
    );

    editor.execute_timeline(document, interpolate(MotionInterpolation::Stepped))?;
    assert_eq!(midpoint(&editor)?, 30.);
    let stepped = editor.timeline_projection().unwrap();
    let settings = stepped.curve_settings([&first, &key], false);
    assert!(settings.enabled());
    assert_eq!(settings.trailing_keys, 1);
    assert_eq!(
        settings.interpolation,
        TimelineMixed::Uniform(MotionInterpolation::Stepped)
    );
    editor.execute(EditorCommand::Undo)?;
    assert!((midpoint(&editor)? - 42.5).abs() < 1e-5);
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(midpoint(&editor)?, 30.);

    let staged_path = temp.path().join("bone-stepped.zipzi");
    let save = editor.prepare_save(document, &staged_path, false)?;
    editor.finish_save(&mut save.run())?;
    let saved = Document::open(&staged_path)?.skeletal_document();
    let clip = SkeletalClip::bind_motion(&saved, &id(4))?;
    assert_eq!(clip.sample(0.5)?.locals[0].rotation, 30.);
    assert_eq!(clip.sample(20. / 30.)?.locals[0].rotation, 55.);
    editor.execute_timeline(document, interpolate(MotionInterpolation::Linear))?;
    assert!((midpoint(&editor)? - 42.5).abs() < 1e-5);

    let path = temp.path().join("bone-authored.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    let reopened = Document::open(&path)?;
    assert_eq!(
        reopened.motion_definition(&id(4)),
        editor.document().unwrap().motion_definition(&id(4))
    );
    let reopened = reopened.skeletal_document();
    assert_eq!(reopened.bone(&bone.id), Some(&bone));
    assert!(reopened.parameter_order().is_empty());
    assert_eq!(reopened.motion(&id(5)), Some(&before));
    assert_eq!(
        SkeletalClip::bind_motion(&reopened, &id(4))?
            .sample(20. / 30.)?
            .locals[0]
            .rotation,
        55.
    );

    let keys = updated.tracks[&key.track_id]
        .keys
        .iter()
        .map(|key| key.reference.clone())
        .collect();
    editor.execute_timeline(
        document,
        TimelineCommand::Delete {
            keys,
            events: vec![],
        },
    )?;
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .channel(&channel)
            .unwrap()
            .tracks
            .is_empty()
    );
    assert!(
        editor
            .document()
            .unwrap()
            .motion_definition(&id(4))
            .unwrap()
            .skeletal
            .is_none()
    );
    Ok(())
}

fn sleeve_fixture(
    temp: &tempfile::TempDir,
    anchored: bool,
) -> anyhow::Result<(zipzi_sdk::AuthoringSession, BoneLocal)> {
    use zipzi_core::{
        BindingAxis, BindingAxisEditing, Parameter, SceneBinding, Transform, WarpTransform,
    };

    let asset = temp.path().join("accent.png");
    std::fs::write(&asset, include_bytes!("../../fixtures/accent.png"))?;
    let image = crate::support::image_fixture(&id(9), "Sleeve", &asset)?;
    let mut sdk =
        crate::support::fixture_session(&id(1), Canvas::new(100., 100., Vec2::default(), 1.))?;
    let setup = BoneLocal {
        rotation: 20.,
        ..Default::default()
    };
    let grid = vec![
        Vec2::new(0., 0.),
        Vec2::new(1., 0.),
        Vec2::new(0., 1.),
        Vec2::new(1., 1.),
    ];
    crate::support::publish_fixture(&mut sdk, "Bone and sleeve bindings", |edit| {
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: id(2),
                ..Default::default()
            },
        )?;
        let bone = |surface_anchor| Bone {
            id: id(3),
            name: "Forearm".into(),
            parent_id: None,
            length: 2.,
            surface_anchor,
            motion_space: None,
            inherit: Default::default(),
            setup,
            ..Default::default()
        };
        if !anchored {
            edit.create_bone(Some(id(2).into()), bone(None))?;
        }
        edit.create_parameter(Parameter {
            id: id(4),
            name: "Sleeve".into(),
            minimum: 0.,
            maximum: 1.,
            default_value: if anchored { 1. } else { 0. },
            ..Default::default()
        })?;
        crate::support::insert_transform(
            edit,
            Transform {
                id: id(5),
                name: "Sleeve Warp".into(),
                part_id: Some(id(2).into()),
                parent_id: (!anchored).then(|| zipzi_core::SpaceParentId::Bone(id(3))),
                warp: WarpTransform {
                    rows: 1,
                    columns: 1,
                    quad: false,
                    points: grid.clone(),
                    bezier: None,
                },
                ..Default::default()
            },
        )?;
        crate::support::insert_image(edit, image)?;
        let mut mesh = zipzi_sdk::rectangle_mesh(
            &id(6),
            "Sleeve",
            &id(9),
            Vec2::new(0.5, 0.),
            Vec2::new(0.75, 0.5),
        )?;
        mesh.part_id = id(2);
        mesh.parent_id = zipzi_core::SpaceParentId::warp(id(5));
        edit.create_mesh(mesh)?;

        let axis = BindingAxis::new(id(4), vec![0., 1.]);
        let keyforms: Vec<_> = [1., 2.]
            .into_iter()
            .zip(&axis.samples)
            .map(|(scale, _)| {
                (
                    zipzi_core::WarpShape {
                        positions: grid
                            .iter()
                            .map(|point| Vec2::new(point.x * scale, point.y * scale))
                            .collect(),
                        bezier: None,
                    },
                    Default::default(),
                )
            })
            .collect();
        edit.create_scene_binding(SceneBinding {
            id: id(8),
            axes: vec![axis],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                id(5),
                1,
                1,
                keyforms,
            )),
        })?;
        edit.edit_motion(MotionEdit::Create {
            id: id(10),
            name: "Wave".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        if anchored {
            edit.create_bone(
                Some(id(2).into()),
                bone(Some(
                    zipzi_core::skeleton::SurfaceAnchor {
                        source: zipzi_core::SpaceParentId::Warp(id(5)),
                        point: [0.5, 0.5],
                        orient: false,
                    }
                    .into(),
                )),
            )?;
            edit.bind_meshes(
                vec![id(6)],
                zipzi_contract::kernel_commands::MeshBindTarget::Weighted { bones: vec![id(3)] },
                Default::default(),
                Default::default(),
                &Default::default(),
            )?;
        }
        Ok(())
    })?;
    Ok((sdk, setup))
}

#[test]
fn bone_and_warp_share_parameter_pose_before_timeline_motion() -> anyhow::Result<()> {
    use zipzi_animation::{MotionEditingPreview, MotionPreview};
    use zipzi_core::DrawableFrame;
    use zipzi_core::document::{AxisReduction, BindingGridEdit, GridOperation};
    let temp = tempfile::tempdir()?;
    let (mut sdk, setup) = sleeve_fixture(&temp, false)?;
    crate::support::publish_fixture(&mut sdk, "Return motion", |edit| {
        edit.edit_motion(MotionEdit::Create {
            id: id(12),
            name: "Return".into(),
            registration_id: id(13),
            destination: MotionContainer::Root,
        })?;
        edit.edit_motion_curve(
            &id(12),
            MotionCurveEdit::WriteBoneKey {
                bone: id(3),
                channel: BoneChannel::Rotation,
                track_id: id(14),
                key_id: id(15),
                time: 0.,
                value: Some(-15.),
            },
        )?;
        let document = edit.read_document()?;
        let mut wave = document.motion(&id(10)).unwrap().clone();
        let mut return_clip = document.motion(&id(12)).unwrap().clone();
        wave.fade_out = Some(1.);
        return_clip.fade_in = Some(1.);
        edit.replace_motion(wave)?;
        edit.replace_motion(return_clip)
    })?;

    #[track_caller]
    fn assert_vertex(frame: &DrawableFrame, radius: f32, degrees: f32) {
        let p = frame
            .drawables
            .iter()
            .find(|mesh| mesh.id == id(6))
            .unwrap()
            .positions[0];
        let angle = degrees.to_radians();
        assert!(
            (p.x - radius * angle.cos()).hypot(p.y - radius * angle.sin()) < 2e-5,
            "{p:?}, expected radius {radius} at {degrees}°"
        );
    }
    let path = temp.path().join("parameter-warp.zipzi");
    crate::support::save_fixture(&mut sdk, &path)?;
    let mut modeling = Document::open(&path)?;
    let bone = ObjectRef::new(ObjectKind::Bone, id(3));
    let angle = property::bone::ROTATION;
    modeling.select_object(bone.clone())?;
    modeling.edit_selected_parameter_keyforms(&id(4), ParameterKeyformAction::AddEndpoints)?;
    modeling.set_preview_parameter(&id(4), 1.)?;
    let scope = modeling.property_scope(&bone);
    let bone_binding = &scope.group("rotation").expect("bone angle cell").binding;
    modeling.set_object_property(&bone, angle.path, serde_json::json!(30.))?;
    modeling.undo()?;
    assert_eq!(
        modeling.property_values(&bone)?[&angle.key],
        PropertyValue::Float(20.)
    );
    modeling.redo()?;
    assert_eq!(modeling.property_scope(&bone), scope);
    assert_eq!(
        modeling.skeletal_document().bone(&id(3)).unwrap().setup,
        setup
    );

    for (value, radius, angle) in [(0., 0.5, 20.), (0.5, 0.75, 25.), (1., 1., 30.)] {
        modeling.set_preview_parameter(&id(4), value)?;
        assert_vertex(&modeling.snapshot()?.runtime_frame, radius, angle);
    }
    modeling.set_preview_parameter(&id(4), 0.5)?;
    assert!(!modeling.property_scope(&bone).member_editable("rotation"));
    assert_eq!(
        modeling.property_values(&bone)?[&angle.key],
        PropertyValue::Float(25.)
    );
    assert!(
        modeling
            .set_object_property(&bone, angle.path, serde_json::json!(80.))
            .is_err()
    );

    let path = temp.path().join("parameter-bone.zipzi");
    modeling.save(&path)?;
    let mut editor = crate::support::function_editor_from_document(Document::open(&path)?);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let document = editor.active_id().unwrap();
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: id(10),
            entry: None,
        },
    )?;
    let parameter = TimelineChannelId::Property(StateProperty::Parameter { parameter: id(4) });
    let rotation = TimelineChannelId::Property(StateProperty::Bone {
        bone: id(3),
        channel: BoneChannel::Rotation,
    });
    let write = |channel, value| TimelineCommand::WriteValue {
        channel,
        track_id: None,
        selected_key: None,
        value,
    };
    editor.execute_timeline(document, write(parameter.clone(), 1.))?;
    editor.seek_timeline(document, 0.5)?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .raw_value(&rotation, None, 0.5)?,
        30.
    );
    editor.execute_timeline(document, write(rotation.clone(), 45.))?;
    let motion = editor
        .document()
        .unwrap()
        .motion_definition(&id(10))
        .unwrap();
    assert_eq!(
        motion.skeletal.as_ref().unwrap().channels.scalars[0]
            .curve
            .initial
            .value,
        15.
    );
    let state = editor.document().unwrap().skeletal_document();
    let mut editing = MotionEditingPreview::new(&state);
    let mut result = MotionPreview::new(&state);
    let start = 0.5;
    result.schedule_motion(&id(10), start)?;
    for (time, angle) in [(0.25, 30.), (0.5, 45.), (0.75, 45.), (0.25, 30.)] {
        editing.sample(Some(&id(10)), time)?;
        assert_vertex(&editing.evaluate_drawables()?, 1., angle);
        let frame = result.seek(start + time)?;
        assert_eq!(frame.motion_positions[0].local_time, time);
        assert_vertex(&result.evaluate_drawables()?, 1., angle);
    }
    result.schedule_motion(&id(12), 1.)?;
    result.advance_to_with_progress(1.5, |_, _| true)?;
    let blended = result.evaluate_drawables()?;
    assert_vertex(&blended, 1., 26.25);
    result.seek(2.25)?;
    assert_vertex(&result.evaluate_drawables()?, 1., 15.);
    result.seek(1.5)?;
    assert_vertex(&result.evaluate_drawables()?, 1., 26.25);

    editor.seek_timeline(document, 0.)?;
    editor.execute_timeline(document, write(parameter, 0.))?;
    let projection = editor.timeline_projection().unwrap();
    assert_eq!(projection.raw_value(&rotation, None, 0.25)?, 20.);
    assert_eq!(projection.raw_value(&rotation, None, 0.5)?, 35.);
    let path = temp.path().join("parameter-bone-authored.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    let reopened = Document::open(&path)?.skeletal_document();
    assert_eq!(
        reopened.scene_binding(bone_binding),
        state.scene_binding(bone_binding)
    );
    let mut editing = MotionEditingPreview::new(&reopened);
    editing.sample(Some(&id(10)), 0.5)?;
    assert_vertex(&editing.evaluate_drawables()?, 0.5, 35.);

    let binding = reopened.scene_binding(bone_binding).unwrap();
    let mut collapsed = reopened.builder();
    collapsed.edit_binding_grid(
        BindingGridEdit::Edit {
            owner: binding.id.clone(),
            operation: GridOperation::RemoveAxis {
                axis_id: binding.axes[0].id.clone(),
                reduction: Some(AxisReduction::Resample(0.5)),
                keep_pending: false,
            },
        },
        Default::default(),
        &Default::default(),
    )?;
    let collapsed = collapsed.freeze()?.state;
    assert_eq!(collapsed.bone(&id(3)).unwrap().setup.rotation, 25.);
    let mut editing = MotionEditingPreview::new(&collapsed);
    editing.sample(Some(&id(10)), 0.5)?;
    assert_vertex(&editing.evaluate_drawables()?, 0.5, 40.);
    Ok(())
}

#[test]
fn imported_cubism_mesh_uses_the_same_bone_pose_and_motion_authoring() -> anyhow::Result<()> {
    use zipzi_animation::MotionEditingPreview;
    use zipzi_core::document::{MotionPoint, MotionTrackTarget};
    use zipzi_core::{BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack};
    use zipzi_sdk::MotionKeyMove;

    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/external_v42/model.model3.json");
    let (doc, _) = Document::import_model3(&source)?;
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let native = editor.document().unwrap().skeletal_document();
    let mut mesh = native.mesh(&native.mesh_order()[0]).unwrap().clone();
    let mesh_id = mesh.id.clone();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    crate::support::publish_host(
        &host,
        client,
        session,
        "Add a bone to the imported mesh",
        |edit| {
            edit.create_bone(
                Some(mesh.part_id.as_str().into()),
                Bone {
                    id: id(3),
                    name: "Mesh driver".into(),
                    parent_id: None,
                    length: 10.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: Default::default(),
                    ..Default::default()
                },
            )?;
            mesh.parent_id = Some(zipzi_core::SpaceParentId::Bone(id(3)));
            edit.replace_mesh(mesh)?;
            edit.create_parameter(Parameter {
                id: id(4),
                name: "Bone reach".into(),
                maximum: 1.,
                ..Default::default()
            })?;
            let axis = BindingAxis::new(id(4), vec![0., 1.]);
            edit.create_scene_binding(SceneBinding {
                id: id(7),
                axes: vec![axis],
                track: SceneTrack::Properties(zipzi_core::ShapeSamples::bone(
                    id(3),
                    false,
                    &zipzi_core::skeleton::BoneChannel::ALL[..7],
                    &[0., 6.].map(|x| BoneLocal {
                        x,
                        ..Default::default()
                    }),
                )),
            })?;
            for (clip, entry, name) in [(10, 11, "Timeline"), (12, 13, "SDK")] {
                edit.edit_motion(MotionEdit::Create {
                    id: id(clip),
                    name: name.into(),
                    registration_id: id(entry),
                    destination: MotionContainer::Root,
                })?;
            }
            edit.edit_motion(MotionEdit::CreateTrack {
                clip: id(12),
                id: id(16),
                key_id: id(17),
                time: 0.,
            })?;
            edit.edit_motion(MotionEdit::SetTrackTarget {
                id: id(16),
                target: MotionTrackTarget::Property {
                    key: zipzi_core::function::PropertyKey::Parameter { parameter: id(4) },
                },
            })?;
            edit.edit_motion_curve(
                &id(12),
                MotionCurveEdit::MoveKeys(vec![MotionKeyMove {
                    key: zipzi_sdk::MotionKeyRef {
                        track_id: id(16),
                        key_id: id(17),
                    },
                    point: MotionPoint {
                        time: 0.,
                        value: 1.,
                    },
                }]),
            )?;
            edit.edit_motion_curve(
                &id(12),
                MotionCurveEdit::WriteBoneKey {
                    bone: id(3),
                    channel: BoneChannel::X,
                    track_id: id(14),
                    key_id: id(15),
                    time: 0.5,
                    value: Some(3.),
                },
            )?;
            Ok(())
        },
    )?;
    editor.sync_runtime()?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: id(10),
            entry: None,
        },
    )?;
    let write = |channel, value| TimelineCommand::WriteValue {
        channel,
        value,
        track_id: None,
        selected_key: None,
    };
    editor.execute_timeline(
        document,
        write(
            TimelineChannelId::Property(StateProperty::Parameter { parameter: id(4) }),
            1.,
        ),
    )?;
    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(
        document,
        write(
            TimelineChannelId::Property(StateProperty::Bone {
                bone: id(3),
                channel: BoneChannel::X,
            }),
            9.,
        ),
    )?;
    let state = editor.document().unwrap().skeletal_document();
    let mut editing = MotionEditingPreview::new(&state);
    let vertex = |editing: &MotionEditingPreview| -> anyhow::Result<Vec2> {
        let frame = editing.evaluate_drawables()?;
        Ok(frame
            .drawables
            .iter()
            .find(|draw| draw.id == mesh_id)
            .unwrap()
            .positions[0])
    };
    editing.sample(None, 0.)?;
    let base = vertex(&editing)?;
    editing.sample(Some(&id(12)), 0.5)?;
    let sdk_vertex = vertex(&editing)?;
    assert!((sdk_vertex.x - base.x - 9.).abs() < 2e-5);
    editing.sample(Some(&id(10)), 0.25)?;
    assert!((vertex(&editing)?.x - base.x - 6.).abs() < 2e-5);
    editing.sample(Some(&id(10)), 0.5)?;
    let timeline_vertex = vertex(&editing)?;
    assert_eq!(timeline_vertex, sdk_vertex);
    assert_eq!(timeline_vertex.y, base.y);

    let copied = id(18);
    crate::support::publish_host(
        &host,
        client,
        session,
        "Duplicate and remove original motion",
        |edit| {
            edit.edit_motion(MotionEdit::DuplicateClip {
                source: id(10),
                id: copied.clone(),
                name: "Copy".into(),
                registration_id: id(19),
                destination: MotionContainer::Root,
            })?;
            edit.edit_motion(MotionEdit::DeleteClip { clip: id(10) })
        },
    )?;
    editor.sync_runtime()?;
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("cubism-with-bone.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    let doc = Document::open(&path)?;
    let reopened = doc.skeletal_document();
    assert!(reopened.motion(&id(10)).is_none());
    let track = |clip: &zipzi_core::document::MotionClipView| {
        let track = &clip.skeletal.as_ref().unwrap().channels.scalars[0];
        (track.id.clone(), track.initial_key_id.clone())
    };
    assert_ne!(
        track(state.motion(&id(10)).unwrap()),
        track(reopened.motion(&copied).unwrap())
    );
    let mut editing = MotionEditingPreview::new(&reopened);
    editing.sample(Some(&copied), 0.5)?;
    assert_eq!(vertex(&editing)?, timeline_vertex);

    let original_key = track(reopened.motion(&copied).unwrap());
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: copied.clone(),
            entry: None,
        },
    )?;
    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(
        document,
        write(
            TimelineChannelId::Property(StateProperty::Bone {
                bone: id(3),
                channel: BoneChannel::X,
            }),
            10.,
        ),
    )?;
    let updated = editor.document().unwrap().skeletal_document();
    assert_eq!(track(updated.motion(&copied).unwrap()), original_key);
    let mut editing = MotionEditingPreview::new(&updated);
    editing.sample(Some(&copied), 0.5)?;
    assert!((vertex(&editing)?.x - base.x - 10.).abs() < 2e-5);
    Ok(())
}

#[test]
fn canvas_rotation_uses_presented_setup_keyform_and_motion_poses() -> anyhow::Result<()> {
    use zipzi_core::{BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack};
    use zipzi_editor_core::property::bone::ROTATION;

    fn ring(origin: ViewportPoint, angle: f32) -> ViewportPoint {
        let (s, c) = angle.to_radians().sin_cos();
        ViewportPoint {
            x: origin.x + 24. * c,
            y: origin.y - 24. * s,
        }
    }

    fn present_motion(
        editor: &mut Editor,
        evaluator: &mut AnimationEvaluator,
        binding: ViewportBinding,
    ) -> anyhow::Result<AnimationViewportIdentity> {
        let request = editor.animation_request().unwrap();
        let pose = evaluator.evaluate(&request, |_, _| true)?;
        let (identity, transform) = editor
            .animation_viewport_request(binding, pose.identity)
            .unwrap();
        assert!(editor.present_animation_canvas(
            identity,
            pose.snapshot,
            Some((pose.geometry.unwrap(), transform))
        ));
        Ok(identity)
    }

    let temp = tempfile::tempdir()?;
    let path = temp.path().join("canvas-forearm.zipzi");
    let mut sdk =
        crate::support::fixture_session(&id(1), Canvas::new(100., 100., Vec2::default(), 1.))?;
    crate::support::publish_fixture(&mut sdk, "Forearm and empty motion", |edit| {
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: id(2),
                ..Default::default()
            },
        )?;
        edit.create_bone(
            Some(id(2).into()),
            Bone {
                id: id(3),
                name: "Forearm".into(),
                length: 20.,
                setup: BoneLocal {
                    rotation: 20.,
                    ..Default::default()
                },
                parent_id: None,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                ..Default::default()
            },
        )?;
        edit.create_parameter(Parameter {
            id: id(4),
            name: "AngleX".into(),
            maximum: 30.,
            default_value: 30.,
            ..Default::default()
        })?;
        edit.edit_motion(MotionEdit::Create {
            id: id(5),
            name: "Wave".into(),
            registration_id: id(6),
            destination: MotionContainer::Root,
        })
    })?;
    crate::support::save_fixture(&mut sdk, &path)?;
    let mut editor = crate::support::editor_from_document(Document::open(&path)?);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 400.,
        height: 400.,
        scale_factor: 1.,
    });
    let modeling = editor.primary_viewport_binding().unwrap();
    let doc = modeling.document;
    let bone = ObjectRef::new(ObjectKind::Bone, id(3));
    let angle = |editor: &Editor| {
        editor.document().unwrap().property_values(&bone).unwrap()[&ROTATION.key]
            .number()
            .unwrap()
    };
    let down = |editor: &mut Editor, binding, point| {
        editor.begin_canvas_gesture(binding, point, false, false, false)
    };
    let release = |editor: &mut Editor, token, point| {
        editor.update_canvas_gesture(token, CanvasInput::Up { point })
    };
    let near = |actual: f64, expected: f64| {
        assert!((actual - expected).abs() < 0.001, "{actual} != {expected}")
    };

    editor.execute(EditorCommand::SelectObject(bone.clone()))?;
    editor.set_viewport_zoom(modeling, 2.5, None)?;
    let setup_frame = editor.preview_for(modeling)?.canvas.unwrap();
    assert!(editor.present_frame(setup_frame));
    let origin = editor.overlay_for_viewport(modeling).bones[0].origin;
    let token = down(&mut editor, modeling, ring(origin, 20.))?
        .capture
        .unwrap();
    release(&mut editor, token, ring(origin, 45.))?;
    near(angle(&editor), 45.);
    editor.execute(EditorCommand::Undo)?;
    near(angle(&editor), 20.);
    editor.execute(EditorCommand::Redo)?;
    near(angle(&editor), 45.);
    editor.execute(EditorCommand::Undo)?;

    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let session = editor.document().unwrap().runtime_session_id();
    crate::support::publish_host(&host, client, session, "Bind AngleX", |edit| {
        let axis = BindingAxis::new(id(4), vec![0., 30.]);
        edit.create_scene_binding(SceneBinding {
            id: id(7),
            axes: vec![axis],
            track: SceneTrack::Properties(zipzi_core::ShapeSamples::bone(
                id(3),
                false,
                &zipzi_core::skeleton::BoneChannel::ALL[..7],
                &[20., 30.].map(|rotation| BoneLocal {
                    rotation,
                    ..Default::default()
                }),
            )),
        })
    })?;
    editor.sync_runtime()?;
    editor.open_character_axis(doc, &id(4))?;
    let modeling = editor.primary_viewport_binding().unwrap();

    let frame = editor.preview_for(modeling)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    near(angle(&editor), 30.);
    let token = down(&mut editor, modeling, ring(origin, 30.))?
        .capture
        .unwrap();
    release(&mut editor, token, ring(origin, 45.))?;
    near(angle(&editor), 45.);
    near(
        f64::from(
            editor
                .document()
                .unwrap()
                .skeletal_document()
                .bone(&id(3))
                .unwrap()
                .setup
                .rotation,
        ),
        20.,
    );
    editor.execute(EditorCommand::Undo)?;
    near(angle(&editor), 30.);

    // An intermediate pose is sampled in the same draft as the handle edit.
    editor.locate_function_input(doc, 15.)?;
    let frame = editor.preview_for(modeling)?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let history = editor.document().unwrap().history_lengths();
    let token = down(&mut editor, modeling, ring(origin, 25.))?
        .capture
        .unwrap();
    release(&mut editor, token, ring(origin, 42.))?;
    near(angle(&editor), 42.);
    assert_eq!(
        editor.document().unwrap().history_lengths().0,
        history.0 + 1
    );
    editor.execute(EditorCommand::Undo)?;
    assert!(
        !editor
            .document()
            .unwrap()
            .parameter_timeline()
            .unwrap()
            .has_keyform(0)
    );
    near(angle(&editor), 25.);
    editor.locate_function_input(doc, 30.)?;

    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 600.,
        height: 350.,
        scale_factor: 1.,
    });
    let animation = editor.primary_viewport_binding().unwrap();
    editor.set_viewport_zoom(animation, 1.5, None)?;
    editor.select_motion(
        doc,
        MotionSelection {
            clip_id: id(5),
            entry: None,
        },
    )?;
    editor.pause_animation();
    editor.set_animation_preview_mode(doc, AnimationPreviewMode::Editing)?;
    let animation = editor.primary_viewport_binding().unwrap();
    let mut evaluator = AnimationEvaluator::default();
    let channel = TimelineChannelId::Property(StateProperty::Bone {
        bone: id(3),
        channel: BoneChannel::Rotation,
    });
    let keys = |editor: &Editor| {
        let projection = editor.timeline_projection().unwrap();
        let track = &projection.channel(&channel).unwrap().tracks[0];
        projection.tracks[track].keys.clone()
    };
    let first = present_motion(&mut editor, &mut evaluator, animation)?;
    let bone_overlay = editor.animation_object_overlay(first).bones[0].clone();
    let origin = bone_overlay.origin;
    let token = down(&mut editor, animation, origin)?.capture.unwrap();
    assert!(!release(&mut editor, token, origin)?.model_changed);
    let token = down(&mut editor, animation, ring(origin, 30.))?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ring(origin, 40.),
            left_down: true,
        },
    )?;
    let candidate = present_motion(&mut editor, &mut evaluator, animation)?;
    let overlay = editor.animation_object_overlay(candidate);
    let b = &overlay.bones[0];
    near(
        f64::from(
            (b.origin.y - b.tip.y)
                .atan2(b.tip.x - b.origin.x)
                .to_degrees(),
        ),
        40.,
    );
    release(&mut editor, token, ring(origin, 45.))?;
    near(f64::from(keys(&editor)[0].value), 15.);

    editor.seek_timeline(doc, 12. / 30.)?;
    assert!(editor.can_display_animation_viewport(candidate));
    assert!(down(&mut editor, animation, ring(origin, 45.)).is_err());
    present_motion(&mut editor, &mut evaluator, animation)?;
    let token = down(&mut editor, animation, ring(origin, 45.))?
        .capture
        .unwrap();
    release(&mut editor, token, ring(origin, 65.))?;
    let written = keys(&editor);
    assert_eq!(written.len(), 2);
    near(written[1].time, 0.4);
    near(f64::from(written[1].value), 35.);

    present_motion(&mut editor, &mut evaluator, animation)?;
    let token = down(&mut editor, animation, ring(origin, 65.))?
        .capture
        .unwrap();
    release(&mut editor, token, ring(origin, 60.))?;
    let changed = keys(&editor);
    assert_eq!(changed[1].reference, written[1].reference);
    near(f64::from(changed[1].value), 30.);
    editor.execute(EditorCommand::Undo)?;
    near(f64::from(keys(&editor)[1].value), 35.);
    editor.execute(EditorCommand::Redo)?;
    near(f64::from(keys(&editor)[1].value), 30.);

    present_motion(&mut editor, &mut evaluator, animation)?;
    let token = down(&mut editor, animation, ring(origin, 60.))?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ring(origin, 90.),
            left_down: true,
        },
    )?;
    editor.dispatch(editor.command_for_viewport(
        CommandId::CancelGesture,
        animation,
        CommandSource::Shortcut,
    ))?;
    assert!(editor.timeline_edit().is_none());
    assert_eq!(keys(&editor)[1].reference, written[1].reference);
    near(f64::from(keys(&editor)[1].value), 30.);

    present_motion(&mut editor, &mut evaluator, animation)?;
    let token = down(&mut editor, animation, ring(origin, 60.))?
        .capture
        .unwrap();
    editor.update_canvas_gesture(
        token,
        CanvasInput::Move {
            point: ring(origin, 75.),
            left_down: true,
        },
    )?;
    editor.set_workspace(LayoutTemplate::Modeling)?;
    release(&mut editor, token, ring(origin, 80.))?;
    let modeling = editor.primary_viewport_binding().unwrap();
    near(
        f64::from(
            editor
                .viewport_state(doc, modeling.viewport)
                .unwrap()
                .view
                .zoom,
        ),
        2.5,
    );
    editor.set_workspace(LayoutTemplate::Animation)?;
    let animation = editor.primary_viewport_binding().unwrap();
    near(
        f64::from(
            editor
                .viewport_state(doc, animation.viewport)
                .unwrap()
                .view
                .zoom,
        ),
        1.5,
    );
    near(f64::from(keys(&editor)[1].value), 30.);
    // A fractional edit inserts its own key and leaves frame 12 intact.
    editor.seek_timeline(doc, 11.6 / 30.)?;
    present_motion(&mut editor, &mut evaluator, animation)?;
    let token = down(&mut editor, animation, ring(origin, 60.))?
        .capture
        .unwrap();
    near(f64::from(editor.animation().unwrap().edit_time), 11.6 / 30.);
    release(&mut editor, token, ring(origin, 75.))?;
    let updated = keys(&editor);
    near(updated[1].time, 11.6 / 30.);
    assert_eq!(updated[2].reference, written[1].reference);
    near(f64::from(updated[2].value), 30.);
    Ok(())
}

#[test]
fn canvas_joint_translation_writes_changed_axes_atomically() -> anyhow::Result<()> {
    joint_translation(false)
}

#[test]
fn bone_transform_motion_inverts_mirrored_parent_and_only_fills_missing_keys() -> anyhow::Result<()>
{
    joint_translation(true)
}

fn joint_translation(keyboard: bool) -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("joint.zipzi");
    let mut sdk =
        crate::support::fixture_session(&id(1), Canvas::new(160., 160., Vec2::default(), 1.))?;
    crate::support::publish_fixture(&mut sdk, "Two bones and an empty motion", |commands| {
        crate::support::insert_fixture_part(
            commands,
            Part {
                id: id(2),
                ..Default::default()
            },
        )?;
        for (id_num, parent, pose) in [
            (
                3,
                None,
                BoneLocal {
                    rotation: 90.,
                    scale_x: -2.,
                    scale_y: 3.,
                    ..Default::default()
                },
            ),
            (
                4,
                Some(id(3)),
                BoneLocal {
                    x: 8.,
                    ..Default::default()
                },
            ),
        ] {
            commands.create_bone(
                Some(id(2).into()),
                Bone {
                    id: id(id_num),
                    name: format!("Bone {id_num}"),
                    length: 10.,
                    parent_id: (Option::<String>::from(parent))
                        .map(zipzi_core::SpaceParentId::Bone),
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    setup: pose,
                    ..Default::default()
                },
            )?;
        }
        commands.edit_motion(MotionEdit::Create {
            id: id(5),
            name: "Wave".into(),
            registration_id: id(6),
            destination: MotionContainer::Root,
        })
    })?;
    crate::support::save_fixture(&mut sdk, &path)?;
    let mut editor = crate::support::function_editor_from_document(Document::open(&path)?);
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.set_canvas_metrics(ViewportMetrics {
        width: 420.,
        height: 360.,
        scale_factor: 1.,
    });
    let binding = editor.primary_viewport_binding().unwrap();
    let document = binding.document;
    editor.set_viewport_zoom(binding, 1., None)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: id(5),
            entry: None,
        },
    )?;
    editor.pause_animation();
    let binding = editor.primary_viewport_binding().unwrap();
    editor.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
    let mut evaluator = AnimationEvaluator::default();
    let mut show = |editor: &mut Editor| -> anyhow::Result<ViewportPoint> {
        editor.invalidate_animation_requests();
        let request = editor.animation_request().unwrap();
        let evaluated = evaluator.evaluate(&request, |_, _| true)?;
        let (identity, transform) = editor
            .animation_viewport_request(binding, evaluated.identity)
            .unwrap();
        assert!(editor.present_animation_canvas(
            identity,
            evaluated.snapshot,
            Some((evaluated.geometry.unwrap(), transform))
        ));
        Ok(editor.animation_object_overlay(identity).bones[1].origin)
    };
    let peer = ViewportId::new();
    editor.register_viewport(peer);
    editor.set_viewport_metrics(peer, editor.viewport_metrics(binding.viewport).unwrap());
    let peer = editor.viewport_binding(peer).unwrap();
    if keyboard {
        let child = ObjectRef::new(ObjectKind::Bone, id(4));
        let parent = ObjectRef::new(ObjectKind::Bone, id(3));
        editor.select_workspace_objects(document, vec![parent.clone(), child.clone()])?;
        let origin = show(&mut editor)?;
        let translate =
            editor.command_for_viewport(CommandId::BoneTranslate, binding, CommandSource::Shortcut);
        let group = editor.command_for_viewport(
            CommandId::BoneKeyTransform,
            binding,
            CommandSource::Shortcut,
        );
        assert!(!editor.command_available(group));
        editor.dispatch(translate)?;
        assert!(editor.bone_transform(peer).is_none());
        let history = editor.document().unwrap().history_lengths().0;
        let nudge = editor.begin_bone_nudge(binding, NudgeDirection::Right, 1.)?;
        assert!(!editor.command_available(group));
        nudge.finish(&mut editor)?;
        let result = show(&mut editor)?;
        assert!((result.x - origin.x - 1.).abs() < 1e-4 && (result.y - origin.y).abs() < 1e-4);
        let channel =
            |bone, channel| TimelineChannelId::Property(StateProperty::Bone { bone, channel });
        let x = channel(id(4), BoneChannel::X);
        let y = channel(id(4), BoneChannel::Y);
        let parent_x = channel(id(3), BoneChannel::X);
        assert_ne!(editor.motion_field_key_at_head(&x), Some(true));
        assert_eq!(editor.motion_field_key_at_head(&y), Some(true));
        let value = editor.motion_field_value(&y).unwrap();
        assert!((value + 1. / 3.).abs() < 1e-4);
        editor.dispatch(group)?;
        show(&mut editor)?;
        assert_eq!(editor.motion_field_key_at_head(&x), Some(true));
        assert_eq!(editor.motion_field_value(&y), Some(value));
        assert_ne!(editor.motion_field_key_at_head(&parent_x), Some(true));
        editor.dispatch(group)?;
        assert_eq!(editor.document().unwrap().history_lengths().0, history + 2);
        editor.execute(EditorCommand::Undo)?;
        assert_ne!(editor.motion_field_key_at_head(&x), Some(true));
        assert_eq!(editor.motion_field_key_at_head(&y), Some(true));
        // A locked existing Y blocks adding even the missing X in the pair.
        let track = editor
            .timeline_projection()
            .unwrap()
            .channel(&y)
            .unwrap()
            .tracks[0]
            .clone();
        let host = editor.runtime_host();
        let client = host.write().register_client()?;
        let session = editor.document().unwrap().runtime_session_id();
        crate::support::publish_host(&host, client, session, "Lock Y", |commands| {
            let state = commands.read_document()?;
            let mut flags = state.editor_state().clone();
            flags.objects.entry(track.clone()).or_default().locked = true;
            commands.replace_editor_state(flags)
        })?;
        editor.sync_runtime()?;
        show(&mut editor)?;
        let before = editor.document().unwrap().history_lengths();
        assert!(editor.dispatch(group).is_err());
        assert_ne!(editor.motion_field_key_at_head(&x), Some(true));
        assert_eq!(editor.document().unwrap().history_lengths(), before);
        return Ok(());
    }
    let joint = show(&mut editor)?;
    let down = |editor: &mut Editor, point| {
        editor.begin_canvas_gesture(binding, point, false, false, false)
    };
    let history = editor.document().unwrap().history_lengths();
    let token = down(&mut editor, joint)?.capture.unwrap();
    assert!(editor.set_viewport_zoom(binding, 2., None).is_err());
    assert!(editor.fit_viewport(binding).is_err());
    assert!(editor.begin_viewport_navigation(binding).is_err());
    assert!(editor.begin_viewport_navigation(peer).is_err());
    assert!(editor.viewport_interaction_valid(token));
    editor.set_viewport_zoom(peer, 2., None)?;
    let target = ViewportPoint {
        x: joint.x - 9.,
        y: joint.y + 8.,
    };
    editor.update_canvas_gesture(token, CanvasInput::Up { point: target })?;
    let joint = show(&mut editor)?;
    assert!((joint.x - target.x).hypot(joint.y - target.y) < 0.0001);
    assert_eq!(
        editor.document().unwrap().history_lengths().0,
        history.0 + 1
    );
    let baseline = editor.timeline_projection().unwrap();
    let track = |channel| {
        baseline
            .channel(&TimelineChannelId::Property(StateProperty::Bone {
                bone: id(4),
                channel,
            }))
            .unwrap()
            .tracks[0]
            .clone()
    };
    let x = track(BoneChannel::X);
    let y = track(BoneChannel::Y);
    assert_ne!(x, y);
    assert!((baseline.tracks[&x].keys[0].value - 4.).abs() < 0.0001);
    assert!((baseline.tracks[&y].keys[0].value - 3.).abs() < 0.0001);
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let session = editor.document().unwrap().runtime_session_id();
    crate::support::publish_host(&host, client, session, "Lock the Y channel", |commands| {
        let state = commands.read_document()?;
        let mut flags = state.editor_state().clone();
        flags.objects.entry(y.clone()).or_default().locked = true;
        commands.replace_editor_state(flags)
    })?;
    editor.sync_runtime()?;
    let joint = show(&mut editor)?;
    assert!(down(&mut editor, joint).is_err());
    assert!(editor.timeline_edit().is_none());
    assert_eq!(
        editor.timeline_projection().unwrap().tracks[&x].keys[0].value,
        baseline.tracks[&x].keys[0].value
    );
    Ok(())
}

#[test]
fn constraint_workflow_authors_scalar_and_physics_reset_keys() -> anyhow::Result<()> {
    use zipzi_core::skeleton::ConstraintChannel;
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&file)?;
    let model = doc.skeletal_document();
    let constraint = model.skeletal_constraint_order()[0].clone();
    let setup = model.skeletal_constraint(&constraint).unwrap().clone();
    let imported = model.motion_order()[0].clone();
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    editor.set_workspace(LayoutTemplate::Animation)?;
    let panel = TimelineId::new();
    editor.set_timeline_visible(panel, true);
    let clip = editor.create_timeline_motion(document)?;
    let channel = TimelineChannelId::Property(StateProperty::Constraint {
        constraint: constraint.clone(),
        channel: ConstraintChannel::Damping,
    });
    for (time, val) in [(0., 0.1), (0.5, 0.7), (0.5, 0.9)] {
        editor.seek_timeline(document, time)?;
        editor.execute_timeline(
            document,
            TimelineCommand::WriteValue {
                channel: channel.clone(),
                track_id: None,
                selected_key: None,
                value: val,
            },
        )?;
    }
    let projection = editor.timeline_projection().unwrap();
    assert_eq!(
        projection.channel(&channel).unwrap().input_range(),
        Some((0., f32::MAX))
    );
    let mass = TimelineChannelId::Property(StateProperty::Constraint {
        constraint: constraint.clone(),
        channel: ConstraintChannel::Mass,
    });
    assert_eq!(
        projection.channel(&mass).unwrap().input_range(),
        Some((0.0_f32.next_up(), f32::MAX))
    );
    let track = &projection.tracks[&projection.channel(&channel).unwrap().tracks[0]];
    assert_eq!(track.keys.len(), 2);
    assert!(
        projection
            .curve_settings([&track.keys[0].reference], false)
            .disabled
            .is_none()
    );
    assert!((projection.raw_value(&channel, None, 0.25)? - 0.5).abs() < 1e-5);
    let reset = TimelineChannelId::PhysicsReset(constraint.clone());
    let insert = || TimelineCommand::InsertKey {
        channel: reset.clone(),
        track_id: None,
        selected_key: None,
    };
    editor.execute_timeline(document, insert())?;
    let r = editor.timeline_projection().unwrap();
    let first = r.tracks[&r.channel(&reset).unwrap().tracks[0]].keys[0]
        .reference
        .clone();
    editor.execute_timeline(document, insert())?;
    editor.execute_timeline(
        document,
        TimelineCommand::Delete {
            keys: vec![first.clone()],
            events: vec![],
        },
    )?;
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .channel(&reset)
            .unwrap()
            .tracks
            .is_empty()
    );
    editor.execute(EditorCommand::Undo)?;
    assert!(editor.timeline_projection().unwrap().key(&first).is_some());
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: imported,
            entry: None,
        },
    )?;
    editor.seek_timeline(document, 0.75)?;
    editor.execute_timeline(document, insert())?;
    let r = editor.timeline_projection().unwrap();
    assert_eq!(
        r.tracks[&r.channel(&reset).unwrap().tracks[0]].keys.len(),
        2
    );
    assert_ne!(r.clip_id, clip);
    assert_eq!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .skeletal_constraint(&constraint),
        Some(&setup)
    );
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("constraint-keys.zipzi");
    let mut saved = editor.prepare_save(document, &dest, false)?.run();
    editor.finish_save(&mut saved)?;
    let reopened = Document::open(&dest)?.skeletal_document();
    assert_eq!(
        reopened.motion(&clip),
        editor.document().unwrap().skeletal_document().motion(&clip)
    );
    Ok(())
}

#[test]
fn surface_dependencies_follow_independent_pose_inputs_through_a_warp_but_exclude_tint()
-> anyhow::Result<()> {
    use zipzi_core::{
        BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack, ShapeSamples,
        SpaceParentId,
    };
    use zipzi_sdk::dependencies::{DependencyRelation as R, ParameterInfluenceIndex};
    let temp = tempfile::tempdir()?;
    let (mut sdk, _) = sleeve_fixture(&temp, true)?;
    crate::support::publish_fixture(&mut sdk, "Sample a pivot below the sleeve", |edit| {
        let setup = BoneLocal {
            x: 0.5,
            y: 0.5,
            ..Default::default()
        };
        edit.create_bone(
            None,
            Bone {
                id: id(12),
                parent_id: SpaceParentId::warp(id(5)),
                setup,
                ..Default::default()
            },
        )?;
        let mut root = edit.read_document()?.bone(&id(3)).unwrap().clone();
        let anchor = std::sync::Arc::make_mut(root.surface_anchor.as_mut().unwrap());
        anchor.source = SpaceParentId::Bone(id(12));
        anchor.point = [0., 0.];
        edit.set_bone_properties(root, None)?;
        let mut next = setup;
        next.x += 0.1;
        next.appearance.opacity = 0.5;
        for (n, channel) in [(13, BoneChannel::X), (15, BoneChannel::Opacity)] {
            edit.create_parameter(Parameter {
                id: id(n),
                name: format!("{channel:?}"),
                minimum: 0.,
                maximum: 1.,
                ..Default::default()
            })?;
            edit.create_scene_binding(SceneBinding {
                id: id(n + 1),
                axes: vec![BindingAxis::new(id(n), vec![0., 1.])],
                track: SceneTrack::Properties(ShapeSamples::bone(
                    id(12),
                    false,
                    &[channel],
                    &[setup, next],
                )),
            })?;
        }
        Ok(())
    })?;
    let path = temp.path().join("anchor.zipzi");
    crate::support::save_fixture(&mut sdk, &path)?;
    let doc = Document::open(&path)?;
    let index = ParameterInfluenceIndex::new(&doc.skeletal_document());
    let anchor = ObjectRef::new(ObjectKind::Bone, id(3));
    let view = doc.parameter_visuals_for_targets(std::slice::from_ref(&anchor));
    for (n, source) in [
        (4, ObjectRef::new(ObjectKind::Deformer, id(5))),
        (13, ObjectRef::new(ObjectKind::Bone, id(12))),
    ] {
        let paths = index.paths(&id(n), 0, 100).paths;
        let to_root = paths
            .iter()
            .find(|p| p.nodes.last().unwrap().id == id(3))
            .unwrap();
        assert_eq!(to_root.relations.last(), Some(&R::SurfaceAnchor));
        if n == 4 {
            assert_eq!(to_root.relations[2], R::DeformParent);
        }
        assert!(
            paths
                .iter()
                .any(|p| p.relations.ends_with(&[R::SurfaceAnchor, R::Skinning]))
        );
        assert_eq!(view[&id(n)].indirect_source, Some(source));
    }
    assert!(!view[&id(15)].matches_filter());
    assert!(
        index
            .paths(&id(15), 0, 100)
            .paths
            .iter()
            .all(|p| !p.relations.contains(&R::SurfaceAnchor))
    );
    assert!(
        doc.object_index()
            .outgoing(&anchor)
            .any(|r| r.kind == RelationKind::SurfaceAnchor && r.target.id == id(12))
    );
    Ok(())
}

#[test]
fn anchored_bone_uses_surface_base_for_keys_and_projects_weight_lines() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let (mut sdk, _) = sleeve_fixture(&temp, true)?;
    let path = temp.path().join("anchor.zipzi");
    crate::support::save_fixture(&mut sdk, &path)?;
    let mut doc = Document::open(&path)?;
    let projection = TimelineProjection::new(&doc, &id(10))?;
    let channel = TimelineChannelId::Property(StateProperty::Bone {
        bone: id(3),
        channel: BoneChannel::X,
    });
    assert_eq!(projection.raw_value(&channel, None, 0.)?, 0.5);
    assert_eq!(
        projection.bone_contribution(projection.channel(&channel).unwrap(), 0., 0.5)?,
        0.
    );

    doc.navigate(ObjectRef::new(ObjectKind::Mesh, id(6)))?;
    let mut editor = crate::support::editor_from_document(doc);
    editor.set_canvas_metrics(ViewportMetrics {
        width: 512.,
        height: 512.,
        scale_factor: 1.,
    });
    editor.execute(EditorCommand::SetTool(ToolId::BoneWeights))?;
    let frame = editor.preview()?.canvas.unwrap();
    assert!(editor.present_frame(frame));
    let overlay = editor.overlay();
    assert!(!overlay.weight_pies.is_empty());
    assert_eq!(overlay.warp_frame_lines.len(), 16);
    Ok(())
}

#[test]
fn imported_handles_warn_before_conversion_and_undo_restores_the_polyline() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bone.json");
    std::fs::write(
        &path,
        r#"{"skeleton":{"spine":"4.3.26","images":"."},
        "bones":[{"name":"root"}],"animations":{"move":{"bones":{"root":{"rotate":[
        {"curve":[0.33333334,0,0.6666667,1]},
        {"time":1,"value":1,"curve":[1.3333334,1,1.6666666,2]},
        {"time":2,"value":2},{"time":3,"value":2}]}}}}}"#,
    )?;
    let (document, _) = Document::import_spine(&path)?;
    let motion = document.motion_resources()[0].selection.clone();
    let mut editor = Editor::from_document(document);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let document = editor.active_id().unwrap();
    editor.select_motion(document, motion)?;
    let original = editor.timeline_projection().unwrap();
    let track = original.tracks.values().next().unwrap();
    let first = &track.keys[0].reference;
    let second = &track.keys[1].reference;
    let third = &track.keys[2].reference;
    let controls = original.display_handles(second).unwrap();
    let untouched = original.display_handles(third).unwrap();
    let settings = original.curve_settings([first], false);
    assert!(settings.sampled && settings.converts_samples);
    let mixed = original.curve_settings([first, third], false);
    assert!(mixed.converts_samples && !mixed.sampled);
    assert_eq!(mixed.interpolation, TimelineMixed::Mixed);
    let sample =
        |p: &TimelineProjection, time| p.raw_value(&track.channel, Some(&first.track_id), time);
    assert!((sample(&original, 0.25)? - 0.16).abs() < 1e-4);
    editor.execute_timeline(
        document,
        TimelineCommand::Interpolation {
            keys: vec![first.clone()],
            kind: MotionInterpolation::Bezier,
        },
    )?;
    let converted = editor.timeline_projection().unwrap();
    assert!(!converted.curve_settings([first], false).converts_samples);
    assert!((sample(&converted, 0.25)? - 0.15625).abs() < 1e-4);
    let after = converted.display_handles(second).unwrap();
    assert_eq!(
        [controls.control1, controls.control2],
        [after.control1, after.control2]
    );
    let check_mixed = |p: &TimelineProjection| -> anyhow::Result<()> {
        let mixed = p.curve_settings([first, second], false);
        assert!(mixed.converts_samples && !mixed.sampled);
        assert!(p.curve_settings([second], false).sampled);
        let imported = p.display_handles(third).unwrap();
        assert_eq!(
            [imported.control1, imported.control2],
            [untouched.control1, untouched.control2]
        );
        for (time, expected) in [(1.75, 1.84), (0.25, 0.15625), (1.25, 1.16), (0.75, 0.84375)] {
            assert!((sample(p, time)? - expected).abs() < 1e-5, "time={time}");
        }
        Ok(())
    };
    check_mixed(&converted)?;
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        sample(&editor.timeline_projection().unwrap(), 0.25)?,
        sample(&original, 0.25)?
    );
    editor.execute(EditorCommand::Redo)?;
    editor.seek_timeline(document, 0.5)?;
    editor.execute_timeline(
        document,
        TimelineCommand::InsertKey {
            channel: track.channel.clone(),
            track_id: Some(first.track_id.clone()),
            selected_key: None,
        },
    )?;
    let split = editor.timeline_projection().unwrap();
    assert_eq!(split.tracks[&first.track_id].keys.len(), 5);
    check_mixed(&split)?;
    editor.execute(EditorCommand::Undo)?;
    check_mixed(&editor.timeline_projection().unwrap())?;
    editor.execute(EditorCommand::Redo)?;
    let saved = dir.path().join("mixed.zipzi");
    let save = editor.prepare_save(document, &saved, false)?;
    editor.finish_save(&mut save.run())?;
    let reopened = TimelineProjection::new(&Document::open(&saved)?, &original.clip_id)?;
    assert_eq!(reopened.tracks[&first.track_id].keys.len(), 5);
    check_mixed(&reopened)?;
    Ok(())
}
