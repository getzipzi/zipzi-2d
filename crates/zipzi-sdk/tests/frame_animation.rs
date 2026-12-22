use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::{function::*, skeleton::*, state::DocumentState, Status};
use zipzi_project::{ProjectImporter, ProjectIo, ResourceStore};
const SLIDER: &str = "54000000-0000-4000-8000-000000000001";
const PHASE: &str = "54000000-0000-4000-8000-000000000002";
fn slider(doc: &DocumentState, motion: &str) -> Result<DocumentState, Status> {
    let mut b = doc.builder();
    b.create_skeletal_constraint(RigConstraint {
        id: SLIDER.into(),
        name: "Scrub".into(),
        target: motion.into(),
        bones: vec![],
        kind: ConstraintKind::Slider {
            source: SliderSource::Manual,
            looping: false,
            additive: false,
        },
        globals: vec![],
        setup: [(ConstraintChannel::Mix, 1.), (ConstraintChannel::Time, 0.)].into(),
        skin_required: false,
        legacy_spine_42: false,
    })?;
    Ok(b.freeze()?.state)
}
fn bind(doc: &DocumentState, motion: &str, owner: &str) -> Result<DocumentState, Status> {
    let mut b = doc.builder();
    b.edit_function_batch(vec![
        FunctionEdit::AddCall {
            owner: owner.into(),
            id: "try".into(),
            function: doc.motion_source(motion).unwrap().function_id.clone(),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Constant {
                    unit: Unit::Seconds,
                    value: 0.5,
                },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: owner.into(),
            call: "try".into(),
            source_instance: Some(motion.into()),
            presets: None,
        },
    ])?;
    Ok(b.freeze()?.state)
}
fn drive(doc: &DocumentState) -> Result<DocumentState, Status> {
    let mut b = doc.builder();
    b.create_parameter(zipzi_core::Parameter {
        id: PHASE.into(),
        name: "Phase".into(),
        runtime_id: "Phase".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })?;
    let key = |x| FunctionEdit::ScalarKey {
        owner: CHARACTER_INSTANCE.into(),
        call: "phase".into(),
        axis: PHASE.into(),
        unit: Unit::Seconds,
        coordinate: x,
        value: x,
    };
    b.edit_function_batch(vec![
        key(0.),
        key(1.),
        FunctionEdit::SetConstraintInput {
            constraint: SLIDER.into(),
            channel: ConstraintChannel::Time,
            source: Some(FunctionOutput {
                call: "phase".into(),
                output: "value".into(),
            }),
        },
    ])?;
    Ok(b.freeze()?.state)
}
fn observe(doc: &DocumentState) -> Result<(), Status> {
    let alt = doc
        .skin_order()
        .iter()
        .find(|i| doc.skin(i).unwrap().name == "alt")
        .unwrap();
    let i = doc
        .rig()
        .unwrap()
        .slots
        .iter()
        .position(|s| s.name == "sprite")
        .unwrap();
    let slot = &doc.rig().unwrap().slots[i];
    let member = slot
        .members
        .iter()
        .find(|m| doc.mesh_sequence(m.target_id()).is_some())
        .unwrap();
    let k = member.target_id();
    let mut eval = zipzi_core::FrameEvaluator::default();
    for (x, skin_id, clear, expected) in [
        (0.25, None, false, Some(0)),
        (0.5, None, false, Some(1)),
        (0.625, None, false, Some(0)),
        (0.5, Some(alt.as_str()), false, None),
        (0.5, None, true, None),
        (0.5, None, false, Some(1)),
    ] {
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            function_trace: Some(Default::default()),
            ..Default::default()
        };
        let mut frame = zipzi_core::DrawableFrame::default();
        let none = [SlotSelection {
            slot_id: &slot.id,
            placeholder_id: None,
        }];
        let input = RigPoseInput {
            skin_id,
            slots: if clear { &none } else { &[] },
            ..Default::default()
        };
        let status = eval.evaluate_rig_with_pose(
            doc,
            &[(PHASE.into(), x)].into(),
            input,
            &mut frame,
            &mut pose,
        );
        if !status.is_ok() {
            return Err(status);
        }
        assert_eq!(
            pose.function_trace.as_ref().unwrap().sliders[0].sample_time,
            f64::from(x)
        );
        assert_eq!(pose.sequences.get(k).copied(), expected);
        let selected = frame.slot_members[i].map(|n| slot.members[n].target_id());
        if clear {
            assert_eq!(selected, None);
        } else if skin_id.is_some() {
            assert_ne!(selected.unwrap(), k);
        } else {
            assert_eq!(selected, Some(k));
        }
        if let Some(n) = expected {
            let drawable = frame.drawables.iter().find(|d| d.id == k).unwrap();
            let image = &doc.mesh_sequence(k).unwrap().frames[n];
            assert_eq!(drawable.texture_asset_id, image.asset);
            assert_eq!(&*drawable.uvs, image.uvs.as_slice());
        }
    }
    Ok(())
}

fn actor() -> zipzi_project::ImportedProject {
    ProjectImporter::default()
        .import_spine(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/spine_compat/dating/sequence.json"),
        )
        .unwrap()
}

