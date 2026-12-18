use super::common::*;
use zipzi_editor_core::*;

fn retime_through_sdk(editor: &mut Editor, moving_time: f64) -> anyhow::Result<()> {
    use zipzi_sdk::{MotionCurveEdit, MotionRetimeFixedEnd};
    let document = editor.document().unwrap();
    let session = document.runtime_session_id();
    let clip = editor
        .animation()
        .unwrap()
        .motion
        .as_ref()
        .unwrap()
        .clip_id
        .clone();
    let view = editor.timeline_view().unwrap();
    let change = MotionCurveEdit::RetimeSelection {
        keys: view.keys.iter().map(TimelineKeyRef::sdk).collect(),
        events: view.events.iter().cloned().collect(),
        fixed_end: MotionRetimeFixedEnd::Earliest,
        moving_time,
    };
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    crate::support::publish_host(&host, client, session, "SDK retime", |commands| {
        commands.edit_motion_curve(&clip, change)
    })?;
    editor.sync_runtime()?;
    Ok(())
}

#[test]
fn retimed_parameter_bone_mesh_and_attachment_keys_survive_copy_delete_and_reopen()
-> anyhow::Result<()> {
    use std::sync::Arc;
    use zipzi_core::document::{
        MotionCurve, MotionEvent, MotionKey, MotionSegment, MotionTrack, MotionTrackTarget,
    };
    use zipzi_project::{ProjectImporter, ProjectIo, ResourceStore};

    let temp = tempfile::tempdir()?;
    std::fs::write(
        temp.path().join("page.png"),
        include_bytes!("../../fixtures/accent.png"),
    )?;
    std::fs::write(
        temp.path().join("rig.atlas"),
        "page.png\nsize: 1,1\ntile\nbounds: 0,0,1,1",
    )?;
    let json = temp.path().join("rig.json");
    std::fs::write(
        &json,
        r#"{
            "skeleton":{"spine":"4.3.26"},
            "bones":[{"name":"root"}],
            "slots":[{"name":"face","bone":"root","attachment":"tile"}],
            "skins":[{"name":"default","attachments":{"face":{"tile":{"width":2,"height":2}}}}],
            "animations":{"wave":{
                "bones":{"root":{"translatex":[{"curve":[0.18,1.1,0.31,14]},{"time":0.5,"value":10},{"time":1,"value":20}]}},
                "slots":{"face":{"attachment":[{"name":"tile"},{"time":0.5},{"time":1,"name":"tile"}]}}
            }}
        }"#,
    )?;
    let imported = ProjectImporter::default().import_spine(&json)?;
    let motion_id = imported.document.motion_order()[0].clone();
    let mut clip = imported.document.motion(&motion_id).unwrap().clone();
    clip.tracks.push(MotionTrack {
        id: id(8),
        target: MotionTrackTarget::Property {
            key: zipzi_core::function::PropertyKey::Parameter { parameter: id(2) },
        },
        initial: MotionKey {
            id: id(10),
            time: 0.,
            value: 0.,
        },
        segments: Arc::new(vec![MotionSegment::new(
            MotionKey {
                id: id(11),
                time: 0.5,
                value: 1.,
            },
            MotionCurve::Linear {},
        )]),
        fade_in: None,
        fade_out: None,
        extensions: Default::default(),
    });
    clip.events.push(MotionEvent {
        id: id(40),
        time: 0.25,
        value: "Cue".into(),
        extensions: Default::default(),
        skeletal: None,
    });
    let mut builder = imported.document.builder();
    builder.create_parameter(zipzi_core::Parameter {
        id: id(2),
        name: "X".into(),
        runtime_id: "ParamX".into(),
        maximum: 1.,
        ..Default::default()
    })?;
    builder.replace_motion(clip.clone())?;
    let state = builder.freeze()?.state;
    let original_pose = zipzi_animation::skeletal::SkeletalClip::bind_motion(&state, &motion_id)?;
    let original_x = original_pose.sample(0.4)?.locals[0].x;
    let mut locked = state.builder();
    let mut editor_state = state.editor_state().clone();
    let mut changed = clip.clone();
    let track = &mut Arc::make_mut(&mut changed.skeletal.as_mut().unwrap().channels).scalars[0];
    let segments = Arc::make_mut(&mut track.curve.segments);
    assert!(segments[0].has_samples());
    editor_state
        .objects
        .entry(segments[1].key_id.clone())
        .or_default()
        .locked = true;
    let channels = &clip.skeletal.as_ref().unwrap().channels;
    let switch = &channels.attachments[0];
    editor_state
        .objects
        .entry(switch.keys[1].id.clone())
        .or_default()
        .locked = true;
    locked.set_editor_state(editor_state)?;
    let locked_path = temp.path().join("locked.zipzi");
    ProjectIo::new(temp.path(), ResourceStore::default()).save(
        &locked.clone().freeze()?.state,
        &imported.resources,
        &locked_path,
        None,
        || true,
    )?;
    let locked_projection =
        zipzi_editor_core::TimelineProjection::new(&Document::open(&locked_path)?, &motion_id)?;
    let scalar_keys = &locked_projection.tracks[&channels.scalars[0].id].keys;
    assert!(scalar_keys[0].time_editable);
    assert!(!scalar_keys[1].time_editable);
    assert!(!scalar_keys[2].time_editable);
    assert_eq!(
        locked_projection
            .curve_settings([&scalar_keys[1].reference], false)
            .disabled,
        Some(zipzi_editor_core::TimelineCurveDisabled::Locked),
    );
    let switches = &locked_projection.tracks[&switch.id].keys;
    assert!(switches[0].time_editable);
    assert!(!switches[1].time_editable);
    segments[0].end.time = 0.75;
    assert_eq!(
        locked.replace_authored_motion(changed).unwrap_err().code,
        "OBJECT_LOCKED"
    );

    let path = temp.path().join("before.zipzi");
    ProjectIo::new(temp.path(), ResourceStore::default()).save(
        &state,
        &imported.resources,
        &path,
        None,
        || true,
    )?;
    let mut editor = Editor::from_document(Document::open(&path)?);
    let document = editor.active_id().unwrap();
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: motion_id.clone(),
            entry: None,
        },
    )?;
    editor.update_timeline_view(document, |view| view.snap = false)?;
    let mesh_id = state.mesh_order()[0].clone();
    let vertex = state.mesh(&mesh_id).unwrap().vertex_ids[0];
    editor.seek_timeline(document, 0.5)?;
    let base = editor.mesh_deform_position(&mesh_id, vertex, None, 0.5)?;
    editor.execute_timeline(
        document,
        TimelineCommand::WriteMeshDeform {
            mesh: mesh_id.clone(),
            vertex,
            influence: None,
            selected_key: None,
            x: Some(base.x + 2.),
            y: None,
        },
    )?;
    let before_retime = editor.document().unwrap().history_lengths();

    let channels = &clip.skeletal.as_ref().unwrap().channels;
    let projection = editor.timeline_projection().unwrap();
    let recorded = editor.document().unwrap().skeletal_document();
    let recorded_clip = recorded.motion(&motion_id).unwrap();
    assert_eq!(recorded_clip.all_tracks().count(), 4);
    for track in recorded_clip.all_tracks() {
        let row_keys = &projection.tracks[track.id()].keys;
        assert!(
            track.keys().map(|key| (key.id, key.time)).eq(row_keys
                .iter()
                .map(|key| (key.reference.key_id.as_str(), key.time as f32)))
        );
    }
    let deform_track = &recorded
        .motion(&motion_id)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&mesh_id];
    let deform = projection.tracks[&deform_track.id].keys[0]
        .reference
        .clone();
    let bone = projection.tracks[&channels.scalars[0].id].keys[1]
        .reference
        .clone();
    let attachment = projection.tracks[&channels.attachments[0].id].keys[1]
        .reference
        .clone();
    let initial = projection.tracks[&id(8)].keys[0].reference.clone();
    let parameter = projection.tracks[&id(8)].keys[1].reference.clone();
    let settings = projection.curve_settings([&initial, &bone], false);
    assert!(settings.enabled() && !settings.supports_frame_step());
    assert!(settings.supports_interpolation(zipzi_sdk::MotionInterpolation::Stepped));
    assert!(settings.supports_interpolation(zipzi_sdk::MotionInterpolation::Bezier));
    assert_eq!(
        projection
            .curve_settings([&initial, &attachment], false)
            .disabled,
        Some(zipzi_editor_core::TimelineCurveDisabled::ReadOnly),
    );
    assert!(
        projection
            .visible_rows(editor.timeline_view().unwrap())
            .iter()
            .any(|row| row.track_id.as_deref() == Some(&bone.track_id))
    );

    editor.update_timeline_view(document, |view| view.mode = TimelineDisplayMode::Curves)?;
    let visible = editor.timeline_visible_rows().unwrap();
    assert!(
        visible
            .iter()
            .any(|row| row.track_id.as_deref() == Some(&bone.track_id))
    );
    assert!(
        !visible
            .iter()
            .any(|row| row.track_id.as_deref() == Some(&attachment.track_id))
    );
    editor.update_timeline_view(document, |view| view.mode = TimelineDisplayMode::Overview)?;
    editor.update_timeline_view(document, |view| {
        view.keys.extend([
            initial,
            parameter.clone(),
            bone.clone(),
            deform.clone(),
            attachment.clone(),
        ]);
        view.events.insert(id(40));
    })?;
    let collision = retime_through_sdk(&mut editor, 1.).unwrap_err();
    assert_eq!(
        collision.downcast_ref::<zipzi_core::Status>().unwrap().code,
        "MOTION_KEY_COLLISION",
    );
    assert_eq!(editor.document().unwrap().history_lengths(), before_retime);
    let selected_keys = editor.timeline_view().unwrap().keys.clone();
    let selected_events = editor.timeline_view().unwrap().events.clone();
    retime_through_sdk(&mut editor, 0.75)?;
    assert_eq!(editor.timeline_view().unwrap().keys, selected_keys);
    assert_eq!(editor.timeline_view().unwrap().events, selected_events);
    let projection = editor.timeline_projection().unwrap();
    for key in [&parameter, &bone, &deform, &attachment] {
        assert_eq!(projection.key(key).unwrap().time, 0.75);
    }
    assert_eq!(projection.events[0].time, 0.375);

    let state = editor.document().unwrap().skeletal_document();
    let curve = &state
        .motion(&motion_id)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .scalars[0]
        .curve;
    let controls = curve.segments[0].spine_bezier.unwrap();
    assert_eq!(controls.map(|p| p.value), [1.1, 14.]);
    assert!((controls[0].time - 0.27).abs() < 1e-6);
    assert!((controls[1].time - 0.465).abs() < 1e-6);
    let bound = zipzi_animation::skeletal::SkeletalClip::bind_motion(&state, &motion_id)?;
    assert!((bound.sample(0.6)?.locals[0].x - original_x).abs() < 1e-5);
    assert!(bound.sample(0.6)?.slots[0].placeholder_id.is_some());
    assert!(bound.sample(0.75)?.slots[0].placeholder_id.is_none());

    editor.execute_timeline(
        document,
        TimelineCommand::MoveKeys {
            keys: vec![bone.clone(), attachment.clone()],
            anchor: bone.clone(),
            time_delta: -0.125,
            value_delta: 0.,
        },
    )?;
    let after = editor.timeline_projection().unwrap();
    assert_eq!(after.key(&bone).unwrap().time, 0.625);
    assert_eq!(after.key(&attachment).unwrap().time, 0.625);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&attachment)
            .unwrap()
            .time,
        0.75
    );
    editor.execute(EditorCommand::Redo)?;
    let pose = |doc: &zipzi_core::state::DocumentState, clip: &str| -> anyhow::Result<Vec<_>> {
        let mut preview = zipzi_animation::MotionEditingPreview::new(doc);
        let skeletal = zipzi_animation::skeletal::SkeletalClip::bind_motion(doc, clip)?;
        let rig = doc.prepared_rig().map_err(Clone::clone)?.unwrap();
        [0., 0.375, 0.625, 0.75, 1.]
            .into_iter()
            .map(|time| {
                let sample = skeletal.sample(time)?;
                let bones = rig.pose_worlds(sample.pose(None))?;
                let attachments = rig.pose_members(sample.pose(None))?;
                let parameters = preview.sample(Some(clip), time)?.parameters.clone();
                let draw = preview
                    .evaluate_drawables()?
                    .drawables
                    .into_iter()
                    .find(|d| d.id == mesh_id)
                    .unwrap();
                Ok((
                    parameters,
                    bones,
                    attachments,
                    draw.visible,
                    draw.render_order,
                    draw.positions,
                ))
            })
            .collect()
    };
    let source = editor.document().unwrap().skeletal_document();
    let expected = pose(&source, &motion_id)?;
    let copy = id(601);
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    crate::support::publish_host(
        &host,
        client,
        session,
        "Copy the retimed motion",
        |commands| {
            use zipzi_core::document::{MotionContainer, MotionEdit};
            commands.edit_motion(MotionEdit::DuplicateClip {
                source: motion_id.clone(),
                id: copy.clone(),
                name: "Copy".into(),
                registration_id: id(602),
                destination: MotionContainer::Root,
            })?;
            commands.edit_motion(MotionEdit::DeleteClip {
                id: motion_id.clone(),
            })
        },
    )?;
    editor.sync_runtime()?;
    let path = temp.path().join("retimed-copy.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    let reopened = Document::open(&path)?;
    let state = reopened.skeletal_document();
    assert!(state.motion(&motion_id).is_none());
    assert_eq!(pose(&state, &copy)?, expected);
    let copied = state.motion(&copy).unwrap();
    let data = &copied.skeletal.as_ref().unwrap().channels;
    assert_eq!(copied.tracks[0].segments[0].end.time, 0.75);
    assert_eq!(data.scalars[0].curve.segments[0].end.time, 0.625);
    assert_eq!(data.attachments[0].keys[1].time, 0.625);
    assert_eq!(copied.events[0].time, 0.375);
    let copied_key = &data.deforms[&mesh_id].keys[0];
    assert_eq!(copied_key.time, 0.75);
    assert_ne!(copied_key.id, deform.key_id);
    let mut editor = Editor::from_document(reopened);
    let document = editor.active_id().unwrap();
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: copy.clone(),
            entry: None,
        },
    )?;
    let key = editor.timeline_projection().unwrap().tracks[&data.deforms[&mesh_id].id].keys[0]
        .reference
        .clone();
    let position = editor.mesh_deform_position(&mesh_id, vertex, None, 0.75)?;
    editor.execute_timeline(
        document,
        TimelineCommand::WriteMeshDeform {
            mesh: mesh_id.clone(),
            vertex,
            influence: None,
            selected_key: Some(key),
            x: Some(position.x + 1.),
            y: None,
        },
    )?;
    let final_state = editor.document().unwrap().skeletal_document();
    let keys = &final_state
        .motion(&copy)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&mesh_id]
        .keys;
    assert_eq!(keys.len(), 1);
    assert_eq!(keys[0].id, copied_key.id);
    assert_eq!(keys[0].vertex_offsets.as_ref().unwrap()[0].offset.x, 3.);
    Ok(())
}

