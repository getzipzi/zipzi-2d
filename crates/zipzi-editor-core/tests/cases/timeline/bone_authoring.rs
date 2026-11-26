use super::common::id;
use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::document::{MotionContainer, MotionEdit};
use zipzi_core::skeleton::{Bone, BoneChannel, BoneLocal};
use zipzi_core::{Canvas, Part, Vec2};
use zipzi_editor_core::*;
use zipzi_sdk::MotionCurveEdit;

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
        inherit: Default::default(),
        setup: BoneLocal {
            rotation: 20.,
            ..Default::default()
        },
    };
    crate::support::publish_fixture(&mut sdk, "Forearm and empty motions", |edit| {
        crate::support::insert_fixture_part(
            edit,
            Part {
                id: id(2),
                ..Default::default()
            },
        )?;
        edit.create_bone(id(2).into(), bone.clone())?;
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
    let path = temp.path().join("bone.zipzi");
    crate::support::save_fixture(&mut sdk, &path)?;
    let mut editor = crate::support::editor_from_document(Document::open(&path)?);
    editor.set_workspace(WorkspaceKind::Animation)?;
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
    let binding = editor.timeline_binding(panel).unwrap();
    let channel = TimelineChannelId::Bone {
        bone_id: id(3),
        channel: BoneChannel::Rotation,
    };
    let write = |value| TimelineCommand::WriteValue {
        channel: channel.clone(),
        track_id: None,
        selected_key: None,
        value,
    };
    let empty = editor.timeline_projection().unwrap();
    assert!(empty.channel(&channel).unwrap().tracks.is_empty());
    assert!(
        editor
            .timeline_rows()
            .unwrap()
            .iter()
            .any(|row| row.channel.as_ref() == Some(&channel))
    );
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
    editor.seek_timeline(document, 20. / 30.)?;
    editor.execute_timeline(document, write(50.))?;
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
    assert_eq!(projection.key_input_value(&track.keys[1]), 50.);
    let key = track.keys[1].reference.clone();
    editor.execute_timeline(document, write(55.))?;
    let updated = editor.timeline_projection().unwrap();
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
