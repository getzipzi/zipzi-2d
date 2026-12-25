use super::common::*;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::*;

#[test]
fn key_toggle_fills_a_mixed_selection_then_removes_its_keys_together() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    let document = editor.active_id().unwrap();
    let x = TimelineChannelId::Property(StateProperty::Parameter { parameter: id(2) });
    let y = TimelineChannelId::Property(StateProperty::Parameter { parameter: id(3) });
    editor.select_workspace_objects(document, vec![x.object().unwrap(), y.object().unwrap()])?;
    editor.seek_timeline(document, 0.6)?;

    assert_eq!(editor.selection_motion_key_at_head(&x), Some(false));
    let fill = editor.toggle_selection_motion_key(&x)?;
    editor.execute_timeline(document, fill)?;
    assert_eq!(editor.selection_motion_key_at_head(&x), Some(true));
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key(11))
            .is_some()
    );

    let remove = editor.toggle_selection_motion_key(&x)?;
    editor.execute_timeline(document, remove)?;
    assert_eq!(editor.motion_field_key_at_head(&x), Some(false));
    assert_eq!(editor.motion_field_key_at_head(&y), None);
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key(12))
            .is_some()
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (2, 0));
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(editor.selection_motion_key_at_head(&x), Some(true));
    Ok(())
}

#[test]
fn key_toggle_prefers_exact_imported_time_and_uses_the_chosen_source() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(true, false)?;
    let document = editor.active_id().unwrap();
    let channel = TimelineChannelId::Property(StateProperty::Parameter { parameter: id(2) });
    editor.update_timeline_view(document, |view| view.snap = true)?;
    editor.seek_timeline(document, 0.1137)?;

    assert!(editor.toggle_motion_key(&channel, None).is_err());
    let first = id(8);
    let second = id(9);
    assert_eq!(
        editor.motion_field_key_at_head_for_track(&channel, Some(&first)),
        Some(true)
    );
    let remove = editor.toggle_motion_key(&channel, Some(&first))?;
    editor.execute_timeline(document, remove)?;
    assert!(
        editor
            .timeline_projection()
            .unwrap()
            .key(&key(10))
            .is_none()
    );
    assert_eq!(
        editor.motion_field_key_at_head_for_track(&channel, Some(&first)),
        Some(false)
    );
    assert_eq!(
        editor.motion_field_key_at_head_for_track(&channel, Some(&second)),
        Some(true)
    );
    Ok(())
}

#[test]
fn writing_or_pasting_the_first_key_after_reordering_appends_to_both_orders() -> anyhow::Result<()>
{
    use zipzi_core::document::MotionEdit;
    let (mut editor, _temp) = fixture(false, false)?;
    let doc = editor.active_id().unwrap();
    let order = vec![id(50), id(8)];
    let plan = editor.plan_motion_authoring(
        doc,
        MotionEdit::ReorderTracks {
            clip: id(4),
            ids: order.clone(),
        },
    )?;
    editor.execute_motion_authoring(doc, &plan)?;
    let definition = |editor: &Editor| {
        editor
            .document()
            .unwrap()
            .motion_definition(&id(4))
            .unwrap()
    };
    let reordered = definition(&editor);
    editor.execute_timeline(doc, write(3, None, 0.8))?;
    let written = definition(&editor);
    assert_eq!(
        written.track_order,
        [id(50), id(8), written.tracks[2].id.clone()]
    );
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(definition(&editor), reordered);

    editor.reveal_timeline_keys(doc, &[key(10)])?;
    editor.copy_timeline_selection(doc)?;
    editor.paste_timeline(
        doc,
        Some(TimelinePasteTarget {
            channel: TimelineChannelId::Property(StateProperty::Parameter { parameter: id(3) }),
            track_id: None,
        }),
    )?;
    let pasted = definition(&editor);
    assert_eq!(
        pasted.track_order,
        [id(50), id(8), pasted.tracks[2].id.clone()]
    );
    assert_eq!(pasted.tracks[..2], reordered.tracks[..]);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(definition(&editor), reordered);
    editor.execute(EditorCommand::Redo)?;
    assert_eq!(definition(&editor), pasted);
    Ok(())
}

