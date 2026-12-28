//! Cross the real Draft/publication and native archive boundaries. The owning
//! motion and its local key identities stay accessible to ordinary track tools.
use super::*;
use zipzi_animation::{skeletal::SkeletalClip, MotionEditingPreview, MotionPreview};
use zipzi_core::{document::*, function::*, skeleton::*};
use zipzi_sdk::Commands;

const IDLE: &str = "440fc326-bb8d-4cb9-a885-becc3f56bca9";
const HAPPY: &str = "30000000-0000-4000-8000-000000000099";
const BLINK: &str = "54000000-0000-4000-8000-000000000003";
const LID: &str = "54000000-0000-4000-8000-000000000022";
fn id(n: u32) -> String {
    format!("54000000-0000-4000-8000-{n:012}")
}
fn source(io: &ProjectIo, name: &str) -> AuthoringSession {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../fixtures/function/calls/{name}-v53.zipzi"));
    let a = io.load(&path, || true).unwrap();
    AuthoringSession::new(Snapshot::new(a.document, a.resources).unwrap())
}

fn bone(c: &mut Commands) -> Result<(), zipzi_sdk::Status> {
    c.create_part(zipzi_core::Part {
        id: id(100),
        name: "Rig".into(),
        runtime_id: "PartRig".into(),
        ..Default::default()
    })?;
    c.create_bone(
        Some(id(100).into()),
        Bone {
            id: LID.into(),
            name: "Lid".into(),
            length: 12.,
            parent_id: None,
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            setup: Default::default(),
            ..Default::default()
        },
    )
}

fn blink(c: &mut Commands) -> Result<(), zipzi_sdk::Status> {
    bone(c)?;
    let model = c.read_document()?;
    for id in [IDLE, HAPPY] {
        let mut parent = model.motion(id).unwrap().clone();
        parent.tracks = Default::default();
        parent.track_order.clear();
        parent.events = Default::default();
        c.replace_motion(parent)?;
    }
    let mut clip = model.motion(HAPPY).unwrap().clone();
    clip.id = BLINK.into();
    clip.name = "Blink".into();
    clip.looping = false;
    clip.duration = 10. / 30.;
    clip.tracks = vec![MotionTrack {
        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
        id: id(4),
        target: MotionTrackTarget::Property {
            key: zipzi_core::function::PropertyKey::Parameter {
                parameter: model.parameter_order()[0].clone(),
            },
        },
        initial: MotionKey {
            id: id(5),
            time: 0.,
            value: 1.,
        },
        segments: Arc::new(vec![MotionSegment::new(
            MotionKey {
                id: id(6),
                time: clip.duration,
                value: 0.,
            },
            MotionCurve::Linear {},
        )]),
        fade_in: None,
        fade_out: None,
        extensions: Default::default(),
    }]
    .into();
    clip.track_order.clear();
    clip.events = vec![MotionEvent {
        id: id(7),
        time: 0.1,
        value: "source only".into(),
        skeletal: None,
        extensions: Default::default(),
    }]
    .into();
    clip.skeletal = Some(SkeletalMotion {
        binding_name: "Blink".into(),
        channels: Arc::new(SkeletalChannels {
            scalars: vec![BoundChannel {
                before_first: zipzi_contract::function::BeforeFirst::Inactive,
                id: id(8),
                initial_key_id: id(9),
                target: LID.into(),
                channel: Channel::Bone(BoneChannel::Rotation),
                curve: NumericCurve {
                    initial: MotionPoint {
                        time: 0.,
                        value: 0.,
                    },
                    segments: Arc::new(vec![LegacyInterval {
                        key_id: id(10),
                        end: MotionPoint {
                            time: clip.duration,
                            value: 18.,
                        },
                        stepped: false,
                        interior: vec![],
                        continuous: false,
                        spine_bezier: None,
                    }
                    .try_into()
                    .unwrap()]),
                },
            }],
            ..Default::default()
        }),
    });
    c.create_motion(clip)
}

fn call(parent: &str) -> FunctionEdit {
    FunctionEdit::AddCall {
        owner: format!("motion/{parent}"),
        id: "blink".into(),
        function: format!("motion/{BLINK}"),
        arguments: vec![FunctionArgument {
            port: "time".into(),
            value: FunctionValue::Input {
                input: "time".into(),
            },
        }],
    }
}
fn pace(parent: &str, frame: u32, to: u32, create: bool) -> FunctionEdit {
    FunctionEdit::ArgumentKey {
        owner: format!("motion/{parent}"),
        call: "blink".into(),
        port: "time".into(),
        axis: "time".into(),
        curve: format!("pace/{parent}"),
        create,
        coordinate: frame as f32 / 30.,
        value: to as f32 / 30.,
    }
}
fn wire(c: &mut Commands) -> Result<(), zipzi_sdk::Status> {
    for (parent, keys) in [
        (
            HAPPY,
            &[(20, 0), (30, 10), (40, 0), (44, 0), (48, 10), (52, 0)][..],
        ),
        (IDLE, &[(0, 0), (20, 10), (40, 0)][..]),
    ] {
        c.edit_function(call(parent))?;
        c.edit_function(FunctionEdit::ApplyPreset {
            owner: format!("motion/{parent}"),
            call: "blink".into(),
            source_instance: Some(BLINK.into()),
            presets: None,
        })?;
        for (i, &(frame, to)) in keys.iter().enumerate() {
            c.edit_function(pace(parent, frame, to, i == 0))?;
        }
    }
    Ok(())
}
fn assert_frame(model: &DocumentState, parent: &str, frame: u32, open: f32, lid: f32) {
    let t = frame as f32 / 30.;
    let eye = &model.parameter_order()[0];
    let sampled = model.sample_motion_calls(parent, t).unwrap();
    assert_eq!(sampled.len(), 2);
    let mut editing = MotionEditingPreview::new(model);
    let pose = editing.sample(Some(parent), t).unwrap();
    assert!((pose.parameters[eye] - open).abs() < 0.0001);
    let clip = SkeletalClip::bind_motion(model, parent).unwrap();
    let actual = clip.sample(t).unwrap().locals[0].rotation;
    assert!(
        (actual - lid).abs() < 0.0001,
        "{parent}/{frame} got {actual}"
    );
    assert_playback(model, parent, t, open);
}

fn assert_playback(model: &DocumentState, parent: &str, t: f32, open: f32) {
    let eye = &model.parameter_order()[0];
    let mut player = MotionPreview::new(model);
    player.set_motion_fades_enabled(false);
    player.schedule_motion(parent, 0.).unwrap();
    let absolute =
        zipzi_animation::canonical_motion_seek_time(model.motion(parent).unwrap(), 0, t).unwrap();
    let pose = player.seek(absolute).unwrap();
    assert!((pose.motion_positions[0].local_time - t).abs() < 0.00001);
    assert!(pose.fired_events.is_empty());
    assert!(
        (pose.parameters[eye] - open).abs() < 0.001,
        "{:?}",
        pose.parameters
    );
}

fn setup(io: &ProjectIo) -> AuthoringSession {
    let mut s = source(io, "cat");
    for build in [blink, wire] {
        let (_, p) = prepared(&s, build).unwrap();
        s.publish(p).unwrap();
    }
    s
}
#[test]
fn two_rates_one_motion_and_one_history_step() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut s = setup(&io);
    let path = dir.path().join("blink.zipzi");
    assert_eq!(s.save_document_version(), CURRENT_DOCUMENT_VERSION);
    s.save_as(&io, &path, None, || true).unwrap();
    if let Some(copy) = std::env::var_os("ZIPZI_TEST_BLINK_COPY") {
        fs::copy(&path, copy).unwrap();
    }
    for _ in 0..2 {
        s = AuthoringSession::open(&io, &path, || true).unwrap().0;
        assert!(!s.upgrade_pending());
        let model = s.snapshot().document();
        assert_frame(model, HAPPY, 30, 0., 18.);
        assert_frame(model, HAPPY, 40, 1., 0.);
        assert_frame(model, HAPPY, 48, 0., 18.);
        assert_frame(model, IDLE, 20, 0., 18.);
        s.save(&io, || true).unwrap();
    }
    let graph = s.snapshot().document().function_data().unwrap();
    let err = zipzi_project::export_motion3(s.snapshot().document(), HAPPY).unwrap_err();
    assert_eq!(err.code, "FUNCTION_EXPORT_UNSUPPORTED");
    assert!(err.message.contains("blink") && err.message.contains(LID));
    let (_, p) = prepared(&s, |c| c.edit_function(pace(HAPPY, 48, 5, false))).unwrap();
    s.publish(p).unwrap();
    let model = s.snapshot().document();
    assert_frame(model, HAPPY, 48, 0.5, 9.);
    assert_frame(model, HAPPY, 30, 0., 18.);
    assert_frame(model, IDLE, 20, 0., 18.);
    s.undo(s.version()).unwrap();
    assert_eq!(s.snapshot().document().function_data().unwrap(), graph);
    let (_, p) = prepared(&s, |c| {
        let mut clip = c.read_document()?.motion(BLINK).unwrap().clone();
        let tracks = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
        Arc::make_mut(&mut tracks.scalars[0].curve.segments)[0]
            .end
            .value = 24.;
        c.replace_motion(clip)
    })
    .unwrap();
    s.publish(p).unwrap();
    s.save(&io, || true).unwrap();
    let loaded = io.load(&path, || true).unwrap();
    for (id, frame) in [(HAPPY, 30), (IDLE, 20), (HAPPY, 48)] {
        assert_frame(&loaded.document, id, frame, 0., 24.);
        let pace = format!("pace/{id}");
        assert_eq!(
            loaded.document.function_definition(&pace),
            graph.function_graph.functions.get(&pace)
        );
    }
}