#[test]
fn nested_motion_and_slider_use_target_length_and_respect_skin_after_reopen() -> Result<(), Status>
{
    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let imported = actor();
    let doc = &imported.document;
    let seq = &doc.skeletal_motion_by_name("seq").unwrap().id;
    let hide = &doc.skeletal_motion_by_name("hide").unwrap().id;
    let member = doc
        .motion(seq)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .sequences
        .keys()
        .next()
        .unwrap()
        .clone();
    let sample_at = |d: &DocumentState, t: f32| {
        let bound = SkeletalClip::bind_motion(d, seq).unwrap();
        let sample = bound.sample(t).unwrap();
        sample.channels.sequences[&member]
    };
    let mut changed = doc.builder();
    let mut images = doc.mesh_sequence(&member).unwrap().clone();
    images.frames.push(images.frames[1].clone());
    changed.set_mesh_sequence(&member, Some(images))?;
    let three = changed.freeze()?.state;
    assert_eq!((sample_at(doc, 0.625), sample_at(&three, 0.625)), (0, 2));
    assert_eq!(
        slider(doc, hide).err().unwrap().code,
        "UNSUPPORTED_SLIDER_TARGET"
    );
    let nested = bind(doc, seq, &doc.motion_source(hide).unwrap().function_id)?;
    let parent = SkeletalClip::bind_motion(&nested, hide)?;
    let s = parent.sample(0.)?;
    assert!(s.channels.sequences.values().eq([&1]));
    let actual = drive(&slider(doc, seq)?)?;
    for (mix, expected) in [(0., 0), (0.01, 1), (0.49, 1), (0.5, 1), (1., 1)] {
        let mut channels = RigPoseChannels::default();
        channels
            .constraints
            .entry(SLIDER.to_owned())
            .or_default()
            .insert(ConstraintChannel::Mix, mix);
        channels.sequences.insert(member.clone(), 0);
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            function_trace: Some(Default::default()),
            ..Default::default()
        };
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            &actual,
            &[(PHASE.into(), 0.5)].into(),
            RigPoseInput {
                channels: Some(&channels),
                ..Default::default()
            },
            &mut Default::default(),
            &mut pose,
        );
        if !status.is_ok() {
            return Err(status);
        }
        assert_eq!(pose.sequences[&member], expected);
    }
    observe(&actual)?;
    let io = ProjectIo::new(dir, ResourceStore::default());
    let path = dir.join("review.zipzi");
    io.save(&actual, &imported.resources, &path, None, || true)?;
    let reopened = io.load(&path, || true)?;
    observe(&reopened.document)?;
    Ok(())
}

use zipzi_contract::authoring::{MeshSequenceEdit, MeshSequenceFrame, MeshSequenceRedirect};
use zipzi_sdk::{AuthoringSession, MotionCurveEdit, MotionKeyRef, Snapshot};

fn session() -> (AuthoringSession, String, String) {
    let imported = actor();
    let clip = imported.document.skeletal_motion_by_name("seq").unwrap();
    let mesh = clip
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .sequences
        .keys()
        .next()
        .unwrap()
        .clone();
    let id = clip.id.clone();
    (
        AuthoringSession::new(Snapshot::new(imported.document, imported.resources).unwrap()),
        id,
        mesh,
    )
}

fn reorder(indices: &[usize]) -> MeshSequenceEdit {
    MeshSequenceEdit {
        frames: indices
            .iter()
            .map(|&index| MeshSequenceFrame::Existing {
                index,
                replacement: None,
            })
            .collect(),
        setup: None,
        redirects: vec![],
    }
}

fn write(mesh: &str, time: f32, index: usize) -> MotionCurveEdit {
    MotionCurveEdit::WriteSequenceKey {
        mesh: mesh.to_owned(),
        track_id: None,
        key: SequenceKey {
            id: String::new(),
            time,
            index,
            mode: SequenceMode::Hold,
            delay: 0.,
        },
    }
}

#[test]
fn reorder_and_delete_follow_hold_references_without_changing_playback_phase() -> Result<(), Status>
{
    let (mut s, id, mesh) = session();
    let hide = s
        .snapshot()
        .document()
        .skeletal_motion_by_name("hide")
        .unwrap()
        .id
        .clone();
    s.edit("add a second reader", |c| {
        c.edit_motion_curve(&hide, write(&mesh, 0., 1))
    })?;
    let before = s.snapshot().clone();
    let read = |snap: &Snapshot, clip: &str| {
        snap.document()
            .motion(clip)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .sequences[&mesh]
            .clone()
    };
    let original = read(&before, &id);
    s.edit("reverse", |c| c.edit_mesh_sequence(&mesh, reorder(&[1, 0])))?;
    let table = s.snapshot().document().mesh_sequence(&mesh).unwrap();
    assert_eq!(table.setup, 1);
    assert_eq!(
        table.frames[1],
        before.document().mesh_sequence(&mesh).unwrap().frames[0]
    );
    let mut expected = original.clone();
    expected.keys[0].index = 1;
    expected.keys[2].index = 1;
    assert_eq!(read(s.snapshot(), &id), expected);
    assert_eq!(read(s.snapshot(), &hide).keys[0].index, 0);
    s.undo(s.version())?;
    assert_eq!(read(s.snapshot(), &id), original);
    s.redo(s.version())?;
    let version = s.version();
    for (edit, code) in [
        (reorder(&[1]), "SEQUENCE_FRAME_IN_USE"),
        (reorder(&[0]), "SEQUENCE_SETUP_IN_USE"),
        (reorder(&[]), "SEQUENCE_IN_USE"),
        (reorder(&[0, 0]), "INVALID_SEQUENCE_FRAME"),
    ] {
        let err = s
            .edit("reject", |c| c.edit_mesh_sequence(&mesh, edit))
            .err()
            .unwrap();
        assert_eq!(err.code, code);
        assert_eq!(s.version(), version);
        assert_eq!(read(s.snapshot(), &id), expected);
    }
    let mut remove = reorder(&[1]);
    remove.redirects.push(MeshSequenceRedirect {
        previous: 0,
        destination: 0,
    });
    s.edit("replace removed frame", |c| {
        c.edit_mesh_sequence(&mesh, remove)
    })?;
    assert_eq!(read(s.snapshot(), &hide).keys[0].index, 0);
    assert_eq!(read(s.snapshot(), &id), original);
    let copy = super::support::roundtrip(s.snapshot());
    assert_eq!(read(&copy, &id), original);
    assert_eq!(
        copy.document().mesh_sequence(&mesh).unwrap().frames.len(),
        1
    );
    Ok(())
}

