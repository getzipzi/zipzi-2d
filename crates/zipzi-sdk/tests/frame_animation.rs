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
        .find(|m| m.sequence().is_some())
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
            let image = &member.sequence().unwrap().frames[n];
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
    let mut images = doc
        .slot_member(&member)
        .unwrap()
        .1
        .sequence()
        .unwrap()
        .clone();
    images.frames.push(images.frames[1].clone());
    changed.replace_member_sequence(&member, images)?;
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