#[test]
fn shared_hierarchy_filter_search_summaries_and_hidden_selection() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(true, false)?;
    let d = e.active_id().unwrap();
    let projection = e.timeline_projection().unwrap();
    assert_eq!(
        projection.channels[0].id,
        TimelineChannelId::Property(StateProperty::Parameter { parameter: id(3) })
    ); // CDI order.
    assert_eq!(
        projection
            .raw_value(
                &TimelineChannelId::Property(StateProperty::Parameter { parameter: id(2) }),
                None,
                0.5
            )
            .is_err(),
        true
    );
    assert!(
        e.timeline_rows()
            .unwrap()
            .iter()
            .any(|row| row.id == TimelineRowId::Track(id(8)))
    );
    assert!(!e.timeline_rows().unwrap().iter().any(|row| row.id
        == TimelineRowId::Channel(TimelineChannelId::Property(StateProperty::Parameter {
            parameter: id(3)
        }))));
    e.reveal_timeline_keys(d, &[key(10)])?;
    e.update_timeline_view(d, |view| {
        view.collapsed.insert(TimelineRowId::Parameters);
    })?;
    assert!(e.timeline_view().unwrap().keys.contains(&key(10)));
    let root = e
        .timeline_rows()
        .unwrap()
        .iter()
        .find(|row| row.id == TimelineRowId::Parameters)
        .unwrap();
    assert!(root.summary.is_empty()); // Parameters is an expansion group, with no aggregate keys.
    let collapsed = e.timeline_view().unwrap().collapsed.clone();
    e.update_timeline_view(d, |view| view.search = "paramy".into())?;
    assert!(
        e.timeline_rows()
            .unwrap()
            .iter()
            .all(|row| row.channel.as_ref()
                != Some(&TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: id(3)
                })))
    );
    assert_eq!(e.timeline_view().unwrap().collapsed, collapsed);
    e.update_timeline_view(d, |view| view.search.clear())?;
    assert!(
        !e.timeline_rows()
            .unwrap()
            .iter()
            .any(|row| row.id == TimelineRowId::Track(id(8)))
    );
    assert!(!e.document().unwrap().modified());
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn new_clips_have_defaults_unique_names_and_document_clip_view_isolation() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.update_timeline_view(d, |view| {
        view.mode = TimelineDisplayMode::Curves;
        view.time_range = (0.2, 0.9);
        view.scroll = 42.;
    })?;
    let clip = e.create_timeline_motion(d)?;
    let definition = e.document().unwrap().motion_definition(&clip).unwrap();
    assert_eq!(
        (
            definition.duration,
            definition.fps,
            definition.looping,
            definition.fade_in,
            definition.fade_out
        ),
        (2., 30., false, Some(0.), Some(0.))
    );
    assert!(definition.tracks.is_empty() && definition.events.is_empty());
    assert!(
        e.timeline_rows()
            .unwrap()
            .iter()
            .all(|row| row.channel.as_ref()
                != Some(&TimelineChannelId::Property(StateProperty::Parameter {
                    parameter: id(3)
                })))
    );
    let second = e.create_timeline_motion(d)?;
    assert_ne!(
        e.document().unwrap().motion_definition(&clip).unwrap().name,
        e.document()
            .unwrap()
            .motion_definition(&second)
            .unwrap()
            .name
    );
    e.select_motion(
        d,
        MotionSelection {
            clip_id: id(4),
            entry: None,
        },
    )?;
    assert_eq!(e.timeline_view().unwrap().mode, TimelineDisplayMode::Curves);
    assert_eq!(e.timeline_view().unwrap().time_range, (0.2, 0.9));
    let other = e.new_document()?;
    assert!(e.timeline_view().is_none());
    e.activate(d)?;
    assert_eq!(e.timeline_view().unwrap().scroll, 42.);
    e.activate(other)?;
    assert!(e.timeline_projection().is_none());
    Ok(())
}