#[test]
fn write_update_and_clear_preserve_ids_and_reject_a_static_target() -> Result<(), Status> {
    let (mut s, id, mesh) = session();
    let static_id = s
        .snapshot()
        .document()
        .rig()
        .unwrap()
        .members()
        .find(|m| {
            s.snapshot()
                .document()
                .mesh_sequence(m.target_id())
                .is_none()
        })
        .unwrap()
        .target_id()
        .to_owned();
    let mut clip = s.snapshot().document().motion(&id).unwrap().clone();
    let channels = std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
    let t = channels.sequences.remove(&mesh).unwrap();
    channels.sequences.insert(static_id.clone(), t);
    assert_eq!(
        s.edit("invalid", |c| c.replace_motion(clip))
            .err()
            .unwrap()
            .code,
        "MISSING_MESH_SEQUENCE"
    );
    assert_eq!(
        s.edit("invalid", |c| c
            .edit_motion_curve(&id, write(&mesh, 0.1, 2)))
            .err()
            .unwrap()
            .code,
        "INVALID_SEQUENCE_KEY"
    );
    let asset = s.snapshot().document().mesh_sequence(&mesh).unwrap().frames[0]
        .asset
        .clone();
    let frame = MeshSequenceFrame::Image {
        asset,
        uvs: None,
        positions: None,
    };
    let mut edit = reorder(&[]);
    edit.frames = vec![frame.clone(), frame];
    s.edit("create", |c| {
        c.edit_mesh_sequence(&static_id, edit)?;
        c.edit_motion_curve(&id, write(&static_id, 0.25, 0))
    })?;
    let read = |s: &AuthoringSession| {
        s.snapshot()
            .document()
            .motion(&id)
            .unwrap()
            .skeletal
            .as_ref()
            .unwrap()
            .channels
            .sequences[&static_id]
            .clone()
    };
    let mut first = read(&s);
    assert!(!first.id.is_empty() && !first.keys[0].id.is_empty());
    s.edit("overwrite", |c| {
        c.edit_motion_curve(&id, write(&static_id, 0.25, 1))
    })?;
    first.keys[0].index = 1;
    assert_eq!(first, read(&s));
    s.edit("clear", |c| {
        c.edit_motion_curve(
            &id,
            MotionCurveEdit::DeleteKeys(vec![MotionKeyRef {
                track_id: first.id.clone(),
                key_id: first.keys[0].id.clone(),
            }]),
        )?;
        c.edit_mesh_sequence(&static_id, reorder(&[]))
    })?;
    assert!(s.snapshot().document().mesh_sequence(&static_id).is_none());
    s.undo(s.version())?;
    assert_eq!(read(&s), first);
    Ok(())
}

#[test]
fn cancelled_or_locked_frame_edits_leave_the_published_snapshot_untouched() -> Result<(), Status> {
    let (mut session, id, mesh) = session();
    let version = session.version();
    let doc = session.snapshot().document();
    let mut locks = doc.editor_state().clone();
    let key = &doc
        .motion(&id)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .sequences[&mesh]
        .keys[0];
    locks.objects.entry(key.id.clone()).or_default().locked = true;
    let mut draft = session.begin_draft();
    draft.batch(draft.source(), |c| {
        c.edit_mesh_sequence(&mesh, reorder(&[1, 0]))
    })?;
    drop(draft);
    assert_eq!(session.version(), version);
    let error = session
        .edit("blocked reorder", |c| {
            c.replace_editor_state(locks)?;
            c.edit_mesh_sequence(&mesh, reorder(&[1, 0]))
        })
        .err()
        .unwrap();
    assert_eq!(error.code, "OBJECT_LOCKED");
    let mut invalid = write(&mesh, 0.1, 0);
    if let MotionCurveEdit::WriteSequenceKey { key, .. } = &mut invalid {
        key.mode = SequenceMode::Loop;
    }
    assert_eq!(
        session
            .edit("bad delay", |c| c.edit_motion_curve(&id, invalid))
            .err()
            .unwrap()
            .code,
        "INVALID_SEQUENCE_KEY"
    );
    assert_eq!(session.version(), version);
    Ok(())
}

#[test]
fn nested_discrete_writes_override_direct_tracks_only_when_executed() -> Result<(), Status> {
    use zipzi_animation::{MotionEditingPreview, Participation};
    use zipzi_contract::kernel_tasks::{ClipSelection, ClipSelectionItem, ClipSelectionMode};

    let (mut session, seq, mesh) = session();
    let doc = session.snapshot().document();
    let parent = doc.skeletal_motion_by_name("hide").unwrap().id.clone();
    let slot = doc.slot_member(&mesh).unwrap().0.id.clone();
    session.edit("overlapping discrete tracks", |c| {
        c.edit_motion_curve(&parent, write(&mesh, 0., 0))?;
        c.edit_motion_curve(
            &seq,
            MotionCurveEdit::WriteSlotAttachment {
                slot: slot.clone(),
                placeholder_id: None,
                time: 0.5,
                key_id: None,
                track_id: None,
            },
        )
    })?;
    let doc = session.snapshot().document();
    let nested = bind(doc, &seq, &doc.motion_source(&parent).unwrap().function_id)?;
    let snap = Snapshot::new(nested.clone(), session.snapshot().resources().clone())?;
    let model = snap.compile_playback()?;
    let mut actor = model.instance();
    let parent_handle = model.motion(&parent)?;
    let lower = model.motion(&seq)?;
    actor.select(parent_handle)?;
    assert!(!actor.sample(0.)?.draws().any(|d| d.id == mesh));
    let layer = |motion, weight| zipzi_animation::playback::Layer {
        motion,
        weight,
        time: 0.,
        mode: MixMode::Override,
    };
    for weight in [0.49, 0.5, 0.75, 0.] {
        let layers = [layer(lower, 1.), layer(parent_handle, weight)];
        let frame = actor.sample_layers(&layers)?;
        assert_eq!(frame.draws().any(|d| d.id == mesh), weight < 0.5);
        let choice = &nested.slot(&slot).unwrap().placeholders[0].id;
        actor.set_attachment(&slot, Some(choice))?;
        let frame = actor.sample_layers(&layers)?;
        let draw = frame.draws().find(|d| d.id == mesh).unwrap();
        let image = &nested.mesh_sequence(&mesh).unwrap().frames[usize::from(weight >= 0.5)];
        assert_eq!(draw.uvs, image.uvs.as_slice());
        assert_eq!(draw.texture_id, image.asset);
        actor.clear_overrides();
    }
    let exclude = ClipSelection {
        mode: ClipSelectionMode::Exclude,
        items: vec![ClipSelectionItem::Call {
            instance: parent.clone(),
            path: vec!["try".into()],
        }],
    };
    let sprite = nested
        .rig()
        .unwrap()
        .slots
        .iter()
        .position(|s| s.id == slot)
        .unwrap();
    for selection in [None, Some(&exclude)] {
        let active = selection.is_none();
        let mut preview = MotionEditingPreview::for_clip(&nested, &parent, selection)?;
        for target in [&mesh, &slot] {
            let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
            let (_, trace) = preview
                .observe_elapsed(&parent, 0., Some(target), Some(&mut pose), None)
                .unwrap();
            assert_eq!(pose.sequences[&mesh], usize::from(active));
            assert_eq!(pose.slot_placeholders[sprite].is_none(), active);
            let trace = trace.unwrap();
            let writes: Vec<_> = trace
                .discrete
                .iter()
                .map(|(&i, w)| {
                    (
                        w.overridden,
                        trace.participation[trace.contributions[i].source],
                    )
                })
                .collect();
            let applied = (false, Participation::Applied);
            if active {
                assert_eq!(writes, [(true, Participation::Overridden), applied]);
            } else {
                assert_eq!(writes, [applied]);
            }
        }
    }
    Ok(())
}

