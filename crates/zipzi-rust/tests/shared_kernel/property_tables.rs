//! Cross-host parity for every property of an ordinary bone, a Warp and
//! a delayed bone. The same document is evaluated with and without shared axes.
use super::*;
use zipzi_core::{
    evaluation::{bone_world_at, EvaluatedRigPose},
    function::FunctionEdit,
    skeleton::{Bone, BoneChannel, BoneLocal},
    Appearance, BindingAxis, BindingAxisEditing, DrawableFrame, FrameEvaluator, PreviewValues,
    SceneBinding, SceneTrack, ShapeSamples, SpaceParentId, Transform, WarpShape,
};

fn tint(x: f32, y: f32, opacity: f32) -> Appearance {
    Appearance {
        opacity,
        multiply: [1. - x / 2., 0.5 + y / 4., 0.75 - x / 4.],
        screen: [x / 4., y / 2., 0.125 + x / 8.],
    }
}
fn local(x: f32, y: f32, child: bool) -> BoneLocal {
    BoneLocal {
        x: 0.125 + f64::EPSILON + f64::from(x) * 0.5,
        y: 0.875 - f64::EPSILON - f64::from(y) * 0.5,
        rotation: 720. * x - 180. * y,
        scale_x: 2. * x - 1.,
        scale_y: 0.5 + y,
        shear_x: y * 30.,
        shear_y: -x * 40.,
        appearance: tint(x, y, if child { 1. - y / 4. } else { x }),
    }
}
fn scene() -> (Snapshot, Snapshot) {
    let mut session = session();
    image(&mut session, &ResourceStore::default(), [255; 4]);
    let initial = session.snapshot();
    let mut draft = initial.document().builder();
    for (n, name) in [(10, "Pose"), (11, "Tilt")] {
        draft
            .create_parameter(Parameter {
                id: id(n),
                runtime_id: name.into(),
                minimum: -1.,
                maximum: 2.,
                default_value: 0.25,
                ..Default::default()
            })
            .unwrap();
    }
    let warp = Transform {
        id: id(21),
        runtime_id: "Warp".into(),
        parent_id: SpaceParentId::bone(id(20)),
        ..Default::default()
    };
    draft
        .create_bone(
            None,
            Bone {
                id: id(20),
                runtime_id: "Root".into(),
                ..Default::default()
            },
        )
        .unwrap();
    draft.create_transform(warp.clone()).unwrap();
    draft
        .create_bone(
            None,
            Bone {
                id: id(22),
                runtime_id: "Tip".into(),
                parent_id: SpaceParentId::warp(id(21)),
                ..Default::default()
            },
        )
        .unwrap();
    let mut mesh = initial.document().mesh(&id(3)).unwrap().clone();
    mesh.parent_id = SpaceParentId::bone(id(22));
    draft.replace_mesh(mesh).unwrap();
    let coords = [(0., 0.), (1., 0.), (0., 1.), (1., 1.)];
    let poses = |child| coords.map(|(x, y)| local(x, y, child));
    let lattice = ShapeSamples::warp(
        id(21),
        1,
        1,
        coords.map(|(x, y)| {
            let mut positions = warp.warp.points.clone();
            for point in &mut positions {
                point.x += 3. * x;
                point.y -= 2. * y;
            }
            (
                WarpShape {
                    positions,
                    bezier: None,
                },
                tint(y, x, y),
            )
        }),
    );
    let mut edits = Vec::new();
    for (n, columns) in [
        (
            30,
            ShapeSamples::bone(id(20), false, &BoneChannel::ALL, &poses(false)),
        ),
        (31, lattice),
        (
            32,
            ShapeSamples::bone(id(22), true, &BoneChannel::ALL, &poses(true)),
        ),
    ] {
        for field in columns.ports.keys() {
            edits.push(FunctionEdit::IsolateColumn {
                application: format!("{}/{field}", id(n)),
            });
        }
        draft
            .create_scene_binding(SceneBinding {
                id: id(n),
                axes: [10, 11]
                    .map(|p| BindingAxis::new(id(p), vec![0., 1.]))
                    .into(),
                track: SceneTrack::Properties(columns),
            })
            .unwrap();
    }
    assert_eq!(edits.len(), 36);
    let original = draft.freeze().unwrap().state;
    let mut split = original.builder();
    split.edit_function_batch(edits).unwrap();
    let split = split.freeze().unwrap().state;
    for (n, count) in [(20, 14), (21, 8), (22, 14)] {
        let bindings = split.bindings_for_scene(&id(n)).collect::<Vec<_>>();
        assert_eq!(
            bindings
                .iter()
                .filter(|b| b.track.properties().unwrap().ports.len() == 1)
                .count(),
            count
        );
    }
    let freeze = |d| Snapshot::new(d, initial.resources().clone()).unwrap();
    (freeze(original), freeze(split))
}
fn evaluate(doc: &DocumentState, p: &PreviewValues) -> (DrawableFrame, EvaluatedRigPose) {
    let mut frame = DrawableFrame::default();
    let mut pose = EvaluatedRigPose::default();
    FrameEvaluator::default()
        .evaluate_rig_with_pose(doc, p, Default::default(), &mut frame, &mut pose)
        .into_result()
        .unwrap();
    (frame, pose)
}
fn composed(a: Appearance, b: Appearance) -> Appearance {
    Appearance {
        opacity: a.opacity * b.opacity,
        multiply: std::array::from_fn(|i| a.multiply[i] * b.multiply[i]),
        screen: std::array::from_fn(|i| a.screen[i] + b.screen[i] - a.screen[i] * b.screen[i]),
    }
}
#[test]
fn all_properties_share_or_split_without_changing_pose_draw_or_domain() {
    let (ordinary, split) = scene();
    let package = Model::from_snapshot(&split)
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap();
    for model in [
        ordinary.compile_playback().unwrap(),
        split.compile_playback().unwrap(),
        game.model,
    ] {
        let mut actor = model.instance();
        for (x, y) in [
            (0., 0.),
            (0., 1.),
            (1., 0.),
            (1., 1.),
            (0.25, 0.75),
            (0.5, 0.5),
            (0.75, 0.5),
            (-0.5, 0.5),
            (0.25, 1.5),
            (1., 1.),
            (0.5, 0.25),
        ] {
            let p = PreviewValues::from([(id(10), x), (id(11), y)]);
            let (frame, pose) = evaluate(ordinary.document(), &p);
            let (after, result) = evaluate(split.document(), &p);
            assert_eq!(frame.bones, after.bones);
            assert_eq!(frame.deformers, after.deformers);
            assert_eq!(frame.drawables, after.drawables);
            assert_eq!(pose.locals, result.locals);
            assert_eq!(pose.worlds, result.worlds);
            for (i, bone) in frame.bones.iter().enumerate() {
                assert_eq!(
                    bone_world_at(split.document(), &bone.id, &p).unwrap(),
                    Some(pose.worlds[i])
                );
                assert!(bone
                    .origin
                    .into_iter()
                    .chain(bone.x_axis)
                    .chain(bone.y_axis)
                    .all(f64::is_finite));
            }
            let active = (0.0..=1.).contains(&x) && (0.0..=1.).contains(&y);
            assert!(frame.bones[0].enabled);
            assert_eq!(frame.bones[1].enabled, active);
            assert_eq!(frame.deformers[0].enabled, active);
            if active {
                for (i, actual) in pose.locals.iter().enumerate() {
                    let expected = local(x, y, i != 0);
                    for c in BoneChannel::ALL {
                        let value = c.value(*actual);
                        assert_eq!(value, c.value(expected), "{c:?} for {i} at {x},{y}");
                    }
                    if x.fract() == 0. && y.fract() == 0. {
                        assert_eq!(actual.x, expected.x);
                        assert_eq!(actual.y, expected.y);
                    }
                }
                let middle = composed(tint(x, y, x), tint(y, x, y));
                assert_eq!(frame.deformers[0].appearance, middle);
                assert_eq!(
                    frame.bones[1].appearance,
                    composed(middle, tint(x, y, 1. - y / 4.))
                );
                if (x, y) == (0.5, 0.5) {
                    assert_eq!(middle.opacity, 0.25);
                }
            }
            actor.set_parameter(&id(10), Some(x)).unwrap();
            actor.set_parameter(&id(11), Some(y)).unwrap();
            let output = actor.seek(0.).unwrap();
            if !active || x == 0. || y == 0. {
                assert_eq!(output.draws().len(), 0);
            } else {
                let draw = output.draws().next().unwrap();
                assert_eq!(draw.positions, frame.drawables[0].positions);
                assert_eq!(draw.appearance, frame.bones[1].appearance);
            }
            assert_eq!(actor.worlds(), pose.worlds, "{x},{y}");
        }
    }
}