#[test]
fn first_write_creates_only_current_key_and_candidates_are_detached_cancelable()
-> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    let original = e
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap()
        .as_ref()
        .clone();
    e.seek_timeline(d, 0.7137)?;
    let mut evaluator = AnimationEvaluator::default();
    let baseline = evaluate(&mut e, &mut evaluator)?;
    assert!(e.present_animation(baseline.identity, baseline.snapshot.clone()));
    e.begin_timeline_edit(d, "Value drag")?;
    e.update_timeline_edit(d, e.timeline_edit().unwrap().identity, write(3, None, 0.8))?;
    let first = e.animation_request().unwrap();
    let first_frame = evaluator.evaluate(&first, |_, _| true)?;
    assert_eq!(first_frame.snapshot.parameters[&id(3)], 0.8);
    e.update_timeline_edit(d, e.timeline_edit().unwrap().identity, write(3, None, 0.9))?;
    assert!(e.present_animation(first_frame.identity, first_frame.snapshot));
    let candidate = &e.timeline_edit().unwrap().candidate;
    let track = candidate.tracks.last().unwrap();
    assert_eq!(track.keys().count(), 1);
    assert_eq!(track.initial.time, 0.7137);
    assert_eq!(e.timeline_view().unwrap().keys.len(), 1);
    assert!(
        e.timeline_view()
            .unwrap()
            .channels
            .contains(&TimelineRowId::Channel(TimelineChannelId::Property(
                StateProperty::Parameter { parameter: id(3) }
            )))
    );
    assert_eq!(
        e.document().unwrap().motion_definition(&id(4)).as_deref(),
        Some(&original)
    );
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    let pending = e.animation_request().unwrap();
    e.cancel_timeline_edit();
    assert!(!e.accepts_animation(pending.identity));
    let restored = evaluate(&mut e, &mut evaluator)?;
    assert_eq!(restored.snapshot.parameters[&id(3)], 0.3);
    assert!(!e.document().unwrap().modified());
    assert!(e.timeline_view().unwrap().keys.is_empty());
    Ok(())
}

#[test]
fn commit_is_one_history_step_undo_first_cancels_and_uuid_selection_survives() -> anyhow::Result<()>
{
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.reveal_timeline_keys(d, &[key(11)])?;
    e.begin_timeline_edit(d, "Move")?;
    for delta in [0.05, 0.1, 0.2] {
        e.update_timeline_edit(
            d,
            e.timeline_edit().unwrap().identity,
            TimelineCommand::MoveKeys {
                keys: vec![key(11)],
                anchor: key(11),
                time_delta: delta,
                value_delta: 0.,
            },
        )?;
    }
    assert!((e.timeline_projection().unwrap().key(&key(11)).unwrap().time - 0.8).abs() < 1e-6);
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    assert!(e.can_undo());
    e.execute(EditorCommand::Undo)?;
    assert!(e.timeline_edit().is_none());
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    e.execute_timeline(
        d,
        TimelineCommand::SetKey {
            key: key(11),
            time: 0.8,
            value: 0.6,
        },
    )?;
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    e.execute(EditorCommand::Undo)?;
    assert_eq!(
        e.timeline_projection()
            .unwrap()
            .key(&key(11))
            .unwrap()
            .value,
        0.5
    );
    assert!(e.timeline_view().unwrap().keys.contains(&key(11)));
    e.begin_timeline_edit(d, "No change")?;
    e.finish_timeline_edit(d, e.timeline_edit().unwrap().identity)?;
    assert_eq!(e.document().unwrap().history_lengths(), (0, 1));
    e.execute(EditorCommand::Redo)?;
    assert_eq!(
        e.timeline_projection()
            .unwrap()
            .key(&key(11))
            .unwrap()
            .value,
        0.6
    );
    Ok(())
}

#[test]
fn duplicate_targets_require_concrete_tracks_and_opaque_unresolved_are_read_only()
-> anyhow::Result<()> {
    let (mut e, _temp) = fixture(true, false)?;
    let d = e.active_id().unwrap();
    e.seek_timeline(d, 0.6)?;
    assert!(e.execute_timeline(d, write(2, None, 0.9)).is_err());
    e.execute_timeline(d, write(2, Some(id(8)), 0.9))?;
    let clip = e.document().unwrap().motion_definition(&id(4)).unwrap();
    assert_eq!(clip.tracks[0].segments[0].end().value, 0.9);
    assert_eq!(clip.tracks[1].segments[0].end().value, 0.5);
    let unknown = TimelineKeyRef {
        clip_id: id(4),
        track_id: id(50),
        key_id: id(51),
    };
    assert!(
        e.execute_timeline(
            d,
            TimelineCommand::MoveKeys {
                keys: vec![unknown.clone()],
                anchor: unknown.clone(),
                time_delta: 0.,
                value_delta: 0.1
            }
        )
        .is_err()
    );
    assert!(
        e.execute_timeline(
            d,
            TimelineCommand::SetKey {
                key: unknown,
                time: 0.4,
                value: 0.3
            }
        )
        .is_err()
    );
    let (mut opaque, _temp) = fixture(false, true)?;
    let d = opaque.active_id().unwrap();
    assert!(!opaque.timeline_projection().unwrap().editable);
    assert!(opaque.begin_timeline_edit(d, "Forbidden").is_err());
    Ok(())
}

