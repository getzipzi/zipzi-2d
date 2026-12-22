use super::common::*;
use zipzi_core::{
    document::{MotionEdit, MotionEvent},
    state::PasteDestination as Target,
};
use zipzi_editor_core::{ObjectKind as K, ObjectRef as Row, *};

fn paste(editor: &mut Editor, target: Target) -> anyhow::Result<Vec<Row>> {
    let id = editor.active_id().unwrap();
    let plan = editor.plan_object_paste(id, target, "copy")?;
    Ok(editor.execute_object_paste(id, &plan)?.suggested_selection)
}

fn motion(editor: &mut Editor, edit: MotionEdit) -> anyhow::Result<()> {
    let id = editor.active_id().unwrap();
    let plan = editor.plan_motion_authoring(id, edit)?;
    editor.execute_motion_authoring(id, &plan)?;
    Ok(())
}

#[test]
fn registration_captures_overrides_but_keeps_live_clip_and_undo_restores_workspace()
-> anyhow::Result<()> {
    let (mut e, _assets) = setup()?;
    let d = e.active_id().unwrap();
    e.select_motion(
        e.active_id().unwrap(),
        e.document().unwrap().motion_resources()[1]
            .selection
            .clone(),
    )?;
    let source = e.document().unwrap().skeletal_document();
    let group = &source.motion_groups()[0];
    let entry = &group.entries[1];
    let row = Row::new(K::MotionRegistration, &entry.id);
    let target = CommandTarget::AnimationLibrary {
        document: d,
        section: zipzi_editor_core::AssetKind::Motions,
    };
    assert_eq!(
        &*e.object_clipboard_selection(target),
        std::slice::from_ref(&row)
    );
    e.copy_objects(d, std::slice::from_ref(&row))?;
    let mut changed = entry.clone();
    changed.fade_in = Some(0.4);
    changed.sound = None;
    motion(
        &mut e,
        MotionEdit::PatchRegistration {
            id: entry.id.clone(),
            expected: entry.clone(),
            entry: changed.clone(),
        },
    )?;
    let prior = Row::new(K::MotionGroup, &group.id);
    e.select_workspace_objects(d, vec![prior.clone()])?;
    e.toggle_animation()?;
    e.advance_animation_clock(0.4);
    let playback = e.animation().unwrap().motion.clone();
    let before = e.document().unwrap().history_lengths();
    let first = paste(&mut e, Target::Original)?;
    let state = e.document().unwrap().skeletal_document();
    let entries = &state.motion_groups()[0].entries;
    assert_eq!(entries[1], changed);
    assert_eq!(entries[2].id, first[0].id);
    assert_eq!(entries[2].clip_id, entry.clip_id);
    assert_eq!(entries[2].sound, entry.sound);
    assert_eq!(entries[2].fade_in, entry.fade_in);
    assert_eq!(entries[2].fade_out, entry.fade_out);
    assert_eq!(state.motion_order(), source.motion_order());
    assert_eq!(e.document().unwrap().history_lengths(), (before.0 + 1, 0));
    assert_eq!(e.workspace_selection(), first);
    assert_eq!(e.animation().unwrap().motion, playback);
    assert_eq!(e.animation().unwrap().time, 0.4);
    assert!(e.animation().unwrap().playing);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(e.workspace_selection(), [prior]);
    e.execute(EditorCommand::Redo)?;
    assert_eq!(e.workspace_selection(), first);
    let second = paste(&mut e, Target::Original)?;
    let m = e.document().unwrap().skeletal_document();
    assert_eq!(m.motion_groups()[0].entries[3].id, second[0].id);
    Ok(())
}