fn locked(s: &AuthoringSession, owner: &str) -> AuthoringSession {
    let mut b = s.snapshot().document().builder();
    let mut flags = b.editor_state().clone();
    flags.objects.entry(owner.into()).or_default().locked = true;
    b.set_editor_state(flags).unwrap();
    AuthoringSession::new(
        Snapshot::new(b.freeze().unwrap().state, s.snapshot().resources().clone()).unwrap(),
    )
}
#[test]
fn locked_use_protects_shared_source_but_not_another_callers_pace() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut s = locked(&setup(&io), IDLE);
    let result = prepared(&s, |c| {
        let mut clip = c.read_document()?.motion(BLINK).unwrap().clone();
        let tracks = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
        Arc::make_mut(&mut tracks.scalars[0].curve.segments)[0]
            .end
            .value = 24.;
        c.replace_motion(clip)
    });
    assert_eq!(result.err().unwrap().code, "OBJECT_LOCKED");
    assert_frame(s.snapshot().document(), IDLE, 20, 0., 18.);
    let (_, p) = prepared(&s, |c| c.edit_function(pace(HAPPY, 48, 5, false))).unwrap();
    s.publish(p).unwrap();
    assert_frame(s.snapshot().document(), HAPPY, 48, 0.5, 9.);
    assert!(prepared(&s, |c| c.edit_function(pace(HAPPY, 48, 6, true))).is_err());
    let path = dir.path().join("locked.zipzi");
    s.save_as(&io, &path, None, || true).unwrap();
    assert_frame(
        &io.load(&path, || true).unwrap().document,
        IDLE,
        20,
        0.,
        18.,
    );
}

#[test]
fn negative_angle_axis_has_independent_curves_and_no_clock() {
    use zipzi_core::evaluation::sample_bone_base;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut s = source(&io, "face");
    let right = id(103);
    let angle = s.snapshot().document().parameter_order()[0].clone();
    let (_, p) = prepared(&s, |c| {
        bone(c)?;
        c.create_bone(
            Some(id(100).into()),
            Bone {
                id: right.clone(),
                name: "Other".into(),
                length: 12.,
                parent_id: None,
                surface_anchor: None,
                motion_space: None,
                inherit: Inherit::Normal,
                setup: Default::default(),
                ..Default::default()
            },
        )?;
        c.edit_function(FunctionEdit::Create {
            id: "turn".into(),
            name: "Turn".into(),
            domain: ControlDomain {
                minimum: -30.,
                maximum: 30.,
                default_value: 0.,
                decimal_places: 2,
                repeat: false,
            },
            unit: Unit::Degrees,
        })?;
        for (bone, x, y) in [
            (LID, -30., -10.),
            (LID, 0., 0.),
            (LID, 30., 10.),
            (&right, -30., 0.),
            (&right, 10., 20.),
        ] {
            c.edit_function(FunctionEdit::BoneKey {
                channel: zipzi_core::skeleton::BoneChannel::Rotation,
                owner: "turn".into(),
                bone: bone.into(),
                coordinate: x,
                value: y,
            })?;
        }
        c.edit_function(FunctionEdit::AddCall {
            owner: CHARACTER_INSTANCE.into(),
            id: "ear".into(),
            function: "turn".into(),
            arguments: vec![FunctionArgument {
                port: "x".into(),
                value: FunctionValue::Constant {
                    unit: Unit::Degrees,
                    value: 0.,
                },
            }],
        })?;
        c.edit_function(FunctionEdit::ApplyPreset {
            owner: CHARACTER_INSTANCE.into(),
            call: "ear".into(),
            source_instance: None,
            presets: None,
        })?;
        for x in [-30., 30.] {
            c.edit_function(FunctionEdit::ArgumentKey {
                owner: CHARACTER_INSTANCE.into(),
                call: "ear".into(),
                port: "x".into(),
                axis: angle.clone(),
                curve: "degrees".into(),
                coordinate: x,
                value: x,
                create: x < 0.,
            })?;
        }
        Ok(())
    })
    .unwrap();
    s.publish(p).unwrap();
    let old = s.snapshot().document();
    let mut preview = MotionPreview::new(old);
    let trace = preview.seek_with_trace(0., &right, |_, _| true).unwrap();
    let i = trace
        .sources
        .iter()
        .position(|s| s.kind == SourceKind::Bone)
        .unwrap();
    assert_eq!(
        trace.participation[i],
        zipzi_animation::Participation::Applied
    );
    let write = trace.contributions.iter().find(|c| c.source == i).unwrap();
    assert_eq!(write.before, Some(0.));
    assert_eq!(write.after, write.value);
    let locals = sample_bone_base(old, |_| Some(-10.)).unwrap();
    assert!((locals[0].rotation + 10. / 3.).abs() < 0.0001);
    assert_eq!(locals[1].rotation, 10.);
    let Some(FunctionDef::Composite(def)) = old.function_definition("turn") else {
        panic!()
    };
    let left = &def.calls[0].function_id;
    let source = &def.calls[1].function_id;
    let Some(FunctionDef::Curve(body)) = old.function_definition(source) else {
        panic!()
    };
    let key = body.segments[0].end.id.clone();
    let (_, p) = prepared(&s, |c| {
        c.edit_function(FunctionEdit::MoveKey {
            definition: source.clone(),
            key,
            coordinate: 20.,
            value: 20.,
        })
    })
    .unwrap();
    let left_id = left.clone();
    let original = old.function_definition(left).unwrap().clone();
    s.publish(p).unwrap();
    let path = dir.path().join("turn.zipzi");
    s.save_as(&io, &path, None, || true).unwrap();
    let doc = io.load(&path, || true).unwrap().document;
    assert_eq!(doc.function_definition(&left_id), Some(&original));
    let locals = sample_bone_base(&doc, |_| Some(-10.)).unwrap();
    assert!((locals[1].rotation - 8.).abs() < 0.0001);
}

#[test]
fn isolated_path_forks_nested_composites_with_one_undo_and_shared_siblings() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = setup(&io);
    let (_, change) = prepared(&session, |c| {
        c.edit_functions(|g, templates| {
            let source = format!("motion/{BLINK}");
            let time = match &g.functions[&source] {
                FunctionDef::Composite(c) => c.inputs[0].clone(),
                _ => unreachable!(),
            };
            let applications = g.instances[BLINK]
                .applications
                .iter()
                .filter(|a| {
                    !matches!(
                        a.target,
                        Target::Timeline {
                            channel: TimelineTarget::Events
                        }
                    )
                })
                .cloned()
                .collect::<Vec<_>>();
            g.functions.insert(
                "middle".into(),
                FunctionDef::Composite(Composite {
                    inputs: vec![time],
                    calls: vec![Call {
                        id: "inner".into(),
                        function_id: source,
                        arguments: std::collections::BTreeMap::from([(
                            "time".into(),
                            "time".into(),
                        )]),
                        weights: None,
                    }],
                    outputs: applications
                        .iter()
                        .map(|a| Export {
                            id: a.output_id.clone(),
                            output_id: a.output_id.clone(),
                            call_id: "inner".into(),
                        })
                        .collect(),
                }),
            );
            templates.insert(
                "middle".into(),
                zipzi_core::state::function_data::FunctionTemplate {
                    output_names: Default::default(),
                    name: "Middle".into(),
                    applications,
                },
            );
            for parent in [IDLE, HAPPY] {
                let FunctionDef::Composite(c) =
                    g.functions.get_mut(&format!("motion/{parent}")).unwrap()
                else {
                    unreachable!()
                };
                c.calls
                    .iter_mut()
                    .find(|c| c.id == "blink")
                    .unwrap()
                    .function_id = "middle".into();
            }
            Ok(())
        })
    })
    .unwrap();
    session.publish(change).unwrap();
    let mut session = locked(&session, IDLE);
    let before = session.snapshot().document().clone();
    let samples = before.sample_motion_calls(HAPPY, 1.).unwrap();
    let scalar = &samples[1].1;
    assert_eq!(scalar.path.len(), 3);
    let write = FunctionEdit::IndependentKey {
        instance: HAPPY.into(),
        path: scalar.path.clone(),
        definition: scalar.definition.clone(),
        key: id(10),
        coordinate: 10. / 30.,
        value: 32.,
    };
    let (_, p) = prepared(&session, |c| c.edit_function(write)).unwrap();
    session.publish(p).unwrap();
    let next = session.snapshot().document();
    assert_frame(next, IDLE, 20, 0., 18.);
    assert_frame(next, HAPPY, 30, 0., 32.);
    let changed = next.sample_motion_calls(HAPPY, 1.).unwrap();
    assert_eq!(changed[0].1.definition, samples[0].1.definition);
    assert_ne!(changed[1].1.definition, scalar.definition);
    let key = FunctionEdit::MoveKey {
        definition: changed[1].1.definition.clone(),
        key: id(10),
        coordinate: 10. / 30.,
        value: 23.,
    };
    let (_, p) = prepared(&session, |c| c.edit_function(key)).unwrap();
    session.publish(p).unwrap();
    assert_frame(session.snapshot().document(), HAPPY, 30, 0., 23.);
    assert_frame(session.snapshot().document(), IDLE, 20, 0., 18.);
    session.undo(session.version()).unwrap();
    let path = dir.path().join("fork.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let reopened = io.load(&path, || true).unwrap().document;
    assert_frame(&reopened, HAPPY, 48, 0., 32.);
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        before.function_data().unwrap()
    );
}