#[test]
fn editing_a_spine_clip_keeps_the_raw_playhead_at_an_imported_tail_key() -> anyhow::Result<()> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (document, _) = Document::import_spine(&path)?;
    let selection = document.motion_resources()[0].selection.clone();
    let clip = document.motion_definition(&selection.clip_id).unwrap();
    assert!(clip.tracks.is_empty());
    let track = &clip.skeletal.as_ref().unwrap().channels.scalars[0].id;
    let mut editor = Editor::from_document(document);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let document = editor.active_id().unwrap();
    editor.select_motion(document, selection)?;
    editor.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
    editor.execute_timeline(
        document,
        TimelineCommand::Timing {
            duration: 0.75,
            fps: clip.fps,
            looping: false,
            fade_in: None,
            fade_out: None,
        },
    )?;
    let projection = editor.timeline_projection().unwrap();
    let tail = &projection.tracks[track].keys[1];
    let edited = &projection.tracks[track].keys[0];
    assert_eq!(tail.time, 1.);
    assert_eq!(projection.duration, 0.75);
    editor.seek_timeline(document, tail.time as f32)?;
    assert_eq!(editor.animation().unwrap().edit_time, 1.);
    editor.execute_timeline(
        document,
        TimelineCommand::SetKey {
            key: edited.reference.clone(),
            time: edited.time,
            value: edited.value + 2.,
        },
    )?;
    assert_eq!(editor.animation().unwrap().edit_time, 1.);
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&edited.reference)
            .unwrap()
            .value,
        edited.value + 2.
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(editor.animation().unwrap().edit_time, 1.);
    assert_eq!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&edited.reference)
            .unwrap()
            .value,
        edited.value
    );
    Ok(())
}

