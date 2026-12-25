use super::common::*;
use std::sync::Arc;
use zipzi_animation::{CompiledCurve, MotionPreview, sample_motion_curve};
use zipzi_contract::kernel_commands::MotionInterpolation;
use zipzi_core::document::MotionCurve;
use zipzi_core::document::MotionSegment;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::*;

#[test]
fn multi_key_moves_snap_only_anchor_keep_rhythm_and_reject_collisions_atomically()
-> anyhow::Result<()> {
    let (mut e, _temp) = fixture(true, false)?;
    let d = e.active_id().unwrap();
    e.update_timeline_view(d, |view| view.snap = true)?;
    e.begin_timeline_edit(d, "Move")?;
    let keys = vec![key(10), key(11), key(30), key(31)];
    e.update_timeline_edit(
        d,
        e.timeline_edit().unwrap().identity,
        TimelineCommand::MoveKeys {
            keys: keys.clone(),
            anchor: key(10),
            time_delta: 0.11,
            value_delta: 0.,
        },
    )?;
    let legal = e.timeline_edit().unwrap().candidate.clone();
    let track = &legal.tracks[0];
    assert!((track.initial.time - 7. / 30.).abs() < 1e-6);
    assert!(((track.segments[0].end().time - track.initial.time) - (0.6 - 0.1137)).abs() < 1e-6);
    assert!(
        e.update_timeline_edit(
            d,
            e.timeline_edit().unwrap().identity,
            TimelineCommand::MoveKeys {
                keys: keys.clone(),
                anchor: key(10),
                time_delta: 1.,
                value_delta: 0.
            }
        )
        .is_err()
    );
    assert_eq!(e.timeline_edit().unwrap().candidate, legal);
    assert!(
        e.update_timeline_edit(
            d,
            e.timeline_edit().unwrap().identity,
            TimelineCommand::MoveKeys {
                keys,
                anchor: key(10),
                time_delta: 0.,
                value_delta: 0.1
            }
        )
        .is_err()
    );
    e.cancel_timeline_edit();
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn view_projection_is_cached_during_playback_and_modes_do_not_dirty_document() -> anyhow::Result<()>
{
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    let projection = e.timeline_projection().unwrap();
    e.toggle_animation()?;
    for time in [0.1, 0.2, 0.3] {
        e.advance_animation_clock(time);
        e.animation_request();
        assert!(Arc::ptr_eq(&projection, &e.timeline_projection().unwrap()));
    }
    e.pause_animation();
    e.set_animation_preview_mode(d, AnimationPreviewMode::Result)?;
    e.set_animation_preview_mode(d, AnimationPreviewMode::Editing)?;
    e.update_timeline_view(d, |view| {
        view.normalized = true;
        view.mode = TimelineDisplayMode::Curves;
        view.time_range = (0.3, 1.4);
    })?;
    assert!(!e.document().unwrap().modified());
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn editing_preview_uses_raw_clip_result_preview_matches_sdk_and_keeps_expression_schedule()
-> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.seek_timeline(d, 0.6)?;
    let mut evaluator = AnimationEvaluator::default();
    let edit = evaluate(&mut e, &mut evaluator)?;
    assert_eq!(edit.snapshot.parameters[&id(2)], 0.5);
    assert!(edit.snapshot.fired_events.is_empty());
    e.set_animation_preview_mode(d, AnimationPreviewMode::Result)?;
    let request = e.animation_request().unwrap();
    let result = evaluator.evaluate(&request, |_, _| true)?;
    let mut sdk = MotionPreview::new(request.source.evaluation_snapshot().document());
    sdk.schedule_motion(&id(4), 0.)?;
    let expected = sdk.seek(request.identity.time)?;
    assert_eq!(result.snapshot.as_ref(), expected);
    assert_ne!(result.snapshot.parameters[&id(2)], 0.5);
    let raw = e.timeline_projection().unwrap().raw_value(
        &TimelineChannelId::Property(StateProperty::Parameter { parameter: id(2) }),
        None,
        0.6,
    )?;
    assert_eq!(raw, 0.5);
    Ok(())
}

#[test]
fn result_seek_uses_sdk_current_cycle_and_pause_uses_presented_time() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.set_animation_preview_mode(d, AnimationPreviewMode::Result)?;
    e.toggle_animation()?;
    e.advance_animation_clock(4.5);
    let mut evaluator = AnimationEvaluator::default();
    let frame = evaluate(&mut e, &mut evaluator)?;
    let position = frame.snapshot.motion_positions[0].clone();
    assert!(position.loop_index >= 2);
    assert!(position.period > 2.);
    assert!(e.present_animation(frame.identity, frame.snapshot));
    e.advance_animation_clock(4.8);
    let stale = e.animation_request().unwrap();
    e.pause_animation();
    assert_eq!(e.animation().unwrap().time, 4.5);
    assert_eq!(e.animation().unwrap().edit_time, position.local_time);
    assert!(!e.accepts_animation(stale.identity));
    e.seek_timeline(d, 2.)?;
    let located = evaluate(&mut e, &mut evaluator)?;
    let position = located.snapshot.motion_positions[0].clone();
    assert_eq!(position.loop_index, 2);
    assert!((position.local_time - 2.).abs() < 1e-5);
    assert!(e.present_animation(located.identity, located.snapshot));
    e.set_animation_preview_mode(d, AnimationPreviewMode::Editing)?;
    e.set_animation_preview_mode(d, AnimationPreviewMode::Result)?;
    let restored = evaluate(&mut e, &mut evaluator)?;
    assert_eq!(restored.snapshot.motion_positions[0].loop_index, 2);
    let tail = (2. + position.period) / 2.;
    e.seek_timeline(d, tail)?;
    let tail_frame = evaluate(&mut e, &mut evaluator)?;
    assert_eq!(tail_frame.snapshot.motion_positions[0].loop_index, 2);
    assert!((tail_frame.snapshot.motion_positions[0].local_time - tail).abs() < 1e-5);
    assert!(tail_frame.snapshot.motion_positions[0].local_time > 2.);
    Ok(())
}