#[test]
fn group_and_rows_expand_once_preserve_source_order_and_share_the_original_motion()
-> anyhow::Result<()> {
    let (mut e, _temp) = setup()?;
    let d = e.active_id().unwrap();
    let source = e.document().unwrap().skeletal_document();
    let group = &source.motion_groups()[0];
    let owner = Row::new(K::MotionGroup, &group.id);
    let second = Row::new(K::MotionRegistration, &group.entries[1].id);
    let root = Row::new(K::MotionRegistration, &source.motion_roots()[0].id);
    e.copy_objects(d, &[second, owner, root.clone()])?;
    let plan = e.plan_object_paste(d, Target::Original, "copy")?;
    assert_eq!(plan.effects().created, 4);
    assert!(
        e.plan_object_paste(d, Target::MotionGroup(group.id.clone()), "copy")
            .is_err()
    );
    let copies = e.execute_object_paste(d, &plan)?.suggested_selection;
    let after = e.document().unwrap().skeletal_document();
    let copy = &after.motion_groups()[1];
    assert_eq!(copy.id, copies[1].id);
    assert_eq!(copy.name, format!("{} copy", group.name));
    assert_eq!(copy.entries.len(), 2);
    assert_eq!(copy.entries[1].id, copies[0].id);
    for (a, b) in copy.entries.iter().zip(&group.entries) {
        assert_ne!(a.id, b.id);
        assert_eq!(a.clip_id, b.clip_id);
        assert_eq!(a.fade_in, b.fade_in);
        assert_eq!(a.sound, b.sound);
    }
    assert_eq!(after.motion_roots()[1].id, copies[2].id);
    assert_eq!(after.motion_order(), source.motion_order());
    e.copy_objects(d, &[root])?;
    let pasted = paste(&mut e, Target::MotionGroup(copy.id.clone()))?;
    let state = e.document().unwrap().skeletal_document();
    assert_eq!(
        state.motion_groups()[1].entries.last().unwrap().id,
        pasted[0].id
    );
    assert_eq!(state.motion_roots(), after.motion_roots());
    Ok(())
}

#[test]
fn content_paste_freezes_keys_events_and_sound_and_keeps_transport_on_source() -> anyhow::Result<()>
{
    let (mut e, _temp) = setup()?;
    let d = e.active_id().unwrap();
    e.select_motion(
        e.active_id().unwrap(),
        e.document().unwrap().motion_resources()[0]
            .selection
            .clone(),
    )?;
    let playback = e.animation().unwrap().motion.clone().unwrap();
    let event = MotionEvent {
        id: uuid::Uuid::new_v4().to_string(),
        time: 0.5,
        value: "start".into(),
        extensions: Default::default(),
        skeletal: None,
    };
    motion(
        &mut e,
        MotionEdit::SetEvent {
            clip: playback.clip_id.clone(),
            event: event.clone(),
        },
    )?;
    let original = e.document().unwrap().skeletal_document();
    let clip = original.motion(&playback.clip_id).unwrap();
    let row = &original.motion_groups()[0].entries[0];
    e.copy_motion_content(d, &[Row::new(K::MotionRegistration, &row.id)])?;
    assert_eq!(e.object_clipboard_kind(), Some(K::Motion));
    motion(
        &mut e,
        MotionEdit::PatchEvent {
            clip: clip.id.clone(),
            id: event.id.clone(),
            time: None,
            value: Some("changed".into()),
        },
    )?;
    e.toggle_animation()?;
    e.advance_animation_clock(0.3);
    let before = e.animation().unwrap().edit_time;
    let result = paste(&mut e, Target::Original)?;
    let state = e.document().unwrap().skeletal_document();
    let new = &state.motion_groups()[0].entries[1];
    assert_eq!(new.id, result[0].id);
    assert_eq!(new.sound, row.sound);
    assert_eq!(new.fade_in, row.fade_in);
    assert_ne!(new.clip_id, row.clip_id);
    let copy = state.motion(&new.clip_id).unwrap();
    assert_eq!(state.motion(&clip.id).unwrap().events[0].value, "changed");
    assert_eq!(copy.events[0].value, "start");
    assert_eq!(copy.tracks[0].target, clip.tracks[0].target);
    assert_eq!(copy.child_ids().count(), clip.child_ids().count());
    assert!(
        copy.child_ids()
            .all(|id| !clip.child_ids().any(|old| old == id))
    );
    assert_eq!(e.animation().unwrap().motion.as_ref(), Some(&playback));
    assert_eq!(e.animation().unwrap().time, 0.3);
    assert_eq!(e.animation().unwrap().edit_time, before);
    assert!(e.animation().unwrap().playing);
    Ok(())
}