#[test]
fn timed_skeletal_tracks_keep_payloads_and_playback_through_selection_retime() -> anyhow::Result<()>
{
    use zipzi_animation::skeletal::SkeletalClip;

    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (document, _) = Document::import_spine(&path)?;
    let selection = document.motion_resources()[0].selection.clone();
    let motion_id = selection.clip_id.clone();
    let original = document.motion_definition(&motion_id).unwrap();
    let original_state = document.skeletal_document();
    assert_eq!(document.motion_resources()[0].tracks, 5);
    for track in original.all_tracks() {
        let (owner, found) = original_state.motion_track(track.id()).unwrap();
        assert_eq!(owner.id, motion_id);
        assert_eq!(found.id(), track.id());
        for key in track.keys() {
            let (owner, found_track, found_key) = original_state.motion_key(key.id).unwrap();
            assert_eq!(owner.id, motion_id);
            assert_eq!(found_track.id(), track.id());
            assert_eq!(found_key, key);
        }
    }
    let recorded = &original.skeletal.as_ref().unwrap().channels;
    let (attachment, deform) = recorded.source_deforms.first_key_value().unwrap();
    let sequence = &recorded.sequences[attachment];
    let reset = recorded.physics_resets.values().next().unwrap();

    let mut editor = Editor::from_document(document);
    editor.set_workspace(LayoutTemplate::Animation)?;
    let document = editor.active_id().unwrap();
    editor.select_motion(document, selection)?;
    let projection = editor.timeline_projection().unwrap();
    let original_view = editor.document().unwrap().view();
    let row_keys = |id: &str| &projection.tracks[id].keys;
    let moving = [
        row_keys(&recorded.draw_order.id)[0].reference.clone(),
        row_keys(&sequence.id)[1].reference.clone(),
        row_keys(&deform.id)[1].reference.clone(),
        row_keys(&reset.id)[0].reference.clone(),
    ];
    for key in &moving {
        assert_eq!(projection.key(key).unwrap().time, 0.5);
    }
    editor.update_timeline_view(document, |view| {
        view.mode = zipzi_editor_core::TimelineDisplayMode::Curves;
        view.search = "Deform".into();
    })?;
    editor.reveal_timeline_keys(document, &moving)?;
    let view = editor.timeline_view().unwrap();
    assert_eq!(view.mode, zipzi_editor_core::TimelineDisplayMode::Overview);
    assert!(view.search.is_empty());
    assert!(moving.iter().all(|key| view.keys.contains(key)));
    editor.update_timeline_view(document, |view| {
        view.snap = false;
        view.keys.insert(row_keys(&deform.id)[0].reference.clone());
        view.keys.extend(moving.iter().cloned());
    })?;
    assert!(retime_through_sdk(&mut editor, 1.).is_err());
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    retime_through_sdk(&mut editor, 0.75)?;
    let projection = editor.timeline_projection().unwrap();
    for key in &moving {
        assert_eq!(projection.key(key).unwrap().time, 0.75);
    }

    let snapshot = editor.document().unwrap().skeletal_document();
    let after_clip = snapshot.motion(&motion_id).unwrap();
    let channels = &after_clip.skeletal.as_ref().unwrap().channels;
    let after_sequence = &channels.sequences[attachment].keys[1];
    assert_eq!(after_sequence.delay, sequence.keys[1].delay);
    assert!(recorded.timeline_ids().eq(channels.timeline_ids()));
    assert_eq!(
        deform.keys[1].values.as_ptr(),
        channels.source_deforms[attachment].keys[1].values.as_ptr(),
    );
    let before = SkeletalClip::bind_motion(&original_state, &motion_id)?;
    let after = SkeletalClip::bind_motion(&snapshot, &motion_id)?;
    let before_pose = before.sample(0.4)?;
    let after_pose = after.sample(0.6)?;
    assert!(
        (before_pose.channels.source_deforms[attachment][0]
            - after_pose.channels.source_deforms[attachment][0])
            .abs()
            < 1e-5
    );
    assert_eq!(after_pose.channels.sequences[attachment], 0);
    assert!(after_pose.channels.draw_order.is_empty());
    let switched = after.sample(0.75)?;
    assert_eq!(switched.channels.sequences[attachment], 1);
    assert_eq!(
        switched.channels.draw_order,
        recorded.draw_order.keys[0].values
    );
    assert_eq!(after.sample(0.875)?.channels.sequences[attachment], 0);
    let constraint = recorded.physics_resets.first_key_value().unwrap().0;
    let target = &snapshot.skeletal_constraint(constraint).unwrap().target;
    let bone = snapshot
        .bone_order()
        .iter()
        .position(|id| id == target)
        .unwrap();
    let rig = snapshot.prepared_rig().unwrap().unwrap();
    let spring_x = |sample: &zipzi_animation::skeletal::SkeletalSample<'_>| -> anyhow::Result<f64> {
        Ok(rig.pose_worlds(sample.pose(None))?[bone].origin[0])
    };
    assert_eq!(spring_x(&switched)?, 7.5);
    assert!(spring_x(&after.sample(0.5)?)? < spring_x(&before.sample(0.5)?)?);

    let mut locked = original_state.builder();
    let mut state = original_state.editor_state().clone();
    state
        .objects
        .entry(deform.keys[2].id.clone())
        .or_default()
        .locked = true;
    locked.set_editor_state(state)?;
    assert_eq!(
        locked
            .replace_authored_motion(after_clip.clone())
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );

    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .motion_definition(&motion_id)
            .unwrap(),
        original
    );
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(
        editor
            .document()
            .unwrap()
            .motion_definition(&motion_id)
            .unwrap()
            .as_ref(),
        after_clip,
    );
    editor.execute_timeline(
        document,
        TimelineCommand::MoveKeys {
            keys: moving.to_vec(),
            anchor: moving[0].clone(),
            time_delta: -0.125,
            value_delta: 0.,
        },
    )?;
    let projection = editor.timeline_projection().unwrap();
    for key in &moving {
        assert_eq!(projection.key(key).unwrap().time, 0.625);
        let object = ObjectRef::new(ObjectKind::MotionKey, &key.key_id);
        assert_eq!(
            original_view.object_details_json(&object).unwrap()["time"],
            0.5
        );
        assert_eq!(
            editor
                .document()
                .unwrap()
                .object_details_json(&object)
                .unwrap()["time"],
            0.625
        );
    }
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("timed-tracks.zipzi");
    let save = editor.prepare_save(document, &path, false)?;
    editor.finish_save(&mut save.run())?;
    assert_eq!(
        Document::open(&path)?.motion_definition(&motion_id),
        editor.document().unwrap().motion_definition(&motion_id),
    );
    Ok(())
}
#[test]
fn ordinary_mesh_deform_keys_are_visible_and_retime_without_a_rig() -> anyhow::Result<()> {
    use zipzi_core::document::{MotionContainer, MotionEdit};
    use zipzi_editor_core::TimelineRowId;
    use zipzi_sdk::MotionCurveEdit;

    let (doc, _assets) = crate::support::rectangle_document(false)?;
    let mesh = doc.layers()[0].id.clone();
    let vertex_id = doc.skeletal_document().mesh(&mesh).unwrap().vertex_ids[0];
    let mut editor = crate::support::editor_from_document(doc);
    let document = editor.active_id().unwrap();
    let host = editor.runtime_host();
    let session = editor.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    let (clip, track, key) = (id(600), id(602), id(603));
    crate::support::publish_host(
        &host,
        client,
        session,
        "Create Mesh deform motion",
        |commands| {
            commands.edit_motion(MotionEdit::Create {
                id: clip.clone(),
                name: "Deform".into(),
                registration_id: id(601),
                destination: MotionContainer::Root,
            })?;
            commands.edit_motion_curve(
                &clip,
                MotionCurveEdit::WriteMeshDeformKey {
                    mesh: mesh.clone(),
                    vertex_id,
                    track_id: track.clone(),
                    key_id: key.clone(),
                    time: 0.5,
                    offset: zipzi_core::Vec2::new(2., 0.),
                },
            )
        },
    )?;
    editor.sync_runtime()?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.select_motion(
        document,
        MotionSelection {
            clip_id: clip.clone(),
            entry: None,
        },
    )?;
    editor.update_timeline_view(document, |view| view.snap = false)?;
    let projection = editor.timeline_projection().unwrap();
    assert!(
        projection
            .rows
            .iter()
            .any(|row| row.id == TimelineRowId::Object(ObjectRef::new(ObjectKind::Mesh, &mesh)))
    );
    let reference = projection.tracks[&track].keys[0].reference.clone();
    editor.execute_timeline(
        document,
        TimelineCommand::SetKey {
            key: reference.clone(),
            time: 0.75,
            value: 0.,
        },
    )?;
    let projection = editor.timeline_projection().unwrap();
    assert_eq!(projection.key(&reference).unwrap().time, 0.75);
    let state = editor.document().unwrap().skeletal_document();
    let deform = &state
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .deforms[&mesh];
    assert_eq!(
        deform.keys[0].vertex_offsets.as_ref().unwrap()[0].offset.x,
        2.
    );
    editor.execute_timeline(
        document,
        TimelineCommand::Delete {
            keys: vec![reference],
            events: vec![],
        },
    )?;
    assert!(
        !editor
            .timeline_projection()
            .unwrap()
            .tracks
            .contains_key(&track)
    );
    Ok(())
}