#[test]
fn context_changes_and_play_cancel_candidate_and_save_command_commits() -> anyhow::Result<()> {
    for context in 0..4 {
        let (mut e, _temp) = fixture(false, false)?;
        let d = e.active_id().unwrap();
        e.seek_timeline(d, 0.6)?;
        e.begin_timeline_edit(d, "Change")?;
        e.update_timeline_edit(d, e.timeline_edit().unwrap().identity, write(2, None, 0.9))?;
        let stale = e.animation_request().unwrap();
        match context {
            0 => {
                e.set_workspace(LayoutTemplate::Modeling)?;
            }
            1 => {
                e.new_document()?;
                e.activate(d)?;
            }
            2 => {
                e.select_motion(
                    d,
                    MotionSelection {
                        clip_id: id(4),
                        entry: None,
                    },
                )?;
            }
            _ => {
                e.toggle_animation()?;
            }
        }
        assert!(e.timeline_edit().is_none());
        assert!(!e.accepts_animation(stale.identity));
        assert_eq!(
            e.document()
                .unwrap()
                .motion_definition(&id(4))
                .unwrap()
                .tracks[0]
                .segments[0]
                .end()
                .value,
            0.5
        );
        assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    }
    let (mut e, temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.seek_timeline(d, 0.6)?;
    e.begin_timeline_edit(d, "Save")?;
    e.update_timeline_edit(d, e.timeline_edit().unwrap().identity, write(2, None, 0.9))?;
    e.execute(EditorCommand::FinishEdit)?;
    let receipt = e
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap()
        .as_ref()
        .clone();
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    let task = e.prepare_save(d, &temp.path().join("saved.zipzi"), false)?;
    e.finish_save(&mut task.run())?;
    let reopened = Document::open(e.document().unwrap().path().unwrap())?;
    assert_eq!(
        reopened.motion_definition(&id(4)).as_deref(),
        Some(&receipt)
    );
    Ok(())
}

#[test]
fn event_order_is_stable_and_invalid_edit_keeps_last_legal_candidate() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    assert_eq!(
        e.timeline_projection()
            .unwrap()
            .events
            .iter()
            .map(|event| event.value.as_str())
            .collect::<Vec<_>>(),
        vec!["B", "A"]
    );
    crate::support::add_fixture_events(&mut e, &[(0.5, "C")])?;
    let events = &e
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap()
        .events;
    assert_eq!(
        events
            .iter()
            .map(|event| event.value.as_str())
            .collect::<Vec<_>>(),
        vec!["B", "A", "C"]
    );
    e.begin_timeline_edit(d, "Event")?;
    e.update_timeline_edit(
        d,
        e.timeline_edit().unwrap().identity,
        TimelineCommand::Event {
            id: id(40),
            time: 0.7,
            value: "B2".into(),
        },
    )?;
    let legal = e.timeline_edit().unwrap().candidate.clone();
    assert!(
        e.update_timeline_edit(
            d,
            e.timeline_edit().unwrap().identity,
            TimelineCommand::Event {
                id: id(40),
                time: 3.,
                value: "Bad".into()
            }
        )
        .is_err()
    );
    assert_eq!(e.timeline_edit().unwrap().candidate, legal);
    let history = e.document().unwrap().history_lengths();
    e.cancel_timeline_edit();
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert_eq!(e.timeline_projection().unwrap().events[0].value, "B");
    Ok(())
}