#[test]
fn remapped_columns_and_direct_bone_tracks_contribute_once_in_the_same_motion() {
    use zipzi_core::{
        document::{MeshAppearanceChannel, MotionContainer, MotionEdit},
        function::{FunctionArgument, FunctionValue, PropertyKey, CHARACTER_INSTANCE},
    };
    use zipzi_sdk::MotionCurveEdit;
    let (_, split) = scene();
    let doc = split.document();
    let mut b = doc.builder();
    b.create_parameter(Parameter {
        id: id(40),
        runtime_id: "Independent".into(),
        default_value: 0.75,
        minimum: -1.,
        maximum: 2.,
        ..Default::default()
    })
    .unwrap();
    for (n, from, key) in [
        (
            41,
            10,
            PropertyKey::Bone {
                bone: id(22),
                channel: BoneChannel::X,
            },
        ),
        (
            43,
            11,
            PropertyKey::WarpAppearance {
                deformer: id(21),
                channel: MeshAppearanceChannel::Opacity,
            },
        ),
    ] {
        b.edit_function_batch(vec![
            FunctionEdit::ExtractShapes {
                definition: id(n),
                name: format!("Group {n}"),
                call: id(n + 1),
                bindings: vec![doc.binding_for_property(&key).unwrap().id.clone()],
            },
            FunctionEdit::SetArgument {
                owner: CHARACTER_INSTANCE.into(),
                call: id(n + 1),
                argument: FunctionArgument {
                    port: id(from),
                    value: FunctionValue::Input { input: id(40) },
                },
            },
        ])
        .unwrap();
    }
    let mut session = AuthoringSession::new(
        Snapshot::new(b.freeze().unwrap().state, split.resources().clone()).unwrap(),
    );
    session
        .edit("Move and tint", |c| {
            c.edit_motion(MotionEdit::Create {
                id: id(50),
                name: "Pose".into(),
                registration_id: id(51),
                destination: MotionContainer::Root,
            })?;
            for (n, (channel, value)) in [
                (BoneChannel::X, 0.25),
                (BoneChannel::Rotation, 45.),
                (BoneChannel::ScaleX, 1.5),
            ]
            .into_iter()
            .enumerate()
            {
                let track = 60 + 2 * n as u32;
                c.edit_motion_curve(
                    &id(50),
                    MotionCurveEdit::WriteBoneKey {
                        bone: id(22),
                        channel,
                        track_id: id(track),
                        key_id: id(track + 1),
                        time: 0.,
                        value: Some(value),
                    },
                )?;
            }
            Ok(())
        })
        .unwrap();
    let snap = session.snapshot();
    let mut preview = MotionEditingPreview::new(snap.document());
    preview.sample(Some(&id(50)), 0.).unwrap();
    let (frame, pose) = preview.evaluate_drawables_with_pose().unwrap();
    let base = local(0.25, 0.25, true);
    assert_eq!(pose.locals[1].x, 0.75);
    assert_eq!(pose.locals[1].y, 0.75);
    assert_eq!(pose.locals[1].rotation, base.rotation + 45.);
    assert_eq!(pose.locals[1].scale_x, base.scale_x * 1.5);
    assert_eq!(frame.deformers[0].appearance.opacity, 0.25 * 0.75);
    let package = Model::from_snapshot(&snap)
        .bake(&Default::default())
        .unwrap();
    let game = GameModel::from_bytes(&package.bytes).unwrap();
    for model in [snap.compile_playback().unwrap(), game.model] {
        let mut actor = model.instance();
        actor.select(model.motion(&id(50)).unwrap()).unwrap();
        for value in [0.75, 0.5, 1., 0.25, 0.75] {
            actor.set_parameter(&id(40), Some(value)).unwrap();
            let draw = actor.sample(0.).unwrap().draws().next().unwrap();
            assert_eq!(
                draw.appearance.opacity,
                0.25 * value * base.appearance.opacity
            );
            if value == 0.75 {
                assert_eq!(draw.positions, frame.drawables[0].positions);
                assert_eq!(actor.worlds(), pose.worlds);
            }
        }
    }
}