#[test]
fn skeletal_track_objects_agree_with_their_targets_and_keys() -> anyhow::Result<()> {
    use zipzi_core::document::MotionTrackView;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let (doc, _) = Document::import_spine(&path)?;
    let model = doc.skeletal_document();
    let index = doc.object_index();
    let clip = model.motion(&model.motion_order()[0]).unwrap();
    let motion = ObjectRef::new(ObjectKind::Motion, &clip.id);
    let rig = model.rig().unwrap();
    let mut count = 0;
    for track in clip.all_tracks() {
        let object = ObjectRef::new(ObjectKind::MotionTrack, track.id());
        assert!(index.get(&object).is_some());
        assert!(model.contains_object(object.kind.sdk_kind().unwrap(), track.id()));
        assert!(matches!(
            model.motion_capabilities(track.id())?.inspect,
            zipzi_contract::authoring::CapabilityState::Available
        ));
        assert!(
            index
                .incoming(&object)
                .any(|r| r.source == motion && r.kind == RelationKind::Contains)
        );
        let targets: Vec<_> = match track {
            MotionTrackView::Scalar(t) => vec![ObjectRef::new(ObjectKind::Bone, &t.target)],
            MotionTrackView::PhysicsReset(id, _) => {
                vec![ObjectRef::new(ObjectKind::RigConstraint, id)]
            }
            MotionTrackView::Sequence(id, _)
            | MotionTrackView::SourceDeform(id, _)
            | MotionTrackView::MeshDeform(id, _) => vec![ObjectRef::new(ObjectKind::Mesh, id)],
            MotionTrackView::DrawOrder(t) => t
                .keys
                .iter()
                .flat_map(|k| k.values.keys())
                .map(|id| ObjectRef::new(ObjectKind::Slot, id))
                .collect(),
            _ => panic!("unexpected track in timed-tracks fixture"),
        };
        for target in targets {
            assert!(
                index
                    .incoming(&target)
                    .any(|r| r.source == object && r.kind == RelationKind::MotionWrites)
            );
            assert!(model.references_to(&target.id).contains(&clip.id));
        }
        for key in track.keys() {
            let key_ref = ObjectRef::new(ObjectKind::MotionKey, key.id);
            assert!(model.contains_object(key_ref.kind.sdk_kind().unwrap(), key.id));
            assert!(
                index
                    .incoming(&key_ref)
                    .any(|r| r.source == object && r.kind == RelationKind::Contains)
            );
            assert_eq!(
                doc.object_details_json(&key_ref).unwrap(),
                serde_json::json!({
                    "id": key.id, "time": key.time, "value": key.value
                })
            );
        }
        count += 1;
    }
    assert!(count >= 5);
    let slot = &rig.slots[0];
    let placeholder = slot.setup_placeholder_id.as_ref().unwrap();
    assert!(model.references_to(placeholder).contains(&slot.id));
    Ok(())
}