#[test]
fn preview_isolates_sequence_tracks_and_nested_calls_and_restores_on_reset() -> Result<(), Status> {
    use zipzi_animation::MotionEditingPreview;
    use zipzi_contract::kernel_tasks::{
        ClipSelection, ClipSelectionItem as Item, ClipSelectionMode::*,
    };
    let (session, seq, mesh) = session();
    let doc = session.snapshot().document();
    let hide = &doc.skeletal_motion_by_name("hide").unwrap().id;
    let nested = bind(doc, &seq, &doc.motion_source(hide).unwrap().function_id)?;
    let track = doc
        .motion(&seq)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .sequences[&mesh]
        .id
        .clone();
    for (id, item) in [
        (&seq, Item::Track { track }),
        (
            hide,
            Item::Call {
                instance: hide.clone(),
                path: vec!["try".into()],
            },
        ),
    ] {
        for (mode, expected) in [(Only, 1), (Exclude, 0)] {
            let mut preview = MotionEditingPreview::for_clip(
                &nested,
                id,
                Some(&ClipSelection {
                    mode,
                    items: vec![item.clone()],
                }),
            )
            .unwrap();
            let read = |preview: &mut MotionEditingPreview| {
                preview
                    .sample_elapsed(id, if id == hide { 0. } else { 0.5 })
                    .unwrap();
                preview
                    .evaluate_drawables_with_pose()
                    .unwrap()
                    .1
                    .sequences
                    .get(&mesh)
                    .copied()
                    .unwrap_or(0)
            };
            assert_eq!(read(&mut preview), expected, "{item:?}");
            preview.set_clip_filter(None);
            assert_eq!(read(&mut preview), 1);
        }
    }
    Ok(())
}

fn map_discrete(doc: &DocumentState, motions: &[&str]) -> Result<DocumentState, Status> {
    let mut b = doc.builder();
    if doc.parameter(PHASE).is_none() {
        b.create_parameter(zipzi_core::Parameter {
            id: PHASE.into(),
            name: "EyeOpen".into(),
            runtime_id: "EyeOpen".into(),
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })?;
    }
    let mut edits = vec![];
    for v in [0., 1.] {
        edits.push(FunctionEdit::ScalarKey {
            owner: CHARACTER_INSTANCE.into(),
            call: "phase".into(),
            axis: PHASE.into(),
            unit: Unit::Seconds,
            coordinate: v,
            value: v,
        });
    }
    for (n, id) in motions.iter().enumerate() {
        let call = format!("blink{n}");
        edits.push(FunctionEdit::AddCall {
            owner: CHARACTER_INSTANCE.into(),
            id: call.clone(),
            function: doc.motion_source(id).unwrap().function_id.clone(),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Output {
                    call: "phase".into(),
                    output: "value".into(),
                },
            }],
        });
        edits.push(FunctionEdit::ApplyPreset {
            owner: CHARACTER_INSTANCE.into(),
            call,
            source_instance: Some(id.to_string()),
            presets: None,
        });
    }
    b.edit_function_batch(edits)?;
    Ok(b.freeze()?.state)
}