#[test]
fn timeline_sdk_and_protocol_share_event_edits_and_mixed_delete_history() -> anyhow::Result<()> {
    use serde_json::json;
    use zipzi_contract::kernel_commands::{Command, MotionCurveEdit};
    use zipzi_core::{document::MotionEdit, skeleton::SkeletalEventPayload};
    use zipzi_runtime::Runtime;
    use zipzi_runtime::protocol::{Operation, Protocol};
    use zipzi_sdk::AuthoringSession;

    let (mut editor, _temp) = fixture(false, false)?;
    let document = editor.active_id().unwrap();
    let host = editor.runtime_host();
    let client = host.client_id();
    let session = editor.runtime_session_id(document).unwrap();
    let clip_id = id(4);
    let mut clip = editor
        .document()
        .unwrap()
        .motion_definition(&clip_id)
        .unwrap()
        .as_ref()
        .clone();
    clip.events[0].time = 0.1137;
    clip.events[0].skeletal = Some(SkeletalEventPayload {
        int: 7,
        float: 0.25,
        string: "payload".into(),
        audio: Some("sound.wav".into()),
        volume: Some(0.5),
        balance: Some(0.),
        legacy_direct_only: false,
        legacy_order: None,
    });
    let mut foreign = clip.clone();
    foreign.id = id(90);
    foreign.name = "Other clip".into();
    foreign.tracks.clear();
    foreign.track_order.clear();
    foreign.events.truncate(1);
    foreign.events[0].id = id(91);
    crate::support::publish_host(&host, client, session, "Seed events", |commands| {
        commands.replace_motion(clip)?;
        commands.create_motion(foreign)
    })?;
    editor.sync_runtime()?;
    editor.update_timeline_view(document, |view| view.snap = true)?;
    let base = host.read().read_snapshot(client, session)?.snapshot;
    let original = base.document().motion(&clip_id).unwrap();
    let baseline_history = editor.document().unwrap().history_lengths().0;
    let mut sdk = AuthoringSession::new(base.clone());
    let mut wire = Runtime::default();
    let wire_client = wire.register_client()?;
    let wire_session = wire.insert_session(wire_client, base.clone())?;
    let mut protocol = Protocol::default();

    let key = key(11);
    assert!(
        editor
            .execute_timeline(
                document,
                TimelineCommand::Delete {
                    keys: vec![key.clone()],
                    events: vec![id(40), id(91)],
                }
            )
            .is_err()
    );
    assert_eq!(
        editor.document().unwrap().history_lengths(),
        (baseline_history, 0)
    );
    assert_eq!(
        editor
            .document()
            .unwrap()
            .motion_definition(&clip_id)
            .as_deref(),
        Some(original)
    );

    let rename = MotionEdit::PatchEvent {
        clip: clip_id.clone(),
        id: id(40),
        time: None,
        value: Some("Renamed".into()),
    };
    let retime = MotionEdit::PatchEvent {
        clip: clip_id.clone(),
        id: id(40),
        time: Some(0.71),
        value: None,
    };
    let mut renamed = original.events[0].clone();
    renamed.value = "Renamed".into();
    let mut retimed = renamed.clone();
    retimed.time = 0.71;
    let second = original.events[1].clone();
    let undo_delete = [retimed.clone(), second.clone()];
    let steps = [
        (
            TimelineCommand::Event {
                id: id(40),
                time: f64::from(renamed.time),
                value: renamed.value.clone(),
            },
            rename,
            None,
            vec![renamed, second.clone()],
        ),
        (
            TimelineCommand::Event {
                id: id(40),
                time: 0.71,
                value: retimed.value.clone(),
            },
            retime,
            None,
            vec![retimed, second.clone()],
        ),
        (
            TimelineCommand::Delete {
                keys: vec![key.clone()],
                events: vec![id(40)],
            },
            MotionEdit::DeleteEvents { ids: vec![id(40)] },
            Some(MotionCurveEdit::DeleteKeys(vec![key.sdk()])),
            vec![second],
        ),
    ];
    for (i, (timeline, motion, curve, events)) in steps.into_iter().enumerate() {
        editor.execute_timeline(document, timeline)?;
        let mut draft = sdk.begin_draft();
        draft.batch(draft.source(), |commands| {
            commands.edit_motion(motion.clone())?;
            if let Some(curve) = curve.clone() {
                commands.edit_motion_curve(&clip_id, curve)?;
            }
            Ok(())
        })?;
        sdk.publish(draft.prepare("Timeline edit")?)?;

        let expected = wire.session_read(wire_client, wire_session)?.version();
        let source = wire.begin_draft(wire_client, expected)?;
        let mut commands = vec![Command::Motion { edit: motion }];
        if let Some(edit) = curve {
            commands.push(Command::MotionCurve {
                clip: clip_id.clone(),
                edit,
            });
        }
        let preview = protocol.execute_response(
            &mut wire,
            wire_client,
            serde_json::from_value(json!({
                "op": "preview", "expected": source, "commands": commands,
            }))?,
        );
        assert!(preview.get("ok").is_some(), "{preview}");
        let published = protocol.execute_response(
            &mut wire,
            wire_client,
            Operation::Publish {
                expected: serde_json::from_value(preview["ok"]["source"].clone())?,
                description: "Timeline edit".into(),
            },
        );
        assert!(published.get("ok").is_some(), "{published}");

        let view = editor.document().unwrap();
        let current = view.motion_definition(&clip_id).unwrap();
        let connected = wire.session_read(wire_client, wire_session)?;
        assert_eq!(&current.events[..], &events);
        assert_eq!(
            Some(current.as_ref()),
            sdk.snapshot().document().motion(&clip_id)
        );
        assert_eq!(
            Some(current.as_ref()),
            connected.snapshot().document().motion(&clip_id)
        );
        assert_eq!(view.history_lengths(), (baseline_history + i + 1, 0));
        assert_eq!(sdk.history_state().undo_steps, i + 1);
        assert_eq!(connected.history_state().undo_steps, i + 1);
    }
    let current = editor
        .document()
        .unwrap()
        .motion_definition(&clip_id)
        .unwrap();
    assert!(
        current.tracks[0]
            .keys()
            .all(|stored| stored.id != key.key_id)
    );
    editor.execute(EditorCommand::Undo)?;
    sdk.undo(sdk.version())?;
    let expected = wire.session_read(wire_client, wire_session)?.version();
    let undone = protocol.execute_response(&mut wire, wire_client, Operation::Undo { expected });
    assert!(undone.get("ok").is_some(), "{undone}");
    let view = editor.document().unwrap();
    let restored = view.motion_definition(&clip_id).unwrap();
    assert_eq!(&restored.events[..], &undo_delete);
    assert!(
        restored.tracks[0]
            .keys()
            .any(|stored| stored.id == key.key_id)
    );
    assert_eq!(
        Some(restored.as_ref()),
        sdk.snapshot().document().motion(&clip_id)
    );
    let connected = wire.session_read(wire_client, wire_session)?;
    assert_eq!(
        Some(restored.as_ref()),
        connected.snapshot().document().motion(&clip_id)
    );
    assert_eq!(view.history_lengths(), (baseline_history + 2, 1));
    assert_eq!(sdk.history_state().redo_steps, 1);
    assert_eq!(connected.history_state().redo_steps, 1);
    Ok(())
}