#[test]
fn extracting_eye_shapes_keeps_binding_and_sample_ids_and_accepts_a_constant() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut s = source(&io, "cat");
    let base = s.snapshot().document().clone();
    let eye = base.parameter_order()[0].clone();
    let keys = base
        .binding_order()
        .iter()
        .filter(|id| {
            base.binding(id)
                .is_some_and(|b| b.axes.iter().any(|a| a.parameter_id == eye))
        })
        .take(2)
        .cloned()
        .collect::<Vec<_>>();
    assert_eq!(keys.len(), 2);
    let draw = |model: &DocumentState, x: f32| {
        let mut frame = zipzi_core::DrawableFrame::default();
        let status = zipzi_core::FrameEvaluator::default().evaluate(
            model,
            &zipzi_core::PreviewValues::from([(eye.clone(), x)]),
            &mut frame,
        );
        assert!(status.is_ok(), "{status:?}");
        keys.iter()
            .map(|k| {
                let id = &base.binding(k).unwrap().mesh_id;
                let m = frame.drawables.iter().find(|d| &d.id == id).unwrap();
                (m.positions.clone(), m.opacity)
            })
            .collect::<Vec<_>>()
    };
    let (_, p) = prepared(&s, |c| {
        c.edit_function(FunctionEdit::ExtractShapes {
            definition: "eyes".into(),
            name: "Eyes".into(),
            call: "both".into(),
            bindings: keys.clone(),
        })
    })
    .unwrap();
    s.publish(p).unwrap();
    let projected = s.snapshot().document();
    for id in &keys {
        assert_eq!(projected.mesh_shape(id), base.mesh_shape(id));
    }
    assert_eq!(projected.binding_order(), base.binding_order());
    for x in [0., 0.5, 1.] {
        assert_eq!(draw(projected, x), draw(&base, x))
    }
    s.undo(s.version()).unwrap();
    assert_eq!(
        s.snapshot().document().function_data().unwrap(),
        base.function_data().unwrap()
    );
    s.redo(s.version()).unwrap();
    let (_, p) = prepared(&s, |c| {
        c.edit_function(FunctionEdit::SetArgument {
            owner: CHARACTER_INSTANCE.into(),
            call: "both".into(),
            argument: FunctionArgument {
                port: eye.clone(),
                value: FunctionValue::Constant {
                    unit: Unit::Control,
                    value: 0.5,
                },
            },
        })
    })
    .unwrap();
    s.publish(p).unwrap();
    let path = dir.path().join("eyes.zipzi");
    s.save_as(&io, &path, None, || true).unwrap();
    let next = io.load(&path, || true).unwrap().document;
    assert_ne!(draw(&base, 0.), draw(&base, 1.));
    for x in [0., 0.5, 1.] {
        assert_eq!(draw(&next, x), draw(&base, 0.5))
    }
    assert_eq!(
        next.function_data().unwrap(),
        s.snapshot().document().function_data().unwrap()
    );
    assert_eq!(next.binding_order(), base.binding_order());
}

#[test]
fn duplicate_keeps_calls_and_detaches_only_local_timing() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut s = setup(&io);
    let copy = id(234);
    let (_, p) = prepared(&s, |c| {
        c.edit_motion(MotionEdit::DuplicateClip {
            source: HAPPY.into(),
            id: copy.clone(),
            name: "Another Happy".into(),
            registration_id: id(235),
            destination: MotionContainer::Root,
        })
    })
    .unwrap();
    s.publish(p).unwrap();
    let model = s.snapshot().document();
    assert_frame(model, &copy, 48, 0., 18.);
    let curve = model
        .function_calls(&copy)
        .find(|a| a.id != "blink")
        .unwrap()
        .function_id
        .clone();
    assert_ne!(curve, format!("pace/{HAPPY}"));
    let mut key = pace(&copy, 48, 5, false);
    if let FunctionEdit::ArgumentKey { curve: id, .. } = &mut key {
        *id = curve;
    }
    let (_, p) = prepared(&s, |c| c.edit_function(key)).unwrap();
    s.publish(p).unwrap();
    assert_frame(s.snapshot().document(), &copy, 48, 0.5, 9.);
    assert_frame(s.snapshot().document(), HAPPY, 48, 0., 18.);
    let err = prepared(&s, |c| {
        c.edit_motion(MotionEdit::DeleteClip { clip: BLINK.into() })
    })
    .err()
    .unwrap();
    assert!(
        err.to_string().contains("FUNCTION_IN_USE") || err.to_string().contains(BLINK),
        "{err:?}"
    );
    let (_, p) = prepared(&s, |c| {
        c.edit_motion(MotionEdit::DeleteClip { clip: copy.clone() })
    })
    .unwrap();
    s.publish(p).unwrap();
    let path = dir.path().join("removed.zipzi");
    s.save_as(&io, &path, None, || true).unwrap();
    s = AuthoringSession::open(&io, &path, || true).unwrap().0;
    assert_frame(s.snapshot().document(), HAPPY, 48, 0., 18.);
    assert!(s.snapshot().document().motion(&copy).is_none());
}

#[test]
fn grid_rebind_survives_save() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = source(&io, "face");
    let key = session.snapshot().document().binding_order()[0].clone();
    let (_, change) = prepared(&session, |c| {
        c.edit_function(FunctionEdit::ExtractShapes {
            definition: "face".into(),
            name: "Face".into(),
            call: "face-call".into(),
            bindings: vec![key.clone()],
        })
    })
    .unwrap();
    session.publish(change).unwrap();
    let mut grid = session.snapshot().document().binding(&key).unwrap().clone();
    let [x, y] = grid.axes.as_mut_slice() else {
        panic!("expected two axes")
    };
    std::mem::swap(&mut x.parameter_id, &mut y.parameter_id);
    let mut fixed = session.snapshot().document().builder();
    fixed
        .edit_function(FunctionEdit::SetArgument {
            owner: CHARACTER_INSTANCE.into(),
            call: "face-call".into(),
            argument: FunctionArgument {
                port: grid.axes[0].parameter_id.clone(),
                value: FunctionValue::Constant {
                    unit: Unit::Control,
                    value: 0.,
                },
            },
        })
        .unwrap();
    fixed.replace_binding(grid.clone()).unwrap();
    assert_eq!(
        fixed.freeze().err().unwrap().code,
        "FUNCTION_SOURCE_REQUIRED"
    );

    let (_, change) = prepared(&session, |c| c.replace_binding(grid.clone())).unwrap();
    session.publish(change).unwrap();
    assert_eq!(session.snapshot().document().binding(&key), Some(&grid));
    let path = dir.path().join("saved.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let reopened = io.load(&path, || true).unwrap().document;
    assert_eq!(reopened.binding(&key), Some(&grid));
    assert_eq!(
        reopened.function_data().unwrap(),
        session.snapshot().document().function_data().unwrap()
    );
}