#[test]
fn expressions_keep_external_parameters_and_append_entries_without_activating_a_preview()
-> anyhow::Result<()> {
    let (mut e, _temp) = setup()?;
    let d = e.active_id().unwrap();
    expression(&mut e, 2)?;
    let original = e.document().unwrap().skeletal_document();
    let a = original
        .expression(&original.expression_order()[0])
        .unwrap();
    let b = original
        .expression(&original.expression_order()[1])
        .unwrap();
    let active = e
        .animation()
        .unwrap()
        .preview_expression()
        .map(str::to_owned);
    let row = Row::new(K::ExpressionEntry, &a.entries[0].id);
    e.copy_objects(d, &[row.clone(), Row::new(K::Expression, &a.id)])?;
    let result = paste(&mut e, Target::Original)?;
    let state = e.document().unwrap().skeletal_document();
    let copy = state.expression(&result[1].id).unwrap();
    assert_eq!(copy.entries.len(), 1);
    assert_eq!(copy.entries[0].id, result[0].id);
    assert_eq!(copy.fade_in, a.fade_in);
    assert_eq!(copy.fade_out, a.fade_out);
    assert_eq!(copy.entries[0].blend, a.entries[0].blend);
    assert_eq!(copy.entries[0].target, a.entries[0].target);
    e.copy_objects(d, &[row])?;
    let entries = paste(&mut e, Target::Expression(b.id.clone()))?;
    let next = e.document().unwrap().skeletal_document();
    let next_b = next.expression(&b.id).unwrap();
    assert_eq!(next_b.entries.len(), 2);
    assert_eq!(next_b.entries[0], b.entries[0]);
    assert_eq!(next_b.entries[1].id, entries[0].id);
    assert_eq!(
        e.animation().unwrap().preview_expression(),
        active.as_deref()
    );
    e.execute(EditorCommand::Undo)?;
    assert_eq!(
        e.document().unwrap().skeletal_document().expression(&b.id),
        Some(b)
    );
    assert_eq!(e.workspace_selection(), result);
    Ok(())
}

fn combined() -> anyhow::Result<(Editor, tempfile::TempDir)> {
    let (doc, assets) = crate::support::combined_animation_document()?;
    let mut e = crate::support::editor_from_document(doc);
    e.set_workspace(LayoutTemplate::Animation)?;
    Ok((e, assets))
}

#[test]
fn pose_owners_remap_children_and_duplicate_parts_or_links_reject_the_whole_batch()
-> anyhow::Result<()> {
    use zipzi_core::document::{PoseGroup, PoseLink};
    let (mut e, _assets) = combined()?;
    let d = e.active_id().unwrap();
    let doc = e.document().unwrap();
    let session = doc.runtime_session_id();
    let mut pose = doc.pose_definition().unwrap().as_ref().clone();
    let link = PoseLink {
        id: uuid::Uuid::new_v4().to_string(),
        target: pose.groups[0].entries[1].part.clone(),
    };
    pose.groups[0].entries[0].links = Some(vec![link.clone()].into());
    let empty = uuid::Uuid::new_v4().to_string();
    pose.groups.push(PoseGroup {
        id: empty.clone(),
        name: "Destination".into(),
        entries: Default::default(),
    });
    let host = e.runtime_host();
    let client = host.write().register_client()?;
    crate::support::publish_host(&host, client, session, "Seed pose link", |cmd| {
        cmd.replace_pose(Some(pose.clone()))
    })?;
    e.sync_runtime()?;

    let source = &pose.groups[0];
    let entry = Row::new(K::PoseEntry, &source.entries[0].id);
    let child = Row::new(K::PoseLink, &link.id);
    e.copy_objects(
        d,
        &[
            child.clone(),
            Row::new(K::PoseGroup, &source.id),
            entry.clone(),
        ],
    )?;
    let rows = paste(&mut e, Target::Original)?;
    let after = e.document().unwrap().pose_definition().unwrap();
    let group = &after.groups[1];
    assert_eq!(group.id, rows[1].id);
    assert_eq!(group.entries.len(), 2);
    assert_eq!(group.entries[0].id, rows[2].id);
    assert_eq!(group.entries[0].part, source.entries[0].part);
    let links = group.entries[0].links.as_ref().unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].id, rows[0].id);
    assert_eq!(links[0].target, link.target);

    e.copy_objects(d, &[entry])?;
    let before = e.document().unwrap().history_lengths();
    assert!(
        e.plan_object_paste(d, Target::PoseGroup(group.id.clone()), "copy")
            .is_err()
    );
    assert_eq!(e.document().unwrap().history_lengths(), before);
    assert_eq!(e.workspace_selection(), rows);
    let new_entry = paste(&mut e, Target::PoseGroup(empty))?;
    let pasted = e.document().unwrap().pose_definition().unwrap();
    let target = &pasted.groups[2].entries[0];
    assert_eq!(target.id, new_entry[0].id);
    assert_eq!(target.links.as_ref().unwrap()[0].target, link.target);
    e.copy_objects(d, &[child])?;
    let dest = Target::PoseEntry(group.entries[1].id.clone());
    let new_link = paste(&mut e, dest.clone())?;
    assert!(e.plan_object_paste(d, dest, "copy").is_err());
    assert_eq!(e.workspace_selection(), new_link);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(e.document().unwrap().pose_definition().unwrap(), pasted);
    Ok(())
}

