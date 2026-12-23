use super::common::*;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_editor_core::*;

#[test]
fn parameter_input_rejects_other_axes_and_cannot_end_a_replacement_edit() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    let doc = editor.active_id().unwrap();
    editor.seek_timeline(doc, 0.6)?;
    let before = editor.document().unwrap().history_lengths();
    let x = ParameterBatch::exact(vec![(id(2), 0.4)]).unwrap();
    let y = ParameterBatch::exact(vec![(id(3), 0.7)]).unwrap();
    let both = ParameterBatch::exact(vec![(id(2), 0.4), (id(3), 0.7)]).unwrap();
    assert!(ControllerGesture::begin(&mut editor, doc, &[&id(2), &id(3)], 0).is_err());
    assert!(editor.timeline_edit().is_none());
    let mut first = ControllerGesture::begin(&mut editor, doc, &[&id(2)], 0)?;
    assert!(first.update(&mut editor, &both).is_err());
    assert!(first.update(&mut editor, &y).is_err());
    first.update(&mut editor, &x)?;
    editor.cancel_timeline_edit();
    let mut second = ControllerGesture::begin(&mut editor, doc, &[&id(2)], 0)?;
    second.update(&mut editor, &x)?;
    assert!(first.update(&mut editor, &x).is_err());
    first.end(&mut editor, true)?;
    assert!(second.valid(&editor));
    second.end(&mut editor, false)?;
    assert_eq!(editor.document().unwrap().history_lengths(), before);
    Ok(())
}

#[test]
fn controller_batch_motion_uses_one_undo_and_rejects_ambiguous_pairs() -> anyhow::Result<()> {
    for ambiguous in [false, true] {
        let (mut e, _temp) = fixture(ambiguous, false)?;
        let doc = e.active_id().unwrap();
        let batch = ParameterBatch::exact(vec![(id(3), 0.6), (id(2), 0.4)]).unwrap();
        assert_eq!(batch.commit_motion(&mut e, doc).is_err(), ambiguous);
        assert!(e.timeline_edit().is_none());
        assert_eq!(
            e.document().unwrap().history_lengths().0,
            usize::from(!ambiguous)
        );
        if !ambiguous {
            e.execute(EditorCommand::Undo)?;
        }
    }
    Ok(())
}

fn channel(n: u32) -> TimelineChannelId {
    StateProperty::Parameter { parameter: id(n) }.into()
}

fn batch(n: u32, value: f32) -> ParameterBatch {
    ParameterBatch::exact(vec![(id(n), value)]).unwrap()
}

#[test]
fn returning_to_baseline_keeps_one_edit_and_removes_temporary_keys() -> anyhow::Result<()> {
    for n in [2, 3] {
        let (mut e, _temp) = fixture(false, false)?;
        let doc = e.active_id().unwrap();
        e.seek_timeline(doc, 0.4)?;
        let before = e.timeline_projection().unwrap();
        let original = batch(n, e.motion_field_value(&channel(n)).unwrap());
        let mut gesture = ControllerGesture::begin(&mut e, doc, &[&id(n)], 0)?;
        let token = e.timeline_edit().unwrap().identity;
        assert!(!gesture.update(&mut e, &original)?);
        assert!(gesture.update(&mut e, &batch(n, 0.9))?);
        let pending = e.animation_request().unwrap();
        assert!(gesture.update(&mut e, &original)?);
        let restored = e.timeline_edit().expect("gesture owns its draft").identity;
        assert_eq!(token.edit, restored.edit);
        assert!(restored.revision > pending.identity.candidate.unwrap().revision);
        assert!(std::sync::Arc::ptr_eq(
            &before,
            &e.timeline_projection().unwrap()
        ));
        assert_eq!(
            e.motion_field_key_at_head(&channel(n)),
            (n == 2).then_some(false)
        );
        assert_eq!(
            e.animation_request().unwrap().identity.candidate,
            Some(restored)
        );
        assert!(gesture.update(&mut e, &batch(n, 0.9))?);
        assert_eq!(e.motion_field_value(&channel(n)), Some(0.9));
        assert_eq!(e.timeline_edit().unwrap().identity.edit, token.edit);
        assert!(gesture.update(&mut e, &original)?);
        gesture.end(&mut e, true)?;
        assert!(e.timeline_edit().is_none());
        assert_eq!(e.document().unwrap().history_lengths(), (0, 0));
    }
    Ok(())
}

