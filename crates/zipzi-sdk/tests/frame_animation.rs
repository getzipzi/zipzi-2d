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
    let mut imported_mesh = doc.mesh(&member).unwrap().clone();
    imported_mesh.sequence = Some(images);
    changed.replace_mesh(imported_mesh)?;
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

use zipzi_sdk::{AuthoringSession, MotionCurveEdit, Snapshot};

fn session() -> (AuthoringSession, String, String) {
    imported_session(actor())
}

fn imported_session(
    imported: zipzi_project::ImportedProject,
) -> (AuthoringSession, String, String) {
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

#[test]
fn nested_discrete_writes_override_direct_tracks_only_when_executed() -> Result<(), Status> {
    use zipzi_animation::{MotionEditingPreview, Participation};
    use zipzi_contract::kernel_tasks::{ClipSelection, ClipSelectionItem, ClipSelectionMode};

    // Supply both image tracks through a Spine import. New switches use slots.
    let root =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat/dating");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sequence.json");
    for file in ["tile.png", "sequence.atlas"] {
        std::fs::copy(root.join(file), dir.path().join(file)).unwrap();
    }
    let mut data: serde_json::Value =
        serde_json::from_slice(&std::fs::read(root.join("sequence.json")).unwrap()).unwrap();
    data["animations"]["hide"]["attachments"] = serde_json::json!({
        "default": {"sprite": {"tile": {"sequence": [{"index": 0}]}}}
    });
    std::fs::write(&path, data.to_string()).unwrap();
    let imported = ProjectImporter::default().import_spine(&path).unwrap();
    let (mut session, seq, mesh) = imported_session(imported);
    let doc = session.snapshot().document();
    let parent = doc.skeletal_motion_by_name("hide").unwrap().id.clone();
    let slot = doc.slot_member(&mesh).unwrap().0.id.clone();
    session.edit("overlapping discrete tracks", |c| {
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

// Decode historical Character bindings through the native graph boundary.
// The authoring API must not be used to create these legacy fixtures.
fn restore_graph(
    doc: &DocumentState,
    edit: impl FnOnce(&mut FunctionGraph),
) -> Result<DocumentState, Status> {
    let mut data = doc.function_data()?;
    edit(&mut data.function_graph);
    DocumentState::from_function_data(
        zipzi_core::state::OwnedDocument {
            id: doc.id().into(),
            setup: doc.setup(),
            meshes: doc
                .mesh_order()
                .iter()
                .map(|id| doc.mesh(id).unwrap().clone())
                .collect(),
            assets: doc
                .asset_order()
                .iter()
                .map(|id| doc.asset(id).unwrap().clone())
                .collect(),
            parts: doc
                .part_order()
                .iter()
                .map(|id| doc.part(id).unwrap().clone())
                .collect(),
            skeletal: doc.skeletal_records(),
            motion_groups: doc.motion_groups().clone(),
            motion_roots: doc.motion_roots().clone(),
            hierarchy_order: doc.hierarchy_order().clone(),
            ..Default::default()
        },
        data,
    )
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
    b.edit_function_batch(edits)?;
    restore_graph(&b.freeze()?.state, |graph| {
        for (n, &id) in motions.iter().enumerate() {
            let call = format!("blink{n}");
            let child = graph.instances[id].clone();
            let actor = graph.instances.get_mut(CHARACTER_INSTANCE).unwrap();
            let FunctionDef::Composite(root) = graph.functions.get_mut(&actor.function_id).unwrap()
            else {
                unreachable!()
            };
            root.calls.push(Call {
                id: call.clone(),
                function_id: child.function_id,
                arguments: [(
                    "time".into(),
                    Argument::Output {
                        call_id: "phase".into(),
                        output_id: "value".into(),
                    },
                )]
                .into(),
                weights: None,
            });
            for mut app in child.applications {
                let output = format!("{call}/{}", app.output_id);
                root.outputs.push(Export {
                    id: output.clone(),
                    call_id: call.clone(),
                    output_id: app.output_id,
                });
                app.id = format!("{call}/{}", app.id);
                app.output_id = output;
                actor.applications.push(app);
            }
        }
    })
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
        key("phase", 0., sequence, V::Sequence { frame: 1 }),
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
    assert_eq!(read(doc, 0.), (false, None, 9));
    assert_eq!(read(doc, 0.5), (true, None, 9));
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
    Ok(())
}

#[test]
fn imported_frames_cannot_be_authored_through_whole_record_writes() {
    let (mut session, clip, mesh) = session();
    let snapshot = session.snapshot();
    let doc = snapshot.document();
    let mut image = doc.mesh(&mesh).unwrap().clone();
    let mut motion = doc.motion(&clip).unwrap().clone();
    let version = session.version();
    image.id = uuid::Uuid::new_v4().to_string();
    let error = session
        .edit("Copy frames", |c| c.create_mesh(image))
        .err()
        .unwrap();
    assert_eq!(error.code, "READ_ONLY_SEQUENCE");
    let channels = &mut motion.skeletal.as_mut().unwrap().channels;
    std::sync::Arc::make_mut(channels).sequences.clear();
    let error = session
        .edit("Drop frames", |c| c.replace_motion(motion))
        .err()
        .unwrap();
    assert_eq!(error.code, "READ_ONLY_SEQUENCE");
    assert_eq!(session.version(), version);
}

#[test]
fn imported_sequence_keys_reject_generic_edits() -> Result<(), Status> {
    use zipzi_sdk::{MotionKeyMove, MotionKeyRef, MotionRetimeFixedEnd};
    let (mut session, clip, mesh) = session();
    let doc = session.snapshot().document();
    let track = &doc
        .motion(&clip)
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels
        .sequences[&mesh];
    let keys: Vec<_> = track
        .keys
        .iter()
        .map(|key| MotionKeyRef {
            track_id: track.id.clone(),
            key_id: key.id.clone(),
        })
        .collect();
    for id in [&track.id, &keys[1].key_id] {
        assert!(matches!(
            doc.motion_capabilities(id)?.edit_content,
            zipzi_contract::authoring::CapabilityState::Unsupported {
                code: "READ_ONLY_SEQUENCE"
            }
        ));
    }
    let version = session.version();
    for edit in [
        MotionCurveEdit::MoveKeys(vec![MotionKeyMove {
            key: keys[1].clone(),
            point: zipzi_core::document::MotionPoint {
                time: 0.25,
                value: 0.,
            },
        }]),
        MotionCurveEdit::RetimeSelection {
            keys: keys[..2].to_vec(),
            events: vec![],
            fixed_end: MotionRetimeFixedEnd::Earliest,
            moving_time: 0.25,
        },
        MotionCurveEdit::DeleteKeys(vec![keys[1].clone()]),
        MotionCurveEdit::DeleteKeys(keys),
        MotionCurveEdit::ScaleTime { duration: 2. },
    ] {
        let error = session
            .edit("Edit sequence", |c| c.edit_motion_curve(&clip, edit))
            .err()
            .unwrap();
        assert_eq!(error.code, "READ_ONLY_SEQUENCE");
        assert_eq!(session.version(), version);
    }
    Ok(())
}

#[test]
fn imported_sequence_steps_cannot_be_deleted() -> Result<(), Status> {
    let (session, _, mesh) = session();
    let mut builder = session.snapshot().document().builder();
    builder.create_parameter(zipzi_core::Parameter {
        id: PHASE.into(),
        name: "Phase".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })?;
    // Reproduce a saved Character step track without authoring a new sequence.
    let imported = restore_graph(&builder.freeze()?.state, |graph| {
        let keys = (0..=1)
            .map(|frame| StepKey {
                id: format!("frame-{frame}"),
                coordinate: frame as f32,
                value: StepValue::Sequence { frame },
            })
            .collect();
        graph
            .functions
            .insert("frames".into(), FunctionDef::Steps(StepTrack { keys }));
        let actor = graph.instances.get_mut(CHARACTER_INSTANCE).unwrap();
        let FunctionDef::Composite(root) = graph.functions.get_mut(&actor.function_id).unwrap()
        else {
            unreachable!()
        };
        root.calls.push(Call {
            id: "select".into(),
            function_id: "frames".into(),
            arguments: [(StepTrack::INPUT.into(), Argument::Input(PHASE.into()))].into(),
            weights: None,
        });
        root.outputs.push(Export {
            id: "blink".into(),
            call_id: "select".into(),
            output_id: StepTrack::OUTPUT.into(),
        });
        actor.applications.push(Application {
            id: "blink".into(),
            output_id: "blink".into(),
            target: Target::Property {
                key: PropertyKey::Selection {
                    member: StepTarget::Sequence { mesh },
                },
                contribution: Contribution::Selection,
            },
            weight: None,
        });
    })?;
    let saved = Snapshot::new(imported, session.snapshot().resources().clone())?;
    let mut reopened = AuthoringSession::new(super::support::roundtrip(&saved));
    let version = reopened.version();
    for edit in [
        FunctionEdit::RemoveStep {
            id: "blink".into(),
            key: "frame-1".into(),
        },
        FunctionEdit::RemoveDiscrete { id: "blink".into() },
        FunctionEdit::RemoveCall {
            owner: CHARACTER_INSTANCE.into(),
            call: "select".into(),
        },
    ] {
        let error = reopened
            .edit("Remove sequence", |c| c.edit_function(edit))
            .err()
            .unwrap();
        assert_eq!(error.code, "READ_ONLY_SEQUENCE");
        assert_eq!(reopened.version(), version);
    }
    let error = reopened
        .edit("Rewrite imported frames", |c| {
            c.edit_functions(|graph, _| {
                let Some(FunctionDef::Steps(track)) = graph.functions.get_mut("frames") else {
                    unreachable!()
                };
                track.keys[1].value = StepValue::Sequence { frame: 0 };
                Ok(())
            })
        })
        .err()
        .unwrap();
    assert_eq!(error.code, "READ_ONLY_SEQUENCE");
    assert_eq!(reopened.version(), version);
    Ok(())
}

#[test]
fn imported_sequence_cannot_be_mapped_to_a_new_character_output() {
    let (s, clip, _) = session();
    let doc = s.snapshot().document();
    assert_eq!(
        bind(doc, &clip, CHARACTER_INSTANCE).err().unwrap().code,
        "READ_ONLY_SEQUENCE"
    );
    let hide = &doc.skeletal_motion_by_name("hide").unwrap().id;
    bind(doc, hide, CHARACTER_INSTANCE).unwrap();
}