#[test]
fn explicitly_selected_subframe_key_keeps_exact_time_with_snap_enabled() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.update_timeline_view(d, |view| view.snap = true)?;
    e.seek_timeline(d, 0.1137)?;
    e.execute_timeline(
        d,
        TimelineCommand::WriteValue {
            channel: TimelineChannelId::Property(StateProperty::Parameter { parameter: id(2) }),
            track_id: None,
            selected_key: Some(key(10)),
            value: 0.1,
        },
    )?;
    let clip = e.document().unwrap().motion_definition(&id(4)).unwrap();
    assert_eq!(clip.tracks[0].initial.time, 0.1137);
    assert_eq!(clip.tracks[0].initial.id, id(10));
    assert_eq!(clip.tracks[0].keys().count(), 3);
    e.execute_timeline(
        d,
        TimelineCommand::InsertKey {
            channel: TimelineChannelId::Property(StateProperty::Parameter { parameter: id(3) }),
            track_id: None,
            selected_key: None,
        },
    )?;
    let track = e
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap()
        .tracks
        .last()
        .unwrap()
        .clone();
    assert_eq!(track.initial.time, 0.1137);
    assert_eq!(track.initial.value, 0.3);
    Ok(())
}

#[test]
fn inspector_value_and_event_text_edits_preserve_subframe_times() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.execute_timeline(
        d,
        TimelineCommand::Event {
            id: id(40),
            time: f64::from(0.1137_f32),
            value: "Original".into(),
        },
    )?;
    e.update_timeline_view(d, |view| view.snap = true)?;
    let original = e
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap()
        .as_ref()
        .clone();
    let initial = &original.tracks[0].initial;
    e.execute_timeline(
        d,
        TimelineCommand::SetKey {
            key: key(10),
            time: f64::from(initial.time),
            value: 0.25,
        },
    )?;
    assert_eq!(
        e.timeline_projection().unwrap().key(&key(10)).unwrap().time,
        f64::from(initial.time)
    );
    e.execute_timeline(
        d,
        TimelineCommand::Event {
            id: id(40),
            time: f64::from(original.events[0].time),
            value: "Renamed".into(),
        },
    )?;
    let clip = e.document().unwrap().motion_definition(&id(4)).unwrap();
    assert_eq!(clip.events[0].time, original.events[0].time);
    assert_eq!(clip.events[0].value, "Renamed");
    assert_eq!(clip.tracks[0].initial.value, 0.25);
    // Explicit time edits still use frame snapping.
    e.execute_timeline(
        d,
        TimelineCommand::SetKey {
            key: key(10),
            time: 0.24,
            value: 0.25,
        },
    )?;
    e.execute_timeline(
        d,
        TimelineCommand::Event {
            id: id(40),
            time: 0.24,
            value: "Renamed".into(),
        },
    )?;
    let clip = e.document().unwrap().motion_definition(&id(4)).unwrap();
    assert_eq!(clip.tracks[0].initial.time, 0.24);
    assert_eq!(clip.events[0].time, 0.24);
    Ok(())
}

#[test]
fn shrinking_motion_reconciles_the_edit_head_with_the_preview_clock() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.seek_timeline(d, 1.9)?;
    e.execute_timeline(
        d,
        TimelineCommand::Timing {
            duration: 1.6,
            fps: 30.,
            looping: false,
            fade_in: Some(0.),
            fade_out: Some(0.),
        },
    )?;
    assert_eq!(e.animation().unwrap().time, 1.6);
    assert_eq!(e.animation().unwrap().edit_time, 1.6);
    e.execute_timeline(d, write(3, None, 0.4))?;
    let clip = e.document().unwrap().motion_definition(&id(4)).unwrap();
    assert_eq!(clip.tracks.last().unwrap().initial.time, 1.6);
    Ok(())
}

#[test]
fn selection_publication_rejects_partial_writes_and_undoes_as_one() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let doc = e.active_id().unwrap();
    e.seek_timeline(doc, 0.37)?;
    let before = e.document().unwrap().view().model().content_id();
    let initial = e.timeline_projection().unwrap();
    let invalid = TimelineCommand::WriteSelection(vec![write(3, None, 0.7), write(999, None, 0.4)]);
    assert!(e.execute_timeline(doc, invalid).is_err());
    assert!(e.timeline_edit().is_none());
    assert_eq!(e.document().unwrap().view().model().content_id(), before);
    assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    assert_eq!(
        e.timeline_projection().unwrap().tracks.len(),
        initial.tracks.len()
    );
    let both = TimelineCommand::WriteSelection(vec![write(2, None, 0.4), write(3, None, 0.7)]);
    e.execute_timeline(doc, both)?;
    assert!(e.animation().unwrap().candidate.is_none());
    assert!(e.timeline_edit().is_none());
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    for n in [2, 3] {
        let channel = TimelineChannelId::Property(StateProperty::Parameter { parameter: id(n) });
        assert_eq!(e.motion_field_key_at_head(&channel), Some(true));
    }
    let keys = e.timeline_view().unwrap().keys.clone();
    assert_eq!(keys.len(), 2);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(e.document().unwrap().view().model().content_id(), before);
    e.execute(EditorCommand::Redo)?;
    for key in &keys {
        assert!(e.timeline_projection().unwrap().key(key).is_some());
    }
    Ok(())
}