#[test]
fn pace_accepts_extended_parent_time() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = setup(&io(dir.path()));
    let mut clip = session.snapshot().document().motion(HAPPY).unwrap().clone();
    assert_eq!(clip.duration, 2.);
    clip.duration = 3.;
    let (_, change) = prepared(&session, |c| c.replace_motion(clip)).unwrap();
    session.publish(change).unwrap();
    let (_, change) = prepared(&session, |c| c.edit_function(pace(HAPPY, 75, 5, false))).unwrap();
    session.publish(change).unwrap();
    let samples = session
        .snapshot()
        .document()
        .sample_motion_calls(HAPPY, 2.5)
        .unwrap();
    assert_eq!(samples[1].1.scalar(), Some(9.));
}

#[test]
fn independent_rotation_keeps_degrees() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = setup(&io(dir.path()));
    let samples = session
        .snapshot()
        .document()
        .sample_motion_calls(HAPPY, 1.)
        .unwrap();
    let old = &samples[1].1;
    assert!(matches!(
        old.value,
        SampleValue::Scalar {
            unit: Unit::Degrees,
            ..
        }
    ));
    let edit = FunctionEdit::IndependentKey {
        instance: HAPPY.into(),
        path: old.path.clone(),
        definition: old.definition.clone(),
        key: id(10),
        coordinate: 10. / 30.,
        value: 32.,
    };
    let (_, change) = prepared(&session, |c| c.edit_function(edit)).unwrap();
    session.publish(change).unwrap();
    let next = session
        .snapshot()
        .document()
        .sample_motion_calls(HAPPY, 1.)
        .unwrap();
    assert_eq!(
        next[1].1.value,
        SampleValue::Scalar {
            unit: Unit::Degrees,
            value: 32.
        }
    );
}

#[test]
fn rejects_conflicting_writes_to_one_pace_key() {
    let dir = tempfile::tempdir().unwrap();
    let session = setup(&io(dir.path()));
    let curve = format!("pace/{HAPPY}");
    let Some(FunctionDef::Curve(body)) = session.snapshot().document().function_definition(&curve)
    else {
        panic!()
    };
    let by_time = pace(HAPPY, 20, 5, false);
    let by_id = FunctionEdit::MoveKey {
        definition: curve,
        key: body.initial.id.clone(),
        coordinate: 20. / 30.,
        value: 6. / 30.,
    };
    let mut moved = by_id.clone();
    if let FunctionEdit::MoveKey { coordinate, .. } = &mut moved {
        *coordinate = 21. / 30.;
    }
    for edits in [
        vec![by_time.clone(), by_id.clone()],
        vec![by_id.clone(), by_time.clone()],
        vec![by_time.clone(), moved.clone()],
        vec![moved, by_time],
    ] {
        let result = prepared(&session, |c| c.edit_function_batch(edits));
        assert_eq!(
            result.err().map(|e| e.code),
            Some("CONFLICTING_FUNCTION_KEY".into())
        );
    }
    prepared(&session, |c| {
        c.edit_function_batch(vec![by_id, pace(HAPPY, 20, 6, false)])
    })
    .unwrap();
}

#[test]
fn nested_model_effect_matches_source() {
    let dir = tempfile::tempdir().unwrap();
    let session = setup(&io(dir.path()));
    let doc = session.snapshot().document();
    let eye = &doc.parameter_order()[0];
    let param = doc.parameter(eye).unwrap();
    let settings = zipzi_project::model3::import_settings(
        doc,
        &serde_json::json!({
            "Groups":[
                {"Target":"Parameter","Name":"EyeBlink","Ids":[param.runtime_id]},
                {"Target":"Parameter","Name":"LipSync","Ids":[param.runtime_id]}
            ]
        }),
    )
    .unwrap();
    let mut b = doc.builder();
    b.set_model3_settings(settings).unwrap();
    let mut src = doc.motion(BLINK).unwrap().clone();
    let mut effect = src.tracks[0].clone();
    effect.id = id(545);
    effect.target = MotionTrackTarget::Model {
        runtime_id: "EyeBlink".into(),
    };
    effect.initial.value = 0.5;
    effect.initial.id = id(546);
    effect.segments = Default::default();
    let mut lip = effect.clone();
    lip.id = id(547);
    lip.target = MotionTrackTarget::Model {
        runtime_id: "LipSync".into(),
    };
    lip.initial.id = id(548);
    lip.initial.value = 0.25;
    src.tracks = vec![src.tracks[0].clone(), effect, lip].into();
    src.track_order.clear();
    b.replace_motion(src).unwrap();
    let doc = b.freeze().unwrap().state;
    let mut b = doc.builder();
    b.edit_function(FunctionEdit::ApplyPreset {
        source_instance: Some(BLINK.into()),
        presets: None,
        owner: format!("motion/{HAPPY}"),
        call: "blink".into(),
    })
    .unwrap();
    let doc = b.freeze().unwrap().state;
    let mut preview = MotionEditingPreview::new(&doc);
    let direct = preview.sample(Some(BLINK), 0.).unwrap().parameters[eye];
    let called = preview.sample(Some(HAPPY), 20. / 30.).unwrap().parameters[eye];
    assert_eq!(direct, 0.75);
    assert_eq!(called, direct);
    assert_playback(&doc, HAPPY, 20. / 30., direct);
}

fn nested_lid_motion(slider: bool) -> (DocumentState, String) {
    lid_motion(slider, false)
}
fn lid_motion(slider: bool, automatic: bool) -> (DocumentState, String) {
    lid_motion_with_direct_target(slider, automatic, "lid")
}
fn lid_motion_with_direct_target(
    slider: bool,
    automatic: bool,
    direct: &str,
) -> (DocumentState, String) {
    let doc = DocumentState::new(id(999), Default::default()).unwrap();
    let mut b = doc.builder();
    let part = id(898);
    b.create_part(zipzi_core::Part {
        id: part.clone(),
        name: "Rig".into(),
        runtime_id: "Test".into(),
        ..Default::default()
    })
    .unwrap();
    let mut source = serde_json::json!({
        "skeleton":{"spine":"4.3.75-beta"},
        "bones":[{"name":"root"},{"name":"lid","parent":"root"}],
        "animations":{
            "src":{"bones":{"lid":{"translatex":[{"value":10},{"time":1,"value":20}]}}},
            "dst":{"bones":{(direct):{"translatey":[{"value":1},{"time":1,"value":3}]}}}
        }
    });
    if slider {
        source["constraints"] =
            serde_json::json!([{"type":"slider","name":"pose","animation":"dst","time":0,"mix":1}]);
    }
    if automatic {
        source["constraints"][0] = serde_json::json!({"type":"slider","name":"pose","animation":"dst","bone":"root","property":"rotate","local":true,"scale":0.01});
    }
    zipzi_spine::import_animation(&mut b, part.into(), source.to_string(), &Default::default())
        .unwrap();
    let doc = b.freeze().unwrap().state;
    let mut b = doc.builder();
    let dst = &doc.skeletal_motion_by_name("dst").unwrap().id;
    let src = &doc.skeletal_motion_by_name("src").unwrap().id;
    b.edit_function_batch(vec![
        FunctionEdit::AddCall {
            owner: doc.motion_source(dst).unwrap().function_id.clone(),
            id: "nested".into(),
            function: doc.motion_source(src).unwrap().function_id.clone(),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Input {
                    input: "time".into(),
                },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: doc.motion_source(dst).unwrap().function_id.clone(),
            call: "nested".into(),
            source_instance: Some(src.clone()),
            presets: None,
        },
    ])
    .unwrap();
    (b.freeze().unwrap().state, dst.clone())
}