#[test]
fn physics_group_clones_the_chain_and_output_retargeting_requires_an_explicit_non_root_node()
-> anyhow::Result<()> {
    let (mut e, _assets) = combined()?;
    let d = e.active_id().unwrap();
    let original = e.document().unwrap().physics_definition().unwrap();
    let group = &original.data.settings[0];
    let output = Row::new(K::PhysicsOutput, &group.outputs[0].id);
    let input = Row::new(K::PhysicsInput, &group.inputs[0].id);
    e.copy_objects(d, &[Row::new(K::PhysicsGroup, &group.id), output.clone()])?;
    let before = e.document().unwrap().history_lengths();
    let plan = e.plan_object_paste(d, Target::Original, "copy")?;
    assert_eq!(plan.effects().shared_physics_parameters, ["Physics output"]);
    assert_eq!(plan.effects().created, 5);
    assert_eq!(e.document().unwrap().history_lengths(), before);
    assert_eq!(
        e.document().unwrap().physics_definition().unwrap(),
        original
    );
    let rows = e.execute_object_paste(d, &plan)?.suggested_selection;
    let after = e.document().unwrap().physics_definition().unwrap();
    let copy = &after.data.settings[1];
    assert_eq!(copy.id, rows[0].id);
    assert_ne!(copy.external_id, group.external_id);
    assert_eq!(after.data.meta.dictionary[1].id, copy.id);
    assert_eq!(after.data.meta.dictionary[1].name, "Probe copy");
    assert_eq!(copy.outputs[0].id, rows[1].id);
    assert_eq!(copy.outputs[0].destination, group.outputs[0].destination);
    assert_eq!(copy.outputs[0].node_id, copy.vertices[1].id);
    assert_ne!(copy.outputs[0].node_id, group.outputs[0].node_id);
    assert_ne!(copy.inputs[0].id, group.inputs[0].id);
    assert_eq!(copy.inputs[0].source, group.inputs[0].source);
    e.execute(EditorCommand::Undo)?;
    assert_eq!(
        e.document().unwrap().physics_definition().unwrap(),
        original
    );
    e.execute(EditorCommand::Redo)?;
    assert_eq!(e.workspace_selection(), rows);
    e.copy_objects(d, &[input])?;
    let target = Target::PhysicsGroup(copy.id.clone());
    let inputs = paste(&mut e, target.clone())?;
    e.copy_objects(d, &[output])?;
    let before = e.document().unwrap().history_lengths();
    assert!(e.plan_object_paste(d, target, "copy").is_err());
    let at = |i: usize| Target::PhysicsNode {
        group: copy.id.clone(),
        node: copy.vertices[i].id.clone(),
    };
    assert!(e.plan_object_paste(d, at(0), "copy").is_err());
    assert_eq!(e.document().unwrap().history_lengths(), before);
    assert_eq!(e.workspace_selection(), inputs);
    let outputs = paste(&mut e, at(1))?;
    let final_asset = e.document().unwrap().physics_definition().unwrap();
    let updated = &final_asset.data.settings[1];
    assert_eq!(updated.inputs[1].id, inputs[0].id);
    assert_eq!(updated.outputs[1].id, outputs[0].id);
    assert_eq!(updated.outputs[1].node_id, updated.vertices[1].id);
    assert_eq!(e.document().unwrap().history_lengths(), (before.0 + 1, 0));
    Ok(())
}