#[test]
fn restored_gesture_cannot_resume_after_cancellation_or_replacement() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let doc = e.active_id().unwrap();
    e.seek_timeline(doc, 0.6)?;
    let mut gesture = ControllerGesture::begin(&mut e, doc, &[&id(2)], 0)?;
    gesture.update(&mut e, &batch(2, 0.3))?;
    gesture.update(&mut e, &batch(2, 0.5))?;
    e.end_editing(doc, EditingLifecycle::BlockingUi)?;
    assert!(!gesture.valid(&e));
    batch(2, 0.9).commit_motion(&mut e, doc)?;
    assert!(gesture.update(&mut e, &batch(2, 0.2)).is_err());
    gesture.end(&mut e, true)?;
    assert_eq!(e.motion_field_value(&channel(2)), Some(0.9));
    assert_eq!(e.document().unwrap().history_lengths(), (1, 0));
    Ok(())
}

#[test]
fn restored_gesture_cannot_overwrite_an_external_publication() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let doc = e.active_id().unwrap();
    e.seek_timeline(doc, 0.6)?;
    let mut gesture = ControllerGesture::begin(&mut e, doc, &[&id(2)], 0)?;
    gesture.update(&mut e, &batch(2, 0.3))?;
    gesture.update(&mut e, &batch(2, 0.5))?;
    let host = e.runtime_host();
    let session = e.document().unwrap().runtime_session_id();
    let client = host.write().register_client()?;
    crate::support::publish_host(&host, client, session, "External value", |commands| {
        let mut clip = commands.read_document()?.motion(&id(4)).unwrap().clone();
        std::sync::Arc::make_mut(&mut clip.tracks[0].segments)[0]
            .end_mut()
            .value = 0.85;
        commands.replace_motion(clip)
    })?;
    e.sync_runtime()?;
    assert!(!gesture.valid(&e));
    assert!(gesture.update(&mut e, &batch(2, 0.2)).is_err());
    gesture.end(&mut e, true)?;
    assert_eq!(e.motion_field_value(&channel(2)), Some(0.85));
    assert!(e.timeline_edit().is_none());
    Ok(())
}

#[test]
fn shared_parameter_curves_reject_conflicts_and_coalesce_equal_writes() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let doc = e.active_id().unwrap();
    e.seek_timeline(doc, 0.6)?;
    e.execute_timeline(doc, write(3, None, 0.5))?;
    let track = e
        .timeline_projection()
        .unwrap()
        .channel(&channel(3))
        .unwrap()
        .tracks[0]
        .clone();
    e.execute_timeline(
        doc,
        TimelineCommand::CurveSource {
            track,
            source_track: Some(id(8)),
        },
    )?;
    for time in [0.6, 1.] {
        e.seek_timeline(doc, time)?;
        let before = e.document().unwrap().motion_definition(&id(4)).unwrap();
        let history = e.document().unwrap().history_lengths();
        let pair = |y| ParameterBatch::exact(vec![(id(2), 0.4), (id(3), y)]).unwrap();
        assert!(pair(0.7).commit_motion(&mut e, doc).is_err());
        assert!(e.timeline_edit().is_none());
        assert_eq!(
            e.document().unwrap().motion_definition(&id(4)).unwrap(),
            before
        );
        assert_eq!(e.document().unwrap().history_lengths(), history);
        pair(0.4).commit_motion(&mut e, doc)?;
        for n in [2, 3] {
            assert_eq!(e.motion_field_value(&channel(n)), Some(0.4));
            assert_eq!(e.motion_field_key_at_head(&channel(n)), Some(true));
        }
        assert_eq!(e.document().unwrap().history_lengths().0, history.0 + 1);
        e.execute(EditorCommand::Undo)?;
        assert_eq!(
            e.document().unwrap().motion_definition(&id(4)).unwrap(),
            before
        );
    }
    Ok(())
}

