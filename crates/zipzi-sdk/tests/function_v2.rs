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
        .join(format!("../../fixtures/function_v2/{name}-v53.zipzi"));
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
        id(100).into(),
        Bone {
            id: LID.into(),
            name: "Lid".into(),
            length: 12.,
            parent_id: None,
            inherit: Inherit::Normal,
            setup: Default::default(),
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
        id: id(4),
        target: MotionTrackTarget::Parameter {
            parameter_id: model.parameter_order()[0].clone(),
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
            scalars: vec![ScalarTrack {
                id: id(8),
                initial_key_id: id(9),
                target: LID.into(),
                channel: Channel::Bone(BoneChannel::Rotation),
                curve: ScalarCurve {
                    initial: MotionPoint {
                        time: 0.,
                        value: 0.,
                    },
                    segments: Arc::new(vec![ScalarSegment {
                        key_id: id(10),
                        end: MotionPoint {
                            time: clip.duration,
                            value: 18.,
                        },
                        stepped: false,
                        interior: vec![],
                        spine_bezier: None,
                    }]),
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
        outputs: None,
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
    assert_eq!(s.save_document_version(), 54);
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
            id(100).into(),
            Bone {
                id: right.clone(),
                name: "Other".into(),
                length: 12.,
                parent_id: None,
                inherit: Inherit::Normal,
                setup: Default::default(),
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
            c.edit_function(FunctionEdit::RotationKey {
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
            outputs: None,
            arguments: vec![FunctionArgument {
                port: "x".into(),
                value: FunctionValue::Constant {
                    unit: Unit::Degrees,
                    value: 0.,
                },
            }],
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
        c.edit_function(FunctionEdit::ExtractMeshes {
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
        assert_eq!(projected.mesh_grid(id), base.mesh_grid(id));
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
        c.edit_motion(MotionEdit::DeleteClip { id: BLINK.into() })
    })
    .err()
    .unwrap();
    assert!(
        err.to_string().contains("FUNCTION_IN_USE") || err.to_string().contains(BLINK),
        "{err:?}"
    );
    let (_, p) = prepared(&s, |c| {
        c.edit_motion(MotionEdit::DeleteClip { id: copy.clone() })
    })
    .unwrap();
    s.publish(p).unwrap();
    let path = dir.path().join("removed.zipzi");
    s.save_as(&io, &path, None, || true).unwrap();
    s = AuthoringSession::open(&io, &path, || true).unwrap().0;
    assert_frame(s.snapshot().document(), HAPPY, 48, 0., 18.);
    assert!(s.snapshot().document().motion(&copy).is_none());
}