#[test]
fn slider_outputs_block_warp_ancestors_and_dependent_anchor_sources_at_zero_mix() {
    use zipzi_core::SpaceParentId;
    for direct in ["lid", "root"] {
        let (doc, motion) = lid_motion_with_direct_target(true, false, direct);
        let rig = doc.rig().unwrap();
        let root = &rig.bones[0].id;
        let lid = &rig.bones[1].id;
        let mut slider = rig.constraints[0].clone();
        assert!(slider.bones.is_empty());
        let owner = slider.id.clone();
        slider.setup.insert(ConstraintChannel::Mix, 0.);
        let mut b = doc.builder();
        b.replace_skeletal_constraint(slider).unwrap();
        let warp = id(1900);
        b.edit_scene(
            SceneEdit::Create {
                id: warp.clone(),
                name: "Lattice".into(),
                object: SceneCreate::Warp { bounds: None },
                part_id: None,
                parent_id: None,
                before: None,
                deformation_before: None,
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap();
        let driver = id(1901);
        b.create_bone(
            Some(id(898).into()),
            Bone {
                id: driver.clone(),
                name: "Surface".into(),
                ..Default::default()
            },
        )
        .unwrap();
        let doc = b.freeze().unwrap().state;
        // When the direct track targets the root, only the nested call writes the lid.
        let moving = if direct == "lid" { root } else { lid };
        let dest = SpaceParentId::Warp(warp.clone());
        let expected = doc
            .validate_bone_parent_dependencies(moving, &dest)
            .unwrap_err();
        let mut b = doc.builder();
        let err = b
            .reparent_bone(moving, Some(dest), Default::default())
            .unwrap_err();
        assert_eq!(err.code, "BONE_UNDER_WARP", "{err:?}");
        assert_eq!(err.message, expected.message);
        for dependency in [&owner, &motion, lid, moving, &warp] {
            assert!(
                err.message.contains(dependency),
                "{dependency} missing in {err:?}"
            );
        }
        let report = doc
            .analyze_deletion(
                &DeletionRequest {
                    roots: vec![DeletionTarget::RemoveBone(lid.clone())],
                    ..Default::default()
                },
                Default::default(),
                &Default::default(),
            )
            .unwrap();
        assert!(
            report
                .structural_blockers
                .iter()
                .any(|b| b.object_id == motion && b.reason.contains(lid)),
            "{:?}",
            report.structural_blockers
        );
        // In the opposite order the reparent is legal. Installing the
        // constraint later must still fail at document admission.
        let mut b = doc.builder();
        b.remove_skeletal_constraint(&owner, false).unwrap();
        b.edit_scene(
            SceneEdit::Reparent {
                edit: ReparentEdit::keep_local(vec![moving.clone()], warp.clone()),
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap();
        let moved = b.freeze().unwrap().state;
        assert!(!moved.is_solver_bone(lid));
        let mut b = moved.builder();
        b.create_skeletal_constraint(doc.skeletal_constraint(&owner).unwrap().clone())
            .unwrap();
        let admission = b.freeze().err().expect("slider writing a delayed bone");
        assert_eq!(admission.code, "BONE_UNDER_WARP", "{admission:?}");
        for id in [&owner, &motion, lid, moving, &warp] {
            assert!(
                admission.message.contains(id),
                "{id} missing in {admission:?}"
            );
        }

        let source = SpaceParentId::Bone(lid.clone());
        assert!(!doc.surface_anchor_sources(&driver).contains(&source));
        let mut b = doc.builder();
        let mut anchor = doc.bone(&driver).unwrap().clone();
        anchor.surface_anchor = Some(
            SurfaceAnchor {
                source,
                point: [0.; 2],
                orient: false,
            }
            .into(),
        );
        b.replace_bone(anchor, None).unwrap();
        let err = b
            .freeze()
            .err()
            .expect("slider output must be excluded from independent samples");
        assert_eq!(err.code, "DEPENDENT_ANCHOR_SURFACE", "{err:?}");
        assert!(err.message.contains(&driver) && err.message.contains(lid));
    }
}

#[test]
fn spine_rejects_lossy_nested_export() {
    let (doc, dst) = nested_lid_motion(false);
    let issues = zipzi_spine::export::plan_with_admission(
        &doc,
        || true,
        || panic!("must block before encoding"),
    )
    .unwrap()
    .unwrap_err();
    assert!(issues
        .iter()
        .any(|issue| issue.code == "FUNCTION_EXPORT_UNSUPPORTED"
            && issue.clip_id.as_deref() == Some(dst.as_str())
            && issue.message.contains("nested")));
    assert_eq!(
        zipzi_spine::export::build(&doc).unwrap_err().code,
        "SPINE_NOT_REPRESENTABLE"
    );
}

#[test]
fn slider_and_clip_agree_after_adding_direct_track() {
    let (doc, dst) = nested_lid_motion(true);
    let mut b = doc.builder();
    let mut clip = doc.motion(&dst).unwrap().clone();
    let tracks = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
    let mut extra = tracks.scalars[0].clone();
    extra.id = id(1888);
    extra.initial_key_id = id(1889);
    extra.channel = Channel::Bone(BoneChannel::X);
    extra.curve.initial.value = 99.;
    extra.curve.segments = Default::default();
    tracks.scalars.push(extra);
    clip.track_order.clear();
    b.replace_authored_motion(clip).unwrap();
    let doc = b.freeze().unwrap().state;
    let direct = SkeletalClip::bind_motion(&doc, &dst)
        .unwrap()
        .sample(0.)
        .unwrap()
        .locals[1]
        .x;
    // The parent transform is identity and the Slider is non-additive with Mix 1.
    let slider = doc.prepared_rig().unwrap().unwrap().setup_worlds()[1].origin[0];
    assert_eq!(direct, 10.);
    assert_eq!(slider, f64::from(direct));
}

#[test]
fn removing_mapping_releases_parameter() {
    let dir = tempfile::tempdir().unwrap();
    let session = setup(&io(dir.path()));
    let doc = session.snapshot().document();
    let mut b = doc.builder();
    let axis = id(9866);
    b.create_parameter(zipzi_core::Parameter {
        id: axis.clone(),
        name: "Another".into(),
        runtime_id: "ParamNew".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    let lid = doc.function_program().unwrap().instances()[BLINK].applications[1]
        .id
        .clone();
    b.edit_function_batch(vec![
        FunctionEdit::AddCall {
            owner: CHARACTER_INSTANCE.into(),
            id: "blink".into(),
            function: format!("motion/{BLINK}"),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Constant {
                    unit: Unit::Seconds,
                    value: 0.,
                },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: CHARACTER_INSTANCE.into(),
            call: "blink".into(),
            source_instance: Some(BLINK.into()),
            presets: Some(vec![lid.clone()]),
        },
        FunctionEdit::ArgumentKey {
            owner: CHARACTER_INSTANCE.into(),
            call: "blink".into(),
            port: "time".into(),
            axis: axis.clone(),
            curve: "map".into(),
            coordinate: 0.,
            value: 0.,
            create: true,
        },
    ])
    .unwrap();
    let doc = b.freeze().unwrap().state;
    let producer = doc
        .function_calls(CHARACTER_INSTANCE)
        .find(|c| c.function_id == "map")
        .unwrap();
    let mut b = doc.builder();
    b.edit_function_batch(vec![
        FunctionEdit::RemoveCall {
            owner: CHARACTER_INSTANCE.into(),
            call: "blink".into(),
        },
        FunctionEdit::AddCall {
            owner: CHARACTER_INSTANCE.into(),
            id: "shared".into(),
            function: format!("motion/{BLINK}"),
            arguments: vec![FunctionArgument {
                port: "time".into(),
                value: FunctionValue::Output {
                    call: producer.id.clone(),
                    output: "value".into(),
                },
            }],
        },
        FunctionEdit::ApplyPreset {
            owner: CHARACTER_INSTANCE.into(),
            call: "shared".into(),
            source_instance: Some(BLINK.into()),
            presets: Some(vec![lid]),
        },
    ])
    .unwrap();
    let doc = b.freeze().unwrap().state;
    assert!(doc
        .function_calls(CHARACTER_INSTANCE)
        .any(|c| c.function_id == "map"));
    let mut b = doc.builder();
    b.edit_function(FunctionEdit::RemoveCall {
        owner: CHARACTER_INSTANCE.into(),
        call: "shared".into(),
    })
    .unwrap();
    let doc = b.freeze().unwrap().state;
    assert!(doc
        .function_calls(CHARACTER_INSTANCE)
        .all(|c| c.function_id != "map"));
    assert!(doc.function_definition("map").is_some());
    let mut b = doc.builder();
    b.remove_parameter(&axis).unwrap();
    b.freeze().unwrap();
}

#[test]
fn property_driver_retimes_only_the_selected_blink_and_reconnects_the_curve() {
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = setup(&io);
    let owner = format!("motion/{HAPPY}");
    let binding = |model: &DocumentState| {
        model
            .function_program()
            .unwrap()
            .argument_binding(&owner, "blink", "time")
            .unwrap()
    };
    let doc = session.snapshot().document();
    let original = doc.function_data().unwrap();
    let port = binding(doc);
    assert_eq!(port.unit, Unit::Seconds);
    assert!(matches!(port.current, FunctionValue::Output { .. }));
    let edits = port.remap(
        port.current.clone(),
        port.unit,
        [0., 10. / 30.],
        [0., 5. / 30.],
    );
    let (_, change) = prepared(&session, |c| c.edit_function_batch(edits)).unwrap();
    session.publish(change).unwrap();
    let check = |doc: &DocumentState| {
        assert_frame(doc, HAPPY, 48, 0.5, 9.);
        assert_frame(doc, IDLE, 20, 0., 18.);
        assert_eq!(binding(doc).before_mapping.as_ref(), Some(&port.current));
        let graph = doc.function_data().unwrap().function_graph;
        for (id, def) in &original.function_graph.functions {
            if id != &owner {
                assert_eq!(&graph.functions[id], def, "{id}");
            }
        }
    };
    check(session.snapshot().document());
    session.undo(session.version()).unwrap();
    assert_eq!(
        session.snapshot().document().function_data().unwrap(),
        original
    );
    session.redo(session.version()).unwrap();
    let path = dir.path().join("half-speed.zipzi");
    session.save_as(&io, &path, None, || true).unwrap();
    let (mut session, _) = AuthoringSession::open(&io, &path, || true).unwrap();
    let doc = session.snapshot().document();
    check(doc);
    let mapped = binding(doc);
    let reconnect = mapped.connect(mapped.before_mapping.clone().unwrap());
    let (_, change) = prepared(&session, |c| c.edit_function(reconnect)).unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    assert_eq!(binding(doc).current, port.current);
    assert_frame(doc, HAPPY, 48, 0., 18.);
    session.undo(session.version()).unwrap();
    check(session.snapshot().document());
}

fn constraint_curve(
    constraint: &str,
    channel: ConstraintChannel,
    unit: Unit,
    hi: f32,
) -> Vec<FunctionEdit> {
    let call = format!("driver-{constraint}-{channel:?}");
    let key = |x, value| FunctionEdit::ScalarKey {
        owner: CHARACTER_INSTANCE.into(),
        call: call.clone(),
        axis: id(995),
        unit,
        coordinate: x,
        value,
    };
    vec![
        key(0., 0.),
        key(1., hi),
        FunctionEdit::SetConstraintInput {
            constraint: constraint.into(),
            channel,
            source: Some(FunctionOutput {
                call,
                output: "value".into(),
            }),
        },
    ]
}

fn fixed_input(
    constraint: &str,
    channel: ConstraintChannel,
    unit: Unit,
    value: f32,
) -> Vec<FunctionEdit> {
    let call = format!("fixed-{channel:?}");
    vec![
        FunctionEdit::AddScalarOp {
            owner: CHARACTER_INSTANCE.into(),
            id: call.clone(),
            function: call.clone(),
            operation: ScalarOp::Constant { unit, value },
            arguments: vec![],
        },
        FunctionEdit::SetConstraintInput {
            constraint: constraint.into(),
            channel,
            source: Some(FunctionOutput {
                call,
                output: "value".into(),
            }),
        },
    ]
}

#[test]
fn constraint_input_motion_overrides_active_sample_and_records_its_track() {
    let (doc, _) = nested_lid_motion(true);
    let slider = doc.rig().unwrap().constraints[0].id.clone();
    let mut b = doc.builder();
    let mut clip = doc.skeletal_motion_by_name("src").unwrap().clone();
    let motion = clip.id.clone();
    let tracks = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
    let mut extra = tracks.scalars[0].clone();
    extra.id = id(1890);
    extra.initial_key_id = id(1891);
    extra.target = slider.clone();
    extra.channel = Channel::Constraint(ConstraintChannel::Time);
    extra.curve.initial.value = 0.75;
    extra.curve.segments = Default::default();
    tracks.scalars.push(extra);
    clip.track_order.clear();
    b.replace_authored_motion(clip).unwrap();
    b.edit_function_batch(fixed_input(
        &slider,
        ConstraintChannel::Time,
        Unit::Seconds,
        0.5,
    ))
    .unwrap();
    let doc = b.freeze().unwrap().state;
    let mut preview = MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&motion, 0.).unwrap();
    let expected = preview.seek(0.1).unwrap().clone();
    let trace = preview.seek_with_trace(0.1, &slider, |_, _| true).unwrap();
    assert_eq!(&expected, preview.snapshot());
    let decision = &trace.constraint_decisions[0];
    assert_eq!(
        trace.participation[decision.source],
        zipzi_animation::Participation::Overridden
    );
    assert!(!decision.function_read);
    assert_eq!(decision.tracks, [id(1890)]);
    let rig = trace.rig.unwrap();
    let read = &rig.reads[decision.read.unwrap()];
    assert_eq!(
        (read.setup, read.driven, read.track, read.value),
        (0., Some(0.5), Some(0.75), 0.75)
    );
    assert_eq!(rig.sliders[0].sample_time, 0.75);
    assert!(rig.writes.iter().any(|w| w.after == 17.5));
}

#[test]
fn constraint_input_combines_preceding_slider_writes_and_distinguishes_zero_mix() {
    let dir = tempfile::tempdir().unwrap();
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/function/playback/slider-v53.zipzi");
    let loaded = io(dir.path()).load(&path, || true).unwrap();
    let doc = &loaded.document;
    let first = &doc.rig().unwrap().constraints[0];
    let last = &doc.rig().unwrap().constraints[1].id;
    for (mix, status, value) in [
        (1., zipzi_animation::Participation::Overridden, 0.5),
        (0.5, zipzi_animation::Participation::Applied, 0.625),
        (0., zipzi_animation::Participation::ZeroWeight, 0.75),
    ] {
        let mut b = doc.builder();
        let mut slider = first.clone();
        slider.setup.insert(ConstraintChannel::Mix, mix);
        b.replace_skeletal_constraint(slider).unwrap();
        b.edit_function_batch(fixed_input(
            last,
            ConstraintChannel::Time,
            Unit::Seconds,
            0.75,
        ))
        .unwrap();
        let model = b.freeze().unwrap().state;
        let mut preview = MotionPreview::new(&model);
        let trace = preview.seek_with_trace(0., last, |_, _| true).unwrap();
        let decision = &trace.constraint_decisions[0];
        assert_eq!(trace.participation[decision.source], status);
        assert_eq!(decision.replaced_by_slider.is_some(), mix == 1.);
        let rig = trace.rig.unwrap();
        if mix == 0. {
            assert!(decision.read.is_none());
            assert!(rig.sliders.is_empty());
        } else {
            let read = &rig.reads[decision.read.unwrap()];
            assert_eq!(read.value, value);
            assert_eq!(read.position, 1);
            assert_eq!(rig.sliders[1].input, f64::from(value));
            assert!(rig.writes[..read.preceding_writes]
                .iter()
                .any(|w| w.before == Some(0.75) && w.after == value));
        }
    }
}

#[test]
fn constraint_input_constant_is_consumed_without_a_parameter_or_a_pose_change_on_replay() {
    let (doc, _) = nested_lid_motion(true);
    let slider = doc.rig().unwrap().constraints[0].id.clone();
    let address = PropertyAddress::State {
        key: zipzi_core::function::PropertyKey::Constraint {
            constraint: slider.clone(),
            channel: ConstraintChannel::Time,
        },
        application: None,
        blend: None,
    };
    let setup = doc.skeletal_constraint(&slider).unwrap().setup.clone();
    let source = Some(FunctionValue::Constant {
        unit: Unit::Seconds,
        value: 0.4,
    });
    let edits = doc.plan_function_source(&address, source.clone()).unwrap();
    assert!(matches!(
        &edits[..],
        [
            FunctionEdit::AddScalarOp {
                operation: ScalarOp::Constant {
                    unit: Unit::Seconds,
                    ..
                },
                ..
            },
            FunctionEdit::SetConstraintInput { .. }
        ]
    ));
    assert!(doc
        .plan_function_source(
            &address,
            Some(FunctionValue::Constant {
                unit: Unit::Degrees,
                value: 0.4
            })
        )
        .is_err());
    let mut builder = doc.builder();
    builder
        .edit_function(FunctionEdit::SetProperty {
            address: address.clone(),
            source,
        })
        .unwrap();
    let doc = builder.freeze().unwrap().state;
    let slot = doc.property_slot(&address).unwrap();
    assert!(matches!(slot.current, Some(FunctionValue::Output { .. })));
    let mut clear = doc.builder();
    clear
        .edit_function(FunctionEdit::SetProperty {
            address: address.clone(),
            source: None,
        })
        .unwrap();
    let cleared = clear.freeze().unwrap().state;
    assert_eq!(cleared.skeletal_constraint(&slider).unwrap().setup, setup);
    assert_eq!(cleared.property_slot(&address).unwrap().current, None);
    let mut preview = MotionPreview::new(&doc);
    for time in [0., 0.1, 0.1, 0.] {
        let expected = preview.seek(time).unwrap().clone();
        let trace = preview.seek_with_trace(time, &slider, |_, _| true).unwrap();
        assert_eq!(preview.snapshot(), &expected);
        let i = trace
            .sources
            .iter()
            .position(|s| s.owner == CHARACTER_INSTANCE)
            .unwrap();
        assert!(trace.sources[i].inputs.is_empty());
        assert_eq!(
            trace.participation[i],
            zipzi_animation::Participation::Applied
        );
        let sample = trace.contributions.iter().find(|c| c.source == i).unwrap();
        assert_eq!(sample.value, Some(0.4));
        let step = &trace.rig.unwrap().sliders[0];
        assert_eq!(step.input, f64::from(0.4f32));
        assert_eq!(step.sample_time, step.input);
    }
}

#[test]
fn constraint_input_slider_reads_seconds_below_tracks_and_disconnects_without_baking() {
    let (doc, _) = nested_lid_motion(true);
    let slider = doc.rig().unwrap().constraints[0].id.clone();
    let mut b = doc.builder();
    b.create_parameter(zipzi_core::Parameter {
        id: id(995),
        name: "Slider phase".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    let mut s = AuthoringSession::new(
        Snapshot::new(b.freeze().unwrap().state, Default::default()).unwrap(),
    );
    let check = |doc: &DocumentState, x: f32, track: Option<f32>, expected: f64| {
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            function_trace: Some(Default::default()),
            ..Default::default()
        };
        let mut ch = RigPoseChannels::default();
        if let Some(t) = track {
            ch.constraints
                .entry(slider.clone())
                .or_default()
                .insert(ConstraintChannel::Time, t);
        }
        let status = zipzi_core::FrameEvaluator::default().evaluate_rig_with_pose(
            doc,
            &[(id(995), x)].into(),
            RigPoseInput {
                channels: Some(&ch),
                ..Default::default()
            },
            &mut Default::default(),
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        let trace = pose.function_trace.as_ref().unwrap();
        assert_eq!(trace.sliders.len(), 1);
        let read = trace
            .reads
            .iter()
            .find(|r| r.channel == ConstraintChannel::Time)
            .unwrap();
        assert_eq!(read.track, track);
        assert_eq!(read.value, trace.sliders[0].input as f32);
        assert_eq!(read.driven, trace.candidates.first().and_then(|c| c.value));
        assert!(
            (pose.worlds[1].origin[0] - expected).abs() < 1e-5,
            "{:?}",
            pose.worlds[1]
        );
    };
    let apply = |s: &mut AuthoringSession, edits| {
        s.edit("drive constraint", |c| c.edit_function_batch(edits))
    };
    assert!(apply(
        &mut s,
        constraint_curve(&slider, ConstraintChannel::Time, Unit::Weight, 1.)
    )
    .is_err());
    assert!(apply(
        &mut s,
        constraint_curve(&slider, ConstraintChannel::Wind, Unit::Control, 1.)
    )
    .is_err());
    apply(
        &mut s,
        constraint_curve(&slider, ConstraintChannel::Time, Unit::Seconds, 1.),
    )
    .unwrap();
    let restored = crate::support::roundtrip(s.snapshot());
    for doc in [s.snapshot().document(), restored.document()] {
        for x in [0., 0.5, 1., 0.25, 0.5] {
            check(doc, x, None, 10. + 10. * f64::from(x));
            check(doc, x, Some(0.75), 17.5);
        }
    }
    apply(
        &mut s,
        vec![FunctionEdit::SetConstraintInput {
            constraint: slider.clone(),
            channel: ConstraintChannel::Time,
            source: None,
        }],
    )
    .unwrap();
    check(s.snapshot().document(), 0.5, None, 10.);
    s.undo(s.version()).unwrap();
    check(s.snapshot().document(), 0.5, None, 15.);
}

#[test]
fn constraint_input_ik_and_wind_follow_separate_units_and_repeat_after_reset() {
    let (doc, _) = nested_lid_motion(false);
    let mut b = doc.builder();
    let lid = doc.bone_order()[1].clone();
    b.create_bone(
        Some(id(898).into()),
        Bone {
            id: id(996),
            name: "Aim".into(),
            parent_id: None,
            surface_anchor: None,
            motion_space: None,
            inherit: Inherit::Normal,
            length: 1.,
            setup: BoneLocal {
                y: 10.,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    b.create_parameter(zipzi_core::Parameter {
        id: id(995),
        name: "Force".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    for (n, target, kind) in [
        (
            997,
            id(996),
            ConstraintKind::Ik {
                scale_y: ScaleYMode::None,
            },
        ),
        (
            998,
            lid.clone(),
            ConstraintKind::Physics(PhysicsConfig {
                translation: [1., 1.],
                rotate: 0.,
                shear: 0.,
                scale: 0.,
                scale_y: ScaleYMode::None,
                fps: 60.,
                limit: 5000.,
                reference_scale: 100.,
            }),
        ),
    ] {
        b.create_skeletal_constraint(RigConstraint {
            id: id(n),
            name: format!("Solver {n}"),
            target,
            bones: vec![lid.clone()],
            kind,
            setup: Default::default(),
            skin_required: false,
            legacy_spine_42: false,
            globals: vec![],
        })
        .unwrap();
    }
    let doc = b.freeze().unwrap().state;
    let mut b = doc.builder();
    let mut edits = constraint_curve(&id(997), ConstraintChannel::Mix, Unit::Weight, 1.);
    edits.extend(constraint_curve(
        &id(998),
        ConstraintChannel::Wind,
        Unit::Control,
        2.,
    ));
    use ConstraintChannel as C;
    assert!(zipzi_core::function::constraint_input_unit(
        doc.skeletal_constraint(&id(997)).unwrap(),
        C::BendPositive
    )
    .is_none());
    for (ch, v) in [(C::Damping, -0.1), (C::Mass, 0.)] {
        let mut invalid = doc.builder();
        assert!(
            invalid
                .edit_function_batch(fixed_input(&id(998), ch, Unit::Control, v))
                .is_err()
                || invalid.freeze().is_err()
        );
    }
    for (ch, value) in [
        (C::Gravity, 0.5),
        (C::Damping, 0.9),
        (C::Mass, 2.),
        (C::Strength, 110.),
        (C::Inertia, 0.6),
    ] {
        edits.extend(fixed_input(&id(998), ch, Unit::Control, value));
    }
    let mut stretch = constraint_curve(&id(997), C::Stretch, Unit::Weight, 1.);
    stretch.swap(1, 2);
    edits.extend(stretch);
    b.edit_function_batch(edits).unwrap();
    let saved = Snapshot::new(b.freeze().unwrap().state, Default::default()).unwrap();
    let reopened = crate::support::roundtrip(&saved);
    let doc = reopened.document();
    let prepared = doc.prepared_rig().unwrap().unwrap();
    let sample = |x: f32| {
        let inputs = zipzi_core::evaluation::sample_character_inputs(doc, |_| Some(x), None)
            .unwrap()
            .unwrap();
        assert_eq!(inputs.channels[&id(997)][&ConstraintChannel::Mix], x);
        assert_eq!(inputs.channels[&id(998)][&ConstraintChannel::Wind], 2. * x);
        assert_eq!(
            inputs.channels[&id(997)][&C::Stretch],
            if x == 1. { 1. } else { 0. }
        );
        let pose = RigPoseInput {
            character_inputs: Some(&inputs),
            ..Default::default()
        };
        let solved = prepared.pose_worlds(pose).unwrap();
        let angle = solved[1].x_axis[1].atan2(solved[1].x_axis[0]).to_degrees();
        assert!((angle - 90. * f64::from(x)).abs() < 1e-4, "{angle}");
        let mut history = SkeletalPhysics::default();
        let mut channels = RigPoseChannels::default();
        for tick in 0..=12 {
            channels.physics = prepared
                .advance_physics(pose, f64::from(tick) / 60., &mut history)
                .unwrap();
        }
        let draw = || {
            prepared
                .pose_worlds(RigPoseInput {
                    channels: Some(&channels),
                    ..pose
                })
                .unwrap()[1]
                .origin
        };
        let result = draw();
        assert_eq!(draw(), result);
        result
    };
    let mut observed = MotionPreview::new(doc);
    let mut ordinary = MotionPreview::new(doc);
    observed.set_physics_enabled(true);
    ordinary.set_physics_enabled(true);
    for time in [0., 0.1, 0.2, 0.1, 0.] {
        let trace = observed
            .seek_with_trace(time, &id(998), |_, _| true)
            .unwrap();
        assert_eq!(ordinary.seek(time).unwrap(), observed.snapshot());
        let pose = |preview: &MotionPreview| {
            let mut capture = zipzi_core::evaluation::EvaluatedRigPose::default();
            preview.evaluate_drawables_with_pose(&mut capture).unwrap();
            capture.worlds
        };
        assert_eq!(pose(&ordinary), pose(&observed));
        let springs = |preview: &MotionPreview| {
            preview
                .function_states()
                .into_iter()
                .map(|s| (s.steps, s.integrations, s.last_substeps, s.spring))
                .collect::<Vec<_>>()
        };
        assert_eq!(springs(&ordinary), springs(&observed));
        let decision = trace
            .constraint_decisions
            .iter()
            .find(|d| trace.sources[d.source].target.as_deref() == Some(&id(998)))
            .unwrap();
        assert!(decision.simulation);
        if time > 0. {
            for ch in [C::Gravity, C::Mass, C::Damping, C::Inertia, C::Strength] {
                let read = trace
                    .simulation
                    .as_ref()
                    .unwrap()
                    .reads
                    .iter()
                    .find(|r| r.channel == ch)
                    .unwrap();
                assert_eq!(read.driven, Some(read.value));
                assert!(read.substeps.is_some());
            }
            let read = &trace.simulation.as_ref().unwrap().reads[decision.read.unwrap()];
            assert_eq!(read.channel, ConstraintChannel::Wind);
            assert_eq!(read.value, read.driven.unwrap());
            assert_eq!(read.consumed, read.substeps.unwrap() > 0);
        } else {
            assert_eq!(
                trace.participation[decision.source],
                zipzi_animation::Participation::NoStep
            );
        }
    }
    let calm = sample(0.);
    let windy = sample(1.);
    assert_ne!(calm, windy);
    sample(0.5);
    assert_eq!(windy, sample(1.));
    assert_eq!(calm, sample(0.));
}

#[test]
fn automatic_slider_owns_its_time_even_when_the_source_is_a_valid_constant() {
    let (doc, _) = lid_motion(true, true);
    let constraint = doc.rig().unwrap().constraints[0].id.clone();
    let address = PropertyAddress::State {
        key: zipzi_core::function::PropertyKey::Constraint {
            constraint,
            channel: ConstraintChannel::Time,
        },
        application: None,
        blend: None,
    };
    let source = Some(FunctionValue::Constant {
        unit: Unit::Seconds,
        value: 0.4,
    });
    assert_eq!(
        doc.function_connections(&address, 0, 8).unwrap_err().code,
        "UNSUPPORTED_CONSTRAINT_INPUT"
    );
    assert!(doc.plan_function_source(&address, source.clone()).is_err());
    assert!(doc
        .builder()
        .edit_function(FunctionEdit::SetProperty { address, source })
        .is_err());
}

#[test]
fn bone_track_trace_reports_the_pose_after_motion_fading() {
    use zipzi_animation::Participation;
    use zipzi_core::evaluation::EvaluatedRigPose;
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut session = source(&io, "blink");
    let (_, change) = prepared(&session, |c| {
        let mut clip = c.read_document()?.motion(BLINK).unwrap().clone();
        clip.fade_in = Some(0.5);
        c.replace_motion(clip)
    })
    .unwrap();
    session.publish(change).unwrap();
    let doc = session.snapshot().document();
    let index = doc
        .rig()
        .unwrap()
        .bones
        .iter()
        .position(|b| b.id == LID)
        .unwrap();
    for fading in [false, true] {
        let mut preview = MotionPreview::new(doc);
        preview.set_motion_fades_enabled(fading);
        preview.schedule_motion(BLINK, 0.).unwrap();
        let mut pose = EvaluatedRigPose::default();
        preview.seek(0.2).unwrap();
        preview.evaluate_drawables_with_pose(&mut pose).unwrap();
        let angle = pose.locals[index].rotation;
        let (_, trace) = preview
            .observe_with_trace(0.2, LID, |_, _| true, Some(&mut pose), None)
            .unwrap();
        assert_eq!(angle, pose.locals[index].rotation);
        let track = trace
            .sources
            .iter()
            .position(|s| s.owner == BLINK && s.record == id(8))
            .unwrap();
        assert_eq!(trace.participation[track], Participation::Applied);
        let row = trace
            .contributions
            .iter()
            .find(|c| c.source == track)
            .unwrap();
        assert_eq!(
            (row.activation, row.before, row.after),
            (Some(0), Some(0.), Some(angle))
        );
        assert_eq!(row.weight.unwrap() < 1., fading);
        assert!((row.value.unwrap() * row.weight.unwrap() - angle).abs() < 1e-5);
    }
}

#[test]
fn function_mix_survives_link_edits_and_duplicate_and_is_removed_with_its_owner() {
    use zipzi_core::{function::MixMode, state::PropertyHost::Motion};
    let dir = tempfile::tempdir().unwrap();
    let io = io(dir.path());
    let mut s = setup(&io);
    let copy = id(234);
    let (_, change) = prepared(&s, |c| {
        c.set_function_mix(Motion(HAPPY), Some(MixMode::Additive))
    })
    .unwrap();
    s.publish(change).unwrap();
    let (_, change) = prepared(&s, |c| c.edit_function(pace(HAPPY, 48, 5, false))).unwrap();
    s.publish(change).unwrap();
    let (_, change) = prepared(&s, |c| {
        c.edit_motion(MotionEdit::DuplicateClip {
            source: HAPPY.into(),
            id: copy.clone(),
            name: "Copy".into(),
            registration_id: id(235),
            destination: MotionContainer::Root,
        })
    })
    .unwrap();
    s.publish(change).unwrap();
    let doc = s.snapshot().document();
    assert_eq!(doc.function_mix(Motion(&copy)), Some(MixMode::Additive));
    assert_eq!(doc.function_mix(Motion(IDLE)), None);
    let (_, change) = prepared(&s, |c| {
        c.edit_motion(MotionEdit::DeleteClip { clip: copy.clone() })
    })
    .unwrap();
    s.publish(change).unwrap();
    let doc = s.snapshot().document();
    assert_eq!(doc.function_mix(Motion(&copy)), None);
    assert_eq!(doc.function_mix(Motion(HAPPY)), Some(MixMode::Additive));
    doc.function_data().unwrap();
}

#[test]
fn playback_reuses_untouched_ports_across_timing_shared_key_and_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = setup(&io(dir.path()));
    let old = s.snapshot().compile_playback().unwrap();
    let eye = s.snapshot().document().parameter_order()[0].clone();
    let check = |snapshot: &Snapshot, changed: &[&str]| {
        let plan = snapshot.compile_playback().unwrap();
        let cold = Snapshot::new(snapshot.document().clone(), snapshot.resources().clone())
            .unwrap()
            .compile_playback()
            .unwrap();
        assert!(plan.shares_geometry(&old));
        assert!(plan.shares_topology(&old));
        for id in [HAPPY, IDLE] {
            let delta = plan.motion_port_changes(&old, id);
            assert!(!delta.retained.is_empty(), "{id} {delta:?}");
            assert!(delta.removed.is_empty());
            assert_eq!(
                delta.rebuilt.len(),
                usize::from(changed.contains(&id)),
                "{id} {delta:?}"
            );
            if changed.contains(&id) {
                assert!(delta.affected.len() > 1, "{id} {delta:?}");
            } else {
                assert!(delta.affected.is_empty());
            }
            let mut editing = MotionEditingPreview::new(snapshot.document());
            let mut incremental = plan.instance();
            let mut reference = cold.instance();
            incremental.select(plan.motion(id).unwrap()).unwrap();
            reference.select(cold.motion(id).unwrap()).unwrap();
            for frame in (0..=50).chain([30, 5, 48, 0]) {
                let t = frame as f32 / 30.;
                let expected = editing.sample(Some(id), t).unwrap().parameters[&eye];
                let actual = incremental.sample_editing(t).unwrap();
                let comparison = reference.sample_editing(t).unwrap();
                assert_eq!(actual.positions(), comparison.positions());
                assert_eq!(incremental.worlds(), reference.worlds());
                assert_eq!(
                    incremental.parameter(&eye),
                    Some(expected),
                    "{id} at {frame}"
                );
                assert!(incremental.motion_ports(0).eq(reference.motion_ports(0)));
            }
        }
        plan
    };
    let (_, change) = prepared(&s, |c| c.edit_function(pace(HAPPY, 48, 5, false))).unwrap();
    s.publish(change).unwrap();
    let paced = check(s.snapshot(), &[HAPPY]);
    assert!(paced.plan(old.motion(HAPPY).unwrap()).is_err());
    s.undo(s.version()).unwrap();
    check(s.snapshot(), &[]);
    let (_, change) = prepared(&s, |c| {
        let mut clip = c.read_document()?.motion(BLINK).unwrap().clone();
        let tracks = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
        Arc::make_mut(&mut tracks.scalars[0].curve.segments)[0]
            .end
            .value = 24.;
        c.replace_motion(clip)
    })
    .unwrap();
    s.publish(change).unwrap();
    let rekeyed = check(s.snapshot(), &[HAPPY, IDLE]);
    for (plan, degrees) in [(&old, 18.), (&paced, 9.), (&rekeyed, 24.)] {
        let mut instance = plan.instance();
        instance.select(plan.motion(HAPPY).unwrap()).unwrap();
        instance.sample_editing(48. / 30.).unwrap();
        let [x, y] = instance.worlds()[0].x_axis;
        assert!((y.atan2(x).to_degrees() - degrees).abs() < 1e-4);
    }
    s.undo(s.version()).unwrap();
    check(s.snapshot(), &[]);
}