#[test]
fn slider_appearance_and_neutral_scale_keys_match_preview_and_baked_playback() {
    use zipzi_core::{
        document::{MotionContainer, MotionEdit},
        skeleton::{
            BoneRecord, ConstraintChannel, ConstraintKind, Inherit, RigConstraint, SliderSource,
        },
    };
    use zipzi_sdk::MotionCurveEdit;
    let mut s = session_with_artwork(|a| {
        a.skeletal.bones.push(BoneRecord {
            bone: Bone {
                id: id(20),
                name: "Root".into(),
                inherit: Inherit::Direction,
                setup: BoneLocal {
                    scale_x: -1.,
                    scale_y: 0.,
                    ..Default::default()
                },
                ..Default::default()
            },
            part_id: Some(id(2).into()),
            skin_required: false,
            display: None,
        });
        a.meshes[0].parent_id = SpaceParentId::bone(id(20));
    });
    image(&mut s, &ResourceStore::default(), [255; 4]);
    s.edit("Pose", |c| {
        c.edit_motion(MotionEdit::Create {
            id: id(50),
            name: "Pose".into(),
            registration_id: id(51),
            destination: MotionContainer::Root,
        })?;
        for (n, (channel, value)) in [
            (BoneChannel::ScaleX, None),
            (BoneChannel::ScaleY, None),
            (BoneChannel::Opacity, Some(-0.75)),
            (BoneChannel::MultiplyRed, Some(-0.5)),
            (BoneChannel::ScreenBlue, Some(0.25)),
        ]
        .into_iter()
        .enumerate()
        {
            let track = 60 + 2 * n as u32;
            c.edit_motion_curve(
                &id(50),
                MotionCurveEdit::WriteBoneKey {
                    bone: id(20),
                    channel,
                    track_id: id(track),
                    key_id: id(track + 1),
                    time: 0.,
                    value,
                },
            )?;
        }
        Ok(())
    })
    .unwrap();
    for (direct, mix) in [(true, 1.), (false, 0.), (false, 0.25), (false, 1.)] {
        let mut builder = s.snapshot().document().builder();
        if !direct {
            builder
                .create_skeletal_constraint(RigConstraint {
                    id: id(80),
                    name: "Scrub".into(),
                    target: id(50),
                    bones: vec![],
                    kind: ConstraintKind::Slider {
                        source: SliderSource::Manual,
                        looping: false,
                        additive: false,
                    },
                    globals: vec![],
                    setup: [(ConstraintChannel::Mix, mix), (ConstraintChannel::Time, 0.)].into(),
                    skin_required: false,
                    legacy_spine_42: false,
                })
                .unwrap();
        }
        let snap = Snapshot::new(
            builder.freeze().unwrap().state,
            s.snapshot().resources().clone(),
        )
        .unwrap();
        let expected = Appearance {
            opacity: 1. - 0.75 * mix,
            multiply: [1. - 0.5 * mix, 1., 1.],
            screen: [0., 0., 0.25 * mix],
        };
        let mut preview = MotionEditingPreview::new(snap.document());
        let clip = id(50);
        preview.sample(direct.then_some(clip.as_str()), 0.).unwrap();
        let (f, p) = preview.evaluate_drawables_with_pose().unwrap();
        assert_eq!(p.locals[0].appearance, expected);
        assert_eq!(f.bones[0].appearance, expected);
        assert_eq!(f.drawables[0].opacity, expected.opacity);
        assert_eq!(f.bones[0].x_axis, [-1., 0.]);
        assert_eq!(f.bones[0].y_axis, [0., 0.]);
        let package = Model::from_snapshot(&snap)
            .bake(&Default::default())
            .unwrap();
        let game = GameModel::from_bytes(&package.bytes).unwrap();
        for model in [snap.compile_playback().unwrap(), game.model] {
            let mut actor = model.instance();
            let frame = if direct {
                actor.select(model.motion(&clip).unwrap()).unwrap();
                actor.sample(0.).unwrap()
            } else {
                actor.seek(0.).unwrap()
            };
            assert_eq!(frame.draws().next().unwrap().appearance, expected);
            assert_eq!(actor.worlds()[0].x_axis, [-1., 0.]);
            assert_eq!(actor.worlds()[0].y_axis, [0., 0.]);
        }
    }
}