#[test]
fn clipboard_regenerates_ids_preserves_internal_segments_and_paste_is_one_atomic_edit()
-> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.reveal_timeline_keys(d, &[key(10), key(11)])?;
    assert_eq!(e.copy_timeline_selection(d)?, 2);
    e.seek_timeline(d, 0.7)?;
    e.paste_timeline(
        d,
        Some(TimelinePasteTarget {
            channel: TimelineChannelId::Property(StateProperty::Parameter { parameter: id(3) }),
            track_id: None,
        }),
    )?;
    let clip = e
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap()
        .as_ref()
        .clone();
    let pasted = clip.tracks.last().unwrap();
    assert_eq!(pasted.initial.time, 0.7);
    assert_ne!(pasted.initial.id, id(10));
    assert!(matches!(
        pasted.segments[0],
        MotionSegment {
            curve: MotionCurve::Bezier { .. },
            ..
        }
    ));
    assert_eq!(e.timeline_view().unwrap().keys.len(), 2);
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    let old = CompiledCurve::from_track(&clip.tracks[0], clip.fps);
    let new = CompiledCurve::from_track(pasted, 30.);
    for i in 0..=50 {
        let local = (0.6 - 0.1137) * i as f32 / 50.;
        assert!(
            (sample_motion_curve(&old, 0.1137 + local, false)
                - sample_motion_curve(&new, 0.7 + local, false))
            .abs()
                < 0.0003
        );
    }
    e.execute(EditorCommand::Undo)?;
    assert_eq!(
        e.document()
            .unwrap()
            .motion_definition(&id(4))
            .unwrap()
            .tracks
            .len(),
        2
    );
    e.execute(EditorCommand::Redo)?;
    assert_eq!(
        e.document().unwrap().motion_definition(&id(4)).as_deref(),
        Some(&clip)
    );
    e.seek_timeline(d, 0.1137)?;
    let history = e.document().unwrap().history_lengths();
    assert!(e.paste_timeline(d, None).is_err());
    assert_eq!(
        e.document().unwrap().motion_definition(&id(4)).as_deref(),
        Some(&clip)
    );
    assert_eq!(e.document().unwrap().history_lengths(), history);
    let other = e.create_timeline_motion(d)?;
    let history = e.document().unwrap().history_lengths();
    assert!(e.paste_timeline(d, None).is_err());
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert!(
        e.document()
            .unwrap()
            .motion_definition(&other)
            .unwrap()
            .tracks
            .is_empty()
    );
    Ok(())
}