#[test]
fn pad_focus_preserves_target_order_and_rejected_samples_are_atomic() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    editor.set_editing_context(EditingContext::Modeling)?;
    let doc = editor.active_id().unwrap();
    let mut gesture = ControllerGesture::begin(&mut editor, doc, &[&id(2), &id(3)], 1)?;
    assert!(!gesture.is_motion());
    let model = editor.document().unwrap();
    assert_eq!(model.context().parameter_focus.as_ref().unwrap().id, id(3));
    assert_eq!(gesture.original().entries(), &[(id(2), 0.), (id(3), 0.3)]);
    let revision = model.preview_revision();
    let before = model.parameters();
    let swapped = ParameterBatch::exact(vec![(id(3), 0.7), (id(2), 0.4)]).unwrap();
    let invalid = ParameterBatch::exact(vec![(id(2), 0.4), (id(3), 3.)]).unwrap();
    for rejected in [swapped, invalid, batch(2, 0.4)] {
        assert!(gesture.update(&mut editor, &rejected).is_err());
        assert_eq!(editor.document().unwrap().parameters(), before);
        assert_eq!(editor.document().unwrap().preview_revision(), revision);
    }
    let valid = ParameterBatch::exact(vec![(id(2), 0.4), (id(3), 0.7)]).unwrap();
    assert!(gesture.update(&mut editor, &valid)?);
    assert!(!gesture.update(&mut editor, &valid)?);
    gesture.end(&mut editor, false)?;
    let model = editor.document().unwrap();
    assert_eq!(model.preview_revision(), revision + 1);
    for parameter in model.parameters() {
        assert_eq!(
            parameter.value,
            if parameter.id == id(2) { 0.4 } else { 0.7 }
        );
    }
    assert_eq!(model.history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn unchanged_or_invalid_motion_batches_leave_no_keys_or_history() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    let doc = editor.active_id().unwrap();
    editor.seek_timeline(doc, 0.4)?;
    let before = editor
        .document()
        .unwrap()
        .motion_definition(&id(4))
        .unwrap();
    let x = editor.motion_field_value(&channel(2)).unwrap();
    let y = editor.motion_field_value(&channel(3)).unwrap();
    batch(3, y).commit_motion(&mut editor, doc)?;
    ParameterBatch::exact(vec![(id(2), x), (id(3), y)])
        .unwrap()
        .commit_motion(&mut editor, doc)?;
    let invalid = ParameterBatch::exact(vec![(id(3), 0.8), (id(2), 3.)]).unwrap();
    assert!(invalid.commit_motion(&mut editor, doc).is_err());
    assert!(editor.timeline_edit().is_none());
    assert_eq!(
        editor
            .document()
            .unwrap()
            .motion_definition(&id(4))
            .unwrap(),
        before
    );
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}

#[test]
fn saving_at_the_press_value_cannot_publish_the_previous_sample() -> anyhow::Result<()> {
    let (mut editor, _temp) = fixture(false, false)?;
    let doc = editor.active_id().unwrap();
    editor.seek_timeline(doc, 0.6)?;
    let mut gesture = ControllerGesture::begin(&mut editor, doc, &[&id(2)], 0)?;
    gesture.update(&mut editor, &batch(2, 0.3))?;
    gesture.update(&mut editor, &batch(2, 0.5))?;
    editor.end_editing(doc, EditingLifecycle::Save)?;
    assert!(!gesture.valid(&editor));
    gesture.end(&mut editor, true)?;
    assert_eq!(editor.motion_field_value(&channel(2)), Some(0.5));
    assert_eq!(editor.document().unwrap().history_lengths(), (0, 0));
    Ok(())
}