#[test]
fn whole_tracks_require_an_explicit_compatible_clip_and_keep_key_times() -> anyhow::Result<()> {
    let (mut e, _assets) = setup()?;
    let d = e.active_id().unwrap();
    e.select_motion(
        e.active_id().unwrap(),
        e.document().unwrap().motion_resources()[0]
            .selection
            .clone(),
    )?;
    let doc = e.document().unwrap();
    let state = doc.skeletal_document();
    let clip = state.motion(&state.motion_order()[0]).unwrap();
    let track = &clip.tracks[0];
    let session = doc.runtime_session_id();
    let host = e.runtime_host();
    let client = host.write().register_client()?;
    let mut ids = vec![];
    for (name, duration, mode) in [
        ("Short", 0.01, clip.restricted_beziers),
        ("Other mode", clip.duration, !clip.restricted_beziers),
        ("Destination", clip.duration, clip.restricted_beziers),
    ] {
        let mut dest = clip.clone();
        dest.name = name.into();
        dest.id = uuid::Uuid::new_v4().to_string();
        ids.push(dest.id.clone());
        dest.duration = duration;
        dest.restricted_beziers = mode;
        dest.tracks = Default::default();
        dest.track_order.clear();
        dest.events = Default::default();
        crate::support::publish_host(&host, client, session, "Add destination", |cmd| {
            cmd.create_motion(dest)
        })?;
    }
    e.sync_runtime()?;
    e.copy_objects(d, &[Row::new(K::MotionTrack, &track.id)])?;
    let before = e.document().unwrap().history_lengths();
    for target in [
        Target::Original,
        Target::MotionTracks(ids[0].clone()),
        Target::MotionTracks(ids[1].clone()),
        Target::MotionTracks(clip.id.clone()),
    ] {
        assert!(paste(&mut e, target).is_err());
    }
    assert_eq!(e.document().unwrap().history_lengths(), before);
    let copies = paste(&mut e, Target::MotionTracks(ids[2].clone()))?;
    let after = e.document().unwrap().skeletal_document();
    let dest = after.motion(&ids[2]).unwrap();
    assert_eq!(dest.tracks.len(), 1);
    let copy = &dest.tracks[0];
    assert_eq!(copies, [Row::new(K::MotionTrack, &copy.id)]);
    assert_eq!(copy.target, track.target);
    assert_eq!(copy.segments.len(), track.segments.len());
    for (a, b) in track.keys().zip(copy.keys()) {
        assert_eq!((a.time, a.value), (b.time, b.value));
        assert_ne!(a.id, b.id);
    }
    e.execute(EditorCommand::Undo)?;
    assert!(
        e.document()
            .unwrap()
            .skeletal_document()
            .motion(&ids[2])
            .unwrap()
            .tracks
            .is_empty()
    );
    e.execute(EditorCommand::Redo)?;
    assert_eq!(e.workspace_selection(), copies);
    Ok(())
}

#[test]
fn skeletal_track_paste_retains_native_channels_and_refuses_duplicate_drivers() -> anyhow::Result<()>
{
    use zipzi_core::{document::MotionContainer, skeleton::BoneChannel};
    let mut doc = Document::new_blank()?;
    let mut create = |kind, parents: &[ObjectRef]| -> anyhow::Result<ObjectRef> {
        let plan = doc.plan_scene_object_creation(kind, "item".into(), parents)?;
        Ok(doc
            .execute_scene_object_creation(&plan)?
            .suggested_selection[0]
            .clone())
    };
    let part = create(SceneObjectType::Part, &[])?;
    let bone = create(SceneObjectType::Bone, &[part])?;
    let session = doc.runtime_session_id();
    let mut editor = crate::support::editor_from_document(doc);
    let host = editor.runtime_host();
    let client = host.write().register_client()?;
    let id = |n| uuid::Uuid::from_u128(n).to_string();
    crate::support::publish_host(&host, client, session, "Seed bone tracks", |cmd| {
        for n in [1, 2] {
            cmd.edit_motion(MotionEdit::Create {
                id: id(n),
                name: format!("Motion {n}"),
                registration_id: id(n + 10),
                destination: MotionContainer::Root,
            })?;
        }
        for (n, channel) in [(3, BoneChannel::Rotation), (4, BoneChannel::X)] {
            cmd.edit_motion_curve(
                &id(1),
                zipzi_sdk::MotionCurveEdit::WriteBoneKey {
                    bone: bone.id.clone(),
                    channel,
                    track_id: id(n),
                    key_id: id(n + 10),
                    time: 0.5,
                    value: Some(1.),
                },
            )?;
        }
        Ok(())
    })?;
    editor.sync_runtime()?;
    editor.set_workspace(LayoutTemplate::Animation)?;
    editor.resume_function(editor.active_id().unwrap())?;
    let d = editor.active_id().unwrap();
    let dest = Target::MotionTracks(id(2));
    for n in [3, 4] {
        editor.copy_objects(d, &[Row::new(K::MotionTrack, id(n))])?;
        let rows = paste(&mut editor, dest.clone())?;
        assert_ne!(rows[0].id, id(n));
        assert!(paste(&mut editor, dest.clone()).is_err());
    }
    let state = editor.document().unwrap().skeletal_document();
    let clip = state.motion(&id(2)).unwrap();
    assert!(clip.tracks.is_empty());
    let channels = &clip.skeletal.as_ref().unwrap().channels;
    assert_eq!(channels.scalars.len(), 2);
    assert!(
        channels
            .scalars
            .iter()
            .all(|t| t.target == bone.id && t.curve.initial.time == 0.5)
    );
    assert_ne!(channels.scalars[0].initial_key_id, id(13));
    Ok(())
}