#[test]
fn character_discrete_outputs_apply_before_skin_motion_and_slider() -> Result<(), Status> {
    let (session, id, mesh) = session();
    let original = session.snapshot().document();
    let hide = &original.skeletal_motion_by_name("hide").unwrap().id;
    let doc = map_discrete(original, &[&id, hide])?;
    let slot = doc.slot_member(&mesh).unwrap().0;
    let sprite = doc
        .rig()
        .unwrap()
        .slots
        .iter()
        .position(|s| s.id == slot.id)
        .unwrap();
    let normal = [SlotSelection {
        slot_id: &slot.id,
        placeholder_id: Some(&slot.placeholders[0].id),
    }];
    let alt = doc
        .skin_order()
        .iter()
        .find(|i| doc.skin(i).unwrap().name == "alt")
        .unwrap();
    let read = |model: &DocumentState,
                x: f32,
                slots: &[SlotSelection],
                skin_id: Option<&str>,
                channels: Option<&RigPoseChannels>| {
        let mut frame = zipzi_core::DrawableFrame::default();
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            model,
            &[(PHASE.into(), x)].into(),
            RigPoseInput {
                skin_id,
                slots,
                channels,
                ..Default::default()
            },
            &mut frame,
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        let member = frame.slot_members[sprite].map(|n| slot.members[n].target_id().to_owned());
        (member, pose.sequences.get(&mesh).copied())
    };
    assert_eq!(
        read(&doc, 0.499, &[], None, None),
        (Some(mesh.clone()), Some(0))
    );
    assert_eq!(read(&doc, 0.5, &[], None, None), (None, Some(1)));
    assert_eq!(
        read(&doc, 0.5, &normal, None, None),
        (Some(mesh.clone()), Some(1))
    );
    assert_ne!(
        read(&doc, 0.5, &normal, Some(alt), None).0,
        Some(mesh.clone())
    );
    let mut channels = RigPoseChannels::default();
    channels.sequences.insert(mesh.clone(), 0);
    assert_eq!(read(&doc, 0.5, &normal, None, Some(&channels)).1, Some(0));
    let with_slider = slider(&doc, &id)?;
    let input = channels.constraints.entry(SLIDER.into()).or_default();
    input.insert(ConstraintChannel::Time, 0.5);
    input.insert(ConstraintChannel::Mix, 0.01);
    assert_eq!(
        read(&with_slider, 0.5, &normal, None, Some(&channels)).1,
        Some(1)
    );
    assert_eq!(
        read(&with_slider, 0.5, &[], None, Some(&channels)).1,
        Some(0)
    );
    assert_eq!(
        map_discrete(original, &[&id, &id]).err().unwrap().code,
        "BINDING_CONFLICT"
    );
    let snap = Snapshot::new(doc.clone(), session.snapshot().resources().clone())?;
    let saved = super::support::roundtrip(&snap);
    let model = saved.compile_playback()?;
    let mut actor = model.instance();
    for (x, visible) in [(0.499, true), (0.5, false), (0.25, true), (0.5, false)] {
        actor.set_parameter(PHASE, Some(x))?;
        assert_eq!(actor.sample(0.)?.draws().any(|d| d.id == mesh), visible);
    }
    actor.set_attachment(&slot.id, normal[0].placeholder_id)?;
    let image = |frame: usize| &doc.mesh_sequence(&mesh).unwrap().frames[frame];
    let frame = actor.sample(0.)?;
    let draw = frame.draws().find(|d| d.id == mesh).unwrap();
    assert_eq!(draw.uvs, image(1).uvs.as_slice());
    assert_eq!(draw.texture_id, image(1).asset);
    actor.set_skins(&[model.skin(alt)?])?;
    assert!(!actor.sample(0.)?.draws().any(|d| d.id == mesh));
    actor.setup_skins();
    actor.select(model.motion(&id)?)?;
    assert_eq!(
        actor
            .sample(0.25)?
            .draws()
            .find(|d| d.id == mesh)
            .unwrap()
            .uvs,
        image(0).uvs.as_slice()
    );
    actor.clear_overrides();
    assert!(actor.sample(0.25)?.draws().any(|d| d.id == mesh));
    actor.set_parameter(PHASE, Some(0.5))?;
    assert!(!actor.sample(0.25)?.draws().any(|d| d.id == mesh));
    assert_eq!(
        read(saved.document(), 0.5, &[], None, None),
        (None, Some(1))
    );
    assert!(doc
        .function_sources(&mesh)?
        .iter()
        .any(|s| s.kind == SourceKind::Sequence));
    Ok(())
}