#[test]
fn interpolation_batch_and_hidden_delete_never_delete_channels_or_parameters() -> anyhow::Result<()>
{
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.execute_timeline(
        d,
        TimelineCommand::Interpolation {
            keys: vec![key(10), key(11), key(12)],
            kind: MotionInterpolation::InverseStepped,
        },
    )?;
    assert_eq!(
        e.timeline_projection()
            .unwrap()
            .key(&key(10))
            .unwrap()
            .outgoing,
        Some(MotionInterpolation::InverseStepped)
    );
    e.reveal_timeline_keys(d, &[key(10), key(11)])?;
    e.update_timeline_view(d, |view| {
        view.search = "hidden".into();
    })?;
    let history = e.document().unwrap().history_lengths();
    e.delete_timeline_selection(d)?;
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert_eq!(e.document().unwrap().parameters().len(), 2);
    assert_eq!(
        e.document()
            .unwrap()
            .motion_definition(&id(4))
            .unwrap()
            .tracks[0]
            .keys()
            .count(),
        3
    );
    Ok(())
}

#[test]
fn clipboard_events_and_keys_use_one_anchor_and_commit_together() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.reveal_timeline_keys(d, &[key(11)])?;
    e.update_timeline_view(d, |view| {
        view.snap = false;
        view.events.extend([id(40), id(41)]);
    })?;
    assert_eq!(e.copy_timeline_selection(d)?, 3);
    e.seek_timeline(d, 0.5)?;
    let history = e.document().unwrap().history_lengths();
    assert!(e.paste_timeline(d, None).is_err());
    assert_eq!(e.document().unwrap().history_lengths(), history);
    assert_eq!(e.timeline_projection().unwrap().events.len(), 2);
    e.seek_timeline(d, 1.25)?;
    e.paste_timeline(d, None)?;
    let projection = e.timeline_projection().unwrap();
    let view = e.timeline_view().unwrap();
    assert_eq!(view.events.len(), 2);
    assert_eq!(view.keys.len(), 1);
    assert!(view.events.iter().all(|v| v != &id(40) && v != &id(41)));
    assert_eq!(
        projection
            .events
            .iter()
            .map(|event| (event.time, event.value.as_str()))
            .collect::<Vec<_>>(),
        [(0.5, "B"), (0.5, "A"), (1.25, "B"), (1.25, "A")]
    );
    assert!((projection.key(view.keys.first().unwrap()).unwrap().time - 1.35).abs() < 1e-6);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(e.timeline_projection().unwrap().events.len(), 2);
    assert_eq!(e.document().unwrap().history_lengths(), (history.0, 1));
    Ok(())
}

#[test]
fn clipboard_event_only_via_timeline_commands() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.update_timeline_view(d, |view| {
        view.keys.clear();
        view.events.insert(id(40));
    })?;
    e.dispatch(e.command(CommandId::TimelineCopy))?;
    e.seek_timeline(d, 1.)?;
    e.dispatch(e.command(CommandId::TimelinePaste))?;
    assert_eq!(e.timeline_projection().unwrap().events.len(), 3);
    assert_eq!(e.timeline_projection().unwrap().events[2].time, 1.);
    assert_eq!(e.timeline_view().unwrap().events.len(), 1);
    assert!(e.timeline_view().unwrap().keys.is_empty());
    Ok(())
}