#[test]
fn bone_reparent_finds_motions_that_only_reset_physics_or_change_draw_order() -> anyhow::Result<()>
{
    use zipzi_core::skeleton::SkeletalChannels;
    use zipzi_project::{ProjectImporter, ProjectIo, ResourceStore};

    let temp = tempfile::tempdir()?;
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/timed-tracks.json");
    let actor = ProjectImporter::default().import_spine_with_options(&path, false)?;
    let io = ProjectIo::new(temp.path(), ResourceStore::default());
    let model = &actor.document;
    let rig = model.rig().unwrap();
    let spring = ObjectRef::new(
        ObjectKind::Bone,
        &rig.bones.iter().find(|b| b.name == "spring").unwrap().id,
    );
    let clip = model.motion(&model.motion_order()[0]).unwrap();
    let source = &clip.skeletal.as_ref().unwrap().channels;
    for channels in [
        SkeletalChannels {
            physics_resets: source.physics_resets.clone(),
            ..Default::default()
        },
        SkeletalChannels {
            draw_order: source.draw_order.clone(),
            ..Default::default()
        },
    ] {
        assert_eq!(channels.tracks().count(), 1);
        let saved = temp
            .path()
            .join(format!("{}.zipzi", channels.tracks().next().unwrap().id()));
        let mut single = clip.clone();
        single.skeletal.as_mut().unwrap().channels = std::sync::Arc::new(channels);
        let mut builder = model.builder();
        builder.replace_motion(single)?;
        let state = builder.freeze()?.state;
        io.save(&state, &actor.resources, &saved, None, || true)?;
        let doc = Document::open(&saved)?;
        let plan = doc.plan_bone_reparent(spring.clone(), None)?;
        assert!(
            plan.outcome
                .affected
                .contains(&ObjectRef::new(ObjectKind::Motion, &clip.id))
        );
    }
    Ok(())
}