#[test]
fn blink_holds_are_sparse_and_motion_only_overrides_after_its_first_key() -> Result<(), Status> {
    let (mut session, id, mesh) = session();
    let original = session.snapshot().document();
    let overlay = original.skeletal_motion_by_name("hide").unwrap().id.clone();
    let mut table = reorder(&[0, 1]);
    table.setup = Some(2);
    table.frames.push(MeshSequenceFrame::Image {
        asset: original.mesh_sequence(&mesh).unwrap().frames[0]
            .asset
            .clone(),
        uvs: None,
        positions: None,
    });
    let mut blink = original.motion(&id).unwrap().clone();
    let keys = &mut std::sync::Arc::make_mut(&mut blink.skeletal.as_mut().unwrap().channels)
        .sequences
        .get_mut(&mesh)
        .unwrap()
        .keys;
    for (k, (time, index)) in keys.iter_mut().zip([(0., 0), (0.25, 1), (0.75, 2)]) {
        k.time = time;
        k.index = index;
        k.mode = SequenceMode::Hold;
        k.delay = 0.;
    }
    session.edit("create blink", |c| {
        c.edit_mesh_sequence(&mesh, table)?;
        c.replace_motion(blink)?;
        c.edit_motion_curve(&overlay, write(&mesh, 0.4, 0))
    })?;
    let doc = map_discrete(session.snapshot().document(), &[&id])?;
    let mut eval = zipzi_core::FrameEvaluator::default();
    let mut frame = zipzi_core::DrawableFrame::default();
    let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
    let mut sample = |x: f32, motion: RigPoseInput| {
        let status = eval.evaluate_rig_with_pose(
            &doc,
            &[(PHASE.into(), x)].into(),
            motion,
            &mut frame,
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        pose.sequences[&mesh]
    };
    for (x, expected) in [
        (0., 0),
        (0.249, 0),
        (0.25, 1),
        (0.749, 1),
        (0.75, 2),
        (1., 2),
        (0.5, 1),
    ] {
        assert_eq!(sample(x, Default::default()), expected);
    }
    let clip = SkeletalClip::bind_motion(&doc, &overlay)?;
    assert_eq!(sample(0.5, clip.sample(0.399)?.pose(None)), 1);
    assert_eq!(sample(0.5, clip.sample(0.4)?.pose(None)), 0);
    assert_eq!(sample(0.5, Default::default()), 1);
    Ok(())
}

#[test]
fn one_call_writes_two_discrete_properties_and_disconnects_independently() -> Result<(), Status> {
    let (mut session, seq, mesh) = session();
    let slot = session
        .snapshot()
        .document()
        .slot_member(&mesh)
        .unwrap()
        .0
        .id
        .clone();
    session.edit("add switch", |c| {
        c.edit_motion_curve(
            &seq,
            MotionCurveEdit::WriteSlotAttachment {
                slot: slot.clone(),
                placeholder_id: None,
                time: 0.5,
                key_id: None,
                track_id: None,
            },
        )
    })?;
    let model = map_discrete(session.snapshot().document(), &[&seq])?;
    let app = model
        .function_applications(CHARACTER_INSTANCE)
        .find(|a| {
            matches!(
                a.target.selection(),
                Some(zipzi_core::function::StepTarget::Attachment { .. })
            )
        })
        .unwrap()
        .id
        .clone();
    let mut s = AuthoringSession::new(Snapshot::new(
        model,
        session.snapshot().resources().clone(),
    )?);
    let observe = |s: &AuthoringSession, clear: bool| {
        let doc = s.snapshot().document();
        let mut preview = zipzi_animation::MotionPreview::new(doc);
        preview.set_base_parameter(PHASE, 0.5).unwrap();
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let (traced, trace) = preview
            .observe_with_trace(0., &mesh, |_, _| true, Some(&mut pose), None)
            .unwrap();
        let untraced = preview.evaluate_drawables().unwrap();
        assert_eq!(traced.slot_members, untraced.slot_members);
        let i = doc
            .rig()
            .unwrap()
            .slots
            .iter()
            .position(|a| a.id == slot)
            .unwrap();
        assert_eq!(pose.slot_placeholders[i].is_none(), clear);
        assert_eq!(pose.sequences[&mesh], 1);
        assert_eq!(pose.slot_members[i].is_none(), clear);
        assert!(trace.discrete.values().any(|d| matches!(
            d.value,
            DiscreteValue::Sequence { frame: 1 }
        ) && matches!(
            d.position,
            zipzi_core::skeleton::DiscretePosition::Time { key_time: 0.5, .. }
        )));
        let trace = preview.seek_with_trace(0., &slot, |_, _| true).unwrap();
        assert_eq!(
            trace.discrete.values().any(|d| matches!(
                d.value,
                DiscreteValue::Attachment {
                    placeholder_id: None
                }
            )),
            clear
        );
        assert!(doc
            .function_calls(CHARACTER_INSTANCE)
            .any(|call| call.id == "blink0"));
    };
    observe(&s, true);
    s.edit("disconnect slot", |c| {
        c.edit_function(FunctionEdit::RemoveDiscrete { id: app })
    })?;
    observe(&s, false);
    s.undo(s.version())?;
    observe(&s, true);
    Ok(())
}

#[test]
fn ordinary_mesh_sequence_without_rig_survives_edit_preview_and_two_saves() -> Result<(), Status> {
    use super::id;
    use zipzi_core::{
        document::{MotionContainer, MotionEdit},
        Vec2,
    };
    let mut session = super::session();
    let store = ResourceStore::default();
    super::image(&mut session, &store, [255, 0, 0, 255]);
    let mesh = id(3);
    let motion = id(10);
    let full = session.snapshot().document().mesh(&mesh).unwrap().clone();
    let moved: Vec<_> = full
        .base_positions
        .iter()
        .map(|v| Vec2::new(v.x + 3., v.y - 1.))
        .collect();
    let alternate: Vec<_> = full.uvs.iter().map(|v| Vec2::new(v.x * 0.5, v.y)).collect();
    session.edit("Sprite", |c| {
        c.create_empty_asset(id(5), "Blue".into())?;
        c.replace_image(
            &id(5),
            store.prepare_rgba(1, 1, std::sync::Arc::from([0, 0, 255, 255]))?,
        )?;
        c.edit_mesh_sequence(
            &mesh,
            MeshSequenceEdit {
                frames: vec![
                    MeshSequenceFrame::Image {
                        asset: id(4),
                        uvs: None,
                        positions: None,
                    },
                    MeshSequenceFrame::Image {
                        asset: id(5),
                        uvs: Some(alternate.clone()),
                        positions: Some(moved.clone()),
                    },
                ],
                setup: Some(1),
                redirects: vec![],
            },
        )?;
        c.edit_motion(MotionEdit::Create {
            id: motion.clone(),
            name: "Blink".into(),
            registration_id: id(11),
            destination: MotionContainer::Root,
        })?;
        c.edit_motion(MotionEdit::Create {
            id: id(12),
            name: "Empty".into(),
            registration_id: id(13),
            destination: MotionContainer::Root,
        })?;
        c.edit_motion_curves(
            &motion,
            vec![
                write(&mesh, 0., 0),
                write(&mesh, 0.5, 1),
                write(&mesh, 1., 0),
            ],
        )
    })?;
    let original = session.snapshot().clone();
    let doc = original.document();
    assert!(doc.rig().is_none());
    assert!(zipzi_core::cubism::model_blockers(doc)
        .iter()
        .any(|issue| issue.object == mesh && issue.code == "MESH_SEQUENCE_NOT_REPRESENTABLE"));
    // Pasting the Mesh alone shares the images. A selected image is cloned
    // and only that frame is redirected to the new asset.
    for selected in [vec![mesh.clone()], vec![mesh.clone(), id(5)]] {
        let clipboard = doc.capture_objects(&selected)?;
        let mut b = doc.builder();
        let outcome =
            b.paste_objects(&clipboard, &Default::default(), &Default::default(), "Copy")?;
        let copy = b.freeze()?.state;
        let duplicate = copy.mesh_sequence(&outcome.copied_ids[&mesh]).unwrap();
        let mut expected = doc.mesh_sequence(&mesh).unwrap().clone();
        if selected.len() > 1 {
            expected.frames[1].asset = outcome.copied_ids[&id(5)].clone();
        }
        assert_eq!(duplicate, &expected);
    }
    let mut preview = zipzi_animation::MotionEditingPreview::for_clip(doc, &motion, None)?;
    for (t, n) in [(0., 0), (0.5, 1), (0.25, 0)] {
        preview.sample_elapsed(&motion, t).unwrap();
        let (frame, pose) = preview.evaluate_drawables_with_pose().unwrap();
        assert_eq!(pose.sequences[&mesh], n);
        let d = &frame.drawables[0];
        assert_eq!(d.texture_asset_id, id(4 + n as u32));
        assert_eq!(d.uvs.as_ref(), if n == 1 { &alternate } else { &full.uvs });
        assert_eq!(
            &d.positions,
            if n == 1 { &moved } else { &full.base_positions }
        );
    }
    let mut frame = zipzi_core::DrawableFrame::default();
    let mut eval = zipzi_core::FrameEvaluator::default();
    eval.evaluate(doc, &Default::default(), &mut frame)
        .into_result()?;
    assert_eq!(frame.drawables[0].positions, moved);
    let mut current = Snapshot::new(map_discrete(doc, &[&motion])?, original.resources().clone())?;
    for _ in 0..2 {
        current = super::support::roundtrip(&current);
        let doc = current.document();
        assert!(doc.rig().is_none());
        assert_eq!(
            doc.mesh_sequence(&mesh),
            original.document().mesh_sequence(&mesh)
        );
        // Before the empty clip writes anything the Character selects frame 0,
        // even though the Mesh setup is frame 1.
        let deform =
            zipzi_animation::MeshDeformPose::sample(doc, doc.motion(&id(12)).unwrap(), &mesh, 0.)?;
        assert_eq!(
            deform.get(full.vertex_ids[0], None).unwrap().base,
            full.base_positions[0]
        );
        for (x, asset) in [(0., 4), (0.5, 5), (0.25, 4)] {
            eval.evaluate(doc, &[(PHASE.into(), x)].into(), &mut frame)
                .into_result()?;
            assert_eq!(frame.drawables[0].texture_asset_id, id(asset));
        }
    }
    assert!(session
        .edit("Remove live page", |c| c.delete_asset(&id(5), None))
        .is_err());
    session.edit("Replace page", |c| {
        c.delete_asset(&id(5), Some(id(4).into()))
    })?;
    assert_eq!(
        session
            .snapshot()
            .document()
            .mesh_sequence(&mesh)
            .unwrap()
            .frames[1]
            .asset,
        id(4)
    );
    Ok(())
}

#[test]
fn eight_frames_at_twelve_fps_match_with_and_without_slot_and_after_transfer() -> Result<(), Status>
{
    use super::id;
    use zipzi_core::document::{MotionContainer, MotionEdit};
    let store = ResourceStore::default();
    let mut bare = super::session();
    super::image(&mut bare, &store, [250, 0, 0, 255]);
    let (slotted, _, sprite) = session();
    let clip = id(80);
    for (mut s, mesh) in [(bare, id(3)), (slotted, sprite)] {
        let doc = s.snapshot().document();
        let slot = doc
            .slot_for_mesh(&mesh)
            .map(|s| (s.id.clone(), s.bone_id.clone()));
        let mut edit = reorder(if slot.is_some() { &[0, 1] } else { &[] });
        edit.setup = Some(0);
        s.edit("Loop", |c| {
            for n in edit.frames.len()..8 {
                let asset = id(100 + n as u32);
                c.create_empty_asset(asset.clone(), format!("flame{n}"))?;
                c.replace_image(
                    &asset,
                    store.prepare_rgba(1, 1, std::sync::Arc::from([n as u8, 0, 0, 255]))?,
                )?;
                edit.frames.push(MeshSequenceFrame::Image {
                    asset,
                    uvs: None,
                    positions: None,
                });
            }
            c.edit_mesh_sequence(&mesh, edit)?;
            c.edit_motion(MotionEdit::Create {
                id: clip.clone(),
                name: "Flame".into(),
                registration_id: id(81),
                destination: MotionContainer::Root,
            })?;
            let mut key = write(&mesh, 0., 0);
            if let MotionCurveEdit::WriteSequenceKey { key, .. } = &mut key {
                key.mode = SequenceMode::Loop;
                key.delay = 1. / 12.;
            }
            c.edit_motion_curves(&clip, vec![key, write(&mesh, 1., 0)])
        })?;
        let original = s.snapshot().clone();
        let table = original.document().mesh_sequence(&mesh).unwrap();
        let track = |d: &DocumentState| {
            d.motion(&clip)
                .unwrap()
                .skeletal
                .as_ref()
                .unwrap()
                .channels
                .sequences[&mesh]
                .clone()
        };
        let check = |d: &DocumentState| {
            assert_eq!(track(d), track(original.document()));
            assert_eq!(d.mesh_sequence(&mesh), Some(table));
            let mut preview =
                zipzi_animation::MotionEditingPreview::for_clip(d, &clip, None).unwrap();
            for (n, i) in [(0, 0), (1, 1), (7, 7), (8, 0), (7, 7), (7, 7), (0, 0)] {
                preview.sample_elapsed(&clip, n as f32 / 12.).unwrap();
                let (frame, pose) = preview.evaluate_drawables_with_pose().unwrap();
                let draw = frame.drawables.iter().find(|d| d.id == mesh).unwrap();
                assert_eq!(pose.sequences[&mesh], i);
                assert_eq!(draw.texture_asset_id, table.frames[i].asset);
                assert_eq!(
                    d.asset_order()[draw.texture_slot as usize],
                    draw.texture_asset_id
                );
                assert_eq!(draw.uvs.as_ref(), &table.frames[i].uvs);
            }
        };
        check(original.document());
        if let Some((slot, bone)) = slot {
            for target in [&bone, &slot] {
                s.edit("Move", |c| {
                    c.set_mesh_attachment(&mesh, target, Default::default())
                })?;
                let copy = super::support::roundtrip(s.snapshot());
                assert_eq!(
                    copy.document().slot_member(&mesh).is_some(),
                    target == &slot
                );
                check(copy.document());
            }
        }
    }
    Ok(())
}

#[test]
fn parameter_steps_are_sparse_and_motion_priority_edits_preserve_peers() -> Result<(), Status> {
    use StepTarget as T;
    use StepValue as V;
    let (mut session, clip, mesh) = session();
    let original = session.snapshot().document();
    let slot = original.slot_member(&mesh).unwrap().0.clone();
    let index = original
        .slot_order()
        .iter()
        .position(|s| *s == slot.id)
        .unwrap();
    let peer = original
        .slot_order()
        .iter()
        .find(|s| **s != slot.id)
        .unwrap()
        .clone();
    let key = |id: &str, coordinate, property, value| FunctionEdit::SetStep {
        id: id.into(),
        axis: PHASE.into(),
        coordinate,
        property,
        value,
    };
    let attachment = T::Attachment {
        slot: slot.id.clone(),
    };
    let sequence = T::Sequence { mesh: mesh.clone() };
    let order = T::SlotOrder {
        slot: slot.id.clone(),
    };
    session.edit("Add parameter", |c| {
        c.create_parameter(zipzi_core::Parameter {
            id: PHASE.into(),
            name: "Pose".into(),
            minimum: -1.,
            maximum: 1.,
            ..Default::default()
        })
    })?;
    session.edit("Author sparse keys", |c| {
        c.edit_function_batch(vec![
            key(
                "hide",
                -0.5,
                attachment.clone(),
                V::Attachment {
                    placeholder_id: None,
                },
            ),
            key(
                "hide",
                0.5,
                attachment.clone(),
                V::Attachment {
                    placeholder_id: Some(slot.placeholders[0].id.clone()),
                },
            ),
            key("phase", 0., sequence.clone(), V::Sequence { frame: 1 }),
            key("priority", 0., order.clone(), V::Order { value: 9 }),
        ])
    })?;
    for edit in [
        key(
            "invalid",
            0.,
            attachment.clone(),
            V::Attachment {
                placeholder_id: None,
            },
        ),
        key(
            "hide",
            0.,
            attachment,
            V::Attachment {
                placeholder_id: Some("missing".into()),
            },
        ),
        key("phase", 0., sequence, V::Sequence { frame: 999 }),
        key(
            "member",
            0.,
            T::MeshOrder { mesh: mesh.clone() },
            V::Order { value: 2 },
        ),
    ] {
        assert!(session.edit("reject", |c| c.edit_function(edit)).is_err());
    }
    let write = |member: &str, time, value| MotionCurveEdit::WriteDrawOrder {
        member: member.into(),
        time,
        value,
    };
    session.edit("Layer order", |c| {
        c.edit_motion_curve(&clip, write(&peer, 0., Some(-5)))?;
        c.edit_motion_curve(&clip, write(&slot.id, 0., Some(3)))?;
        c.edit_motion_curve(&clip, write(&slot.id, 0.25, Some(7)))?;
        Ok(())
    })?;
    let read = |doc: &DocumentState, x: f32| {
        let mut frame = zipzi_core::DrawableFrame::default();
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            doc,
            &[(PHASE.into(), x)].into(),
            RigPoseInput::default(),
            &mut frame,
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        (
            frame.slot_members[index].is_some(),
            pose.sequences.get(&mesh).copied(),
            frame.slot_draw_orders[index],
        )
    };
    let saved = super::support::roundtrip(session.snapshot());
    let doc = saved.document();
    let keys = &doc
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .draw_order
        .keys;
    for k in &keys[..2] {
        assert_eq!(k.values[&peer], -5);
    }
    assert_eq!(keys[1].values[&slot.id], 7);
    let first = keys[0].id.clone();
    assert_eq!(read(doc, -1.).0, true);
    assert_eq!(read(doc, -0.5).0, false);
    assert_eq!(read(doc, 0.), (false, Some(1), 9));
    assert_eq!(read(doc, 0.5), (true, Some(1), 9));
    let model = saved.compile_playback()?;
    let mut actor = model.instance();
    for x in [-1., -0.5, 0., 0.5, -1.] {
        actor.set_parameter(PHASE, Some(x))?;
        let (visible, image, _) = read(doc, x);
        let frame = actor.sample(0.)?;
        let draw = frame.draws().find(|d| d.id == mesh);
        assert_eq!(draw.is_some(), visible, "phase {x}");
        if let Some(draw) = draw {
            let table = doc.mesh_sequence(&mesh).unwrap();
            let expected = &table.frames[image.unwrap_or(table.setup)];
            assert_eq!(draw.uvs, expected.uvs.as_slice());
            assert_eq!(draw.texture_id, expected.asset);
        }
    }
    assert!(doc.check_flat_export(Some(CHARACTER_INSTANCE)).is_err());
    let mut preview = zipzi_animation::MotionPreview::new(doc);
    preview.set_base_parameter(PHASE, 0.5).unwrap();
    let trace = preview.seek_with_trace(0., &slot.id, |_, _| true).unwrap();
    assert!(trace.discrete.values().any(|w| w.application == "hide"
        && matches!(
            w.position,
            DiscretePosition::Parameter {
                coordinate: 0.5,
                key_coordinate: 0.5
            }
        )));
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&clip, 0.5).unwrap();
    let trace = preview.seek_with_trace(0.8, &slot.id, |_, _| true).unwrap();
    assert!(trace
        .discrete
        .values()
        .any(|w| matches!(w.value, DiscreteValue::SlotOrder { value: 7 }) && !w.overridden));
    assert!(trace
        .discrete
        .values()
        .any(|w| w.application == "priority" && w.overridden));
    assert_eq!(
        preview.evaluate_drawables().unwrap().slot_draw_orders[index],
        7
    );
    session.edit("Release one priority", |c| {
        c.edit_motion_curve(&clip, write(&slot.id, 0., None))
    })?;
    let key = &session
        .snapshot()
        .document()
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .draw_order
        .keys[0];
    assert_eq!(key.id, first);
    assert_eq!(key.values[&peer], -5);
    assert!(!key.values.contains_key(&slot.id));
    session.edit("Reorder", |c| c.edit_mesh_sequence(&mesh, reorder(&[1, 0])))?;
    assert_eq!(read(session.snapshot().document(), 0.5).1, Some(0));
    Ok(())
}