#[test]
fn repeated_absolute_pose_reuses_only_the_last_valid_draft() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let doc = e.active_id().unwrap();
    e.seek_timeline(doc, 0.37)?;
    let gesture = e.begin_timeline_edit(doc, "Drag")?;
    let first = e.update_timeline_edit(doc, gesture, write(3, None, 0.4))?;
    let projection = e.timeline_projection().unwrap();
    let duplicate = e.update_timeline_edit(doc, gesture, write(3, None, 0.4))?;
    assert_eq!(duplicate, first);
    assert!(std::sync::Arc::ptr_eq(
        &projection,
        &e.timeline_projection().unwrap()
    ));
    let next = e.update_timeline_edit(doc, gesture, write(3, None, 0.6))?;
    assert_eq!(next.revision, first.revision + 1);
    let last = e.update_timeline_edit(doc, gesture, write(3, None, 0.4))?;
    assert_eq!(last.revision, next.revision + 1);
    e.finish_timeline_edit(doc, gesture)?;
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    assert!(
        e.update_timeline_edit(doc, gesture, write(3, None, 0.4))
            .is_err()
    );
    Ok(())
}

#[test]
fn selection_insert_preserves_channels_and_matches_fresh_projection() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    let doc = editor.active_id().unwrap();
    let original = editor.timeline_projection().unwrap();
    editor.seek_timeline(doc, 0.37)?;
    editor.execute_timeline(
        doc,
        TimelineCommand::WriteSelection(vec![write(2, Some(id(8)), 0.43)]),
    )?;
    let current = editor.timeline_projection().unwrap();
    assert!(std::sync::Arc::ptr_eq(
        &current.channels,
        &original.channels
    ));
    assert_eq!(
        current.tracks[&id(8)].keys.len(),
        original.tracks[&id(8)].keys.len() + 1
    );
    let fresh = TimelineProjection::new(editor.document().unwrap(), &id(4))?;
    assert_eq!(current.tracks[&id(8)].keys, fresh.tracks[&id(8)].keys);
    for key in &fresh.tracks[&id(8)].keys {
        assert_eq!(current.key(&key.reference), Some(key));
    }
    assert_eq!(current.rows, fresh.rows);
    editor.execute(EditorCommand::Undo)?;
    assert_eq!(
        editor.timeline_projection().unwrap().tracks[&id(8)]
            .keys
            .len(),
        original.tracks[&id(8)].keys.len()
    );
    Ok(())
}

#[test]
fn changing_one_clip_retains_other_track_rows_through_history() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    let doc = editor.active_id().unwrap();
    let previous = editor.document().unwrap().hierarchy_choices_revision();
    editor.create_timeline_motion(doc)?;
    let document = editor.document().unwrap();
    let choices = document.hierarchy_choices_revision();
    assert_ne!(previous, choices);
    let original = document.object_index();
    let track = ObjectRef::new(ObjectKind::MotionTrack, id(8));
    let retained = original.get(&track).unwrap();
    editor.seek_timeline(doc, 0.37)?;
    editor.execute_timeline(
        doc,
        TimelineCommand::WriteSelection(vec![write(2, None, 0.43)]),
    )?;
    let inserted = editor.document().unwrap().object_index();
    assert!(inserted.objects.len() > original.objects.len());
    for command in [None, Some(EditorCommand::Undo), Some(EditorCommand::Redo)] {
        if let Some(command) = command {
            editor.execute(command)?;
        }
        let document = editor.document().unwrap();
        assert_eq!(choices, document.hierarchy_choices_revision());
        let index = document.object_index();
        assert!(std::ptr::eq(retained, index.get(&track).unwrap()));
        let fresh = ObjectIndex::build(&document.skeletal_document());
        let refs = |index: &ObjectIndex| {
            index
                .objects
                .iter()
                .map(|r| r.reference.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(refs(&index), refs(&fresh));
    }
    Ok(())
}