#[test]
fn sequence_authoring_import_write_copy_and_delete_keep_frame_payloads() -> anyhow::Result<()> {
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat/dating");
    let (doc, _) = Document::import_spine(&base.join("sequence.json"))?;
    let model = doc.skeletal_document();
    let mesh = model
        .mesh_order()
        .iter()
        .find(|id| model.mesh_sequence(id).is_none())
        .unwrap()
        .clone();
    let selection = doc
        .motion_resources()
        .into_iter()
        .find(|entry| model.motion(&entry.selection.clip_id).unwrap().name == "seq")
        .unwrap()
        .selection;
    exercise_sequence_authoring(doc, mesh, Some(selection))
}

#[test]
fn sequence_authoring_from_rectangle_without_a_rig() -> anyhow::Result<()> {
    let (doc, _assets) = crate::support::rectangle_document(false)?;
    assert!(doc.skeletal_document().rig().is_none());
    let mesh = doc.layers()[0].id.clone();
    exercise_sequence_authoring(doc, mesh, None)
}

fn exercise_sequence_authoring(
    doc: Document,
    mesh: String,
    selection: Option<MotionSelection>,
) -> anyhow::Result<()> {
    use zipzi_contract::authoring::{MeshSequenceEdit, MeshSequenceFrame};
    use zipzi_core::skeleton::SequenceMode;
    let base =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat/dating");
    let revision = doc.model_generation();
    let mut editor = Editor::from_document(doc);
    let document = editor.active_id().unwrap();
    editor.enter_setup(document)?;
    let asset = id(679);
    let frame = MeshSequenceFrame::Image {
        asset: asset.clone(),
        uvs: None,
        positions: None,
    };
    let edit = MeshSequenceEdit {
        frames: vec![frame; 8],
        setup: Some(2),
        redirects: vec![],
    };
    let pending = vec![(
        asset.clone(),
        "flame".into(),
        zipzi_project::prepare_image_content(&base.join("tile.png"))?,
    )];
    editor.apply_mesh_sequence(document, revision, &mesh, edit.clone(), pending)?;
    assert!(
        editor
            .apply_mesh_sequence(document, revision, &mesh, edit, [])
            .is_err()
    );
    assert!(
        editor
            .document()
            .unwrap()
            .frame_thumbnail(&mesh, &asset, Some(2), None)
            .is_some()
    );
    editor.execute(EditorCommand::Undo)?;
    assert!(
        editor
            .document()
            .unwrap()
            .skeletal_document()
            .asset(&asset)
            .is_none()
    );
    editor.execute(EditorCommand::Redo)?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    let clip = if let Some(selection) = selection {
        let id = selection.clip_id.clone();
        editor.select_motion(document, selection)?;
        id
    } else {
        editor.create_timeline_motion(document)?
    };
    let command = |index, selected_key| TimelineCommand::WriteSequence {
        mesh: mesh.clone(),
        selected_key,
        mode: SequenceMode::Loop,
        index,
        delay: 1. / 12.,
    };
    editor.execute_timeline(document, command(0, None))?;
    let track = |e: &Editor| {
        e.document()
            .unwrap()
            .motion_definition(&clip)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .sequences[&mesh]
            .clone()
    };
    let first = track(&editor);
    let reference = editor.timeline_projection().unwrap().tracks[&first.id].keys[0]
        .reference
        .clone();
    editor.update_timeline_view(document, |v| {
        v.keys.clear();
        v.keys.insert(reference.clone());
    })?;
    assert_eq!(editor.copy_timeline_selection(document)?, 1);
    editor.seek_timeline(document, 0.25)?;
    editor.paste_timeline(document, None)?;
    let next = track(&editor);
    assert_eq!(next.keys.len(), 2);
    assert_eq!(next.keys[1].time, 0.25);
    assert_eq!(next.keys[1].delay, 1. / 12.);
    assert_ne!(next.keys[1].id, first.keys[0].id);
    editor.execute_timeline(document, command(1, Some(reference.clone())))?;
    assert_eq!(track(&editor).keys[0].index, 1);
    assert_eq!(track(&editor).keys[1], next.keys[1]);
    editor.execute_timeline(
        document,
        TimelineCommand::Delete {
            keys: vec![reference],
            events: vec![],
        },
    )?;
    assert_eq!(track(&editor).keys.as_slice(), &next.keys[1..]);
    Ok(())
}
