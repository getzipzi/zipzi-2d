use super::common::*;
use zipzi_contract::kernel_tasks::{ClipSelectionItem, ClipSelectionMode::*};
use zipzi_editor_core::*;

#[test]
fn clip_preview_rejects_stale_frames_and_tracks_candidates_through_undo() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    let mut evaluator = AnimationEvaluator::default();
    let items = [ClipSelectionItem::Track { track: id(8) }];
    e.seek_timeline(d, 0.6)?;
    let full = evaluate(&mut e, &mut evaluator)?;
    assert_eq!(full.snapshot.parameters[&id(2)], 0.5);
    e.toggle_clip_items(d, Exclude, &items)?;
    assert!(!e.accepts_animation(full.identity));
    let muted = evaluate(&mut e, &mut evaluator)?;
    assert_eq!(muted.snapshot.parameters[&id(2)], 0.);
    // The unresolved channel prevents strict Solo. Preserve the prior Mute.
    assert!(e.toggle_clip_items(d, Only, &items).is_err());
    assert!(e.animation_request().is_none());
    e.begin_timeline_edit(d, "Value")?;
    for value in [0.8, 0.9] {
        e.update_timeline_edit(
            d,
            e.timeline_edit().unwrap().identity,
            write(2, None, value),
        )?;
        assert_eq!(
            evaluate(&mut e, &mut evaluator)?.snapshot.parameters[&id(2)],
            0.
        );
    }
    e.cancel_timeline_edit();
    e.execute_timeline(d, write(2, None, 0.8))?;
    assert_eq!(
        evaluate(&mut e, &mut evaluator)?.snapshot.parameters[&id(2)],
        0.
    );
    e.toggle_clip_comparison(d)?;
    assert_eq!(
        evaluate(&mut e, &mut evaluator)?.snapshot.parameters[&id(2)],
        0.8
    );
    e.execute(EditorCommand::Undo)?;
    assert_eq!(
        evaluate(&mut e, &mut evaluator)?.snapshot.parameters[&id(2)],
        0.5
    );
    e.toggle_clip_comparison(d)?;
    assert_eq!(
        evaluate(&mut e, &mut evaluator)?.snapshot.parameters[&id(2)],
        0.
    );
    e.set_animation_preview_mode(d, AnimationPreviewMode::Result)?;
    assert!(e.animation().unwrap().clip_selection().is_none());
    assert!(e.animation_request().unwrap().clip_filter.is_none());
    Ok(())
}

#[test]
fn clip_preview_groups_toggle_all_members_during_playback() -> anyhow::Result<()> {
    let (mut e, _temp) = fixture(true, false)?;
    let d = e.active_id().unwrap();
    let p = e.timeline_projection().unwrap();
    let group = p.preview_items(&TimelineRowId::Parameters).unwrap().clone();
    assert_eq!(group.len(), 2);
    e.toggle_animation()?;
    e.toggle_clip_items(d, Exclude, &group[..1])?;
    e.toggle_clip_items(d, Exclude, &group)?;
    assert_eq!(
        e.animation().unwrap().clip_selection().unwrap().items.len(),
        2
    );
    e.toggle_clip_items(d, Exclude, &group)?;
    assert!(e.animation().unwrap().clip_selection().is_none());
    assert!(e.animation().unwrap().playing);
    Ok(())
}

#[test]
fn clip_preview_is_local_to_editor_and_does_not_change_saved_motion() -> anyhow::Result<()> {
    let (mut e, temp) = fixture(false, false)?;
    let d = e.active_id().unwrap();
    e.seek_timeline(d, 0.6)?;
    let history = e.document().unwrap().history_lengths();
    e.toggle_clip_items(d, Exclude, &[ClipSelectionItem::Track { track: id(8) }])?;
    let mut evaluator = AnimationEvaluator::default();
    assert_eq!(
        evaluate(&mut e, &mut evaluator)?.snapshot.parameters[&id(2)],
        0.
    );
    assert_eq!(e.document().unwrap().history_lengths(), history);
    let source = e.document().unwrap().skeletal_document();
    let mut independent = zipzi_animation::MotionEditingPreview::new(&source);
    assert_eq!(
        independent.sample_elapsed(&id(4), 0.6)?.parameters[&id(2)],
        0.5
    );
    let task = e.prepare_save(d, &temp.path().join("filtered.zipzi"), false)?;
    let saved = e.finish_save(&mut task.run())?;
    let reopened = Document::open(&saved.path)?;
    assert_eq!(
        reopened.skeletal_document().motion(&id(4)),
        source.motion(&id(4))
    );
    Ok(())
}
