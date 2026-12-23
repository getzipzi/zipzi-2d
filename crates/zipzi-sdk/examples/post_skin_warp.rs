//! Generate small editable post-skin scenarios and trace the reopened projects.
use std::{fs, path::Path, sync::Arc};
use zipzi_contract::kernel_commands::MeshBindTarget;
use zipzi_core::{
    document::{MotionClip, MotionCurve, MotionKey, MotionSegment, MotionTrack, MotionTrackTarget},
    skeleton::{
        Bone, BoneChannel, BoneLocal, ConstraintKind, PhysicsConfig, RigConstraint, ScaleYMode,
    },
    state::{DocumentState, OwnedDocument},
    *,
};
use zipzi_sdk::{AuthoringSession, MotionCurveEdit, ProjectIo, ResourceStore, RigEdit, Snapshot};

fn id(n: u32) -> String {
    format!("a2031330-0000-4000-8000-{n:012x}")
}
fn lattice(t: f32, mode: &str) -> Vec<Vec2> {
    let mode = mode.trim_end_matches("_wind");
    (0..=4)
        .flat_map(|r| {
            (0..=4).map(move |c| {
                let x = c as f32 * 25. - 50.;
                let y = r as f32 * 50.;
                let bend = 1. - (x / 50.).powi(2);
                let (a, b) = match mode {
                    "compress" => (-0.4 * x, 0.),
                    "tilt" => (-0.4 * x, 0.2 * x),
                    "plain" => (0., 0.),
                    _ => (
                        -0.23 * x + 18. * bend * (0.3 + 0.7 * y / 200.),
                        0.17 * x + 8. * bend * (y / 100.).sin(),
                    ),
                };
                Vec2::new(x + t * a, y + t * b)
            })
        })
        .collect()
}
fn strand(index: u32, rot: bool) -> Mesh {
    let mut points = vec![];
    let mut uvs = vec![];
    let mut triangles = vec![];
    for row in 0..=20 {
        let t = row as f32 / 20.;
        let y = 200. * (1. - t);
        let side = if index == 0 { 1. } else { -1. };
        let cx = side * (t - 0.7) * 41. + 6. * (t * std::f32::consts::PI).sin();
        let width = (3. + 10. * (std::f32::consts::PI * t).sin()) * (1. - 0.8 * t * t);
        for col in 0..3 {
            let x = cx + (col as f32 - 1.) * width;
            points.push(if rot {
                Vec2::new(x, y - 175.)
            } else {
                Vec2::new(0.5 + x / 100., y / 200.)
            });
            uvs.push(Vec2::new(col as f32 / 2., t));
            if row < 20 && col < 2 {
                let j = 1 + row * 3 + col;
                triangles.extend([[j, j + 3, j + 1], [j + 1, j + 3, j + 4]]);
            }
        }
    }
    Mesh {
        id: id(10 + index),
        name: ["Indigo", "Copper"][index as usize].into(),
        runtime_id: format!("Lock{index}"),
        part_id: id(2),
        parent_id: SpaceParentId::transform(id(if rot { 4 } else { 3 })),
        texture_asset_id: SceneReference::Resolved {
            object_id: id(20 + index),
        },
        vertex_ids: (1..=63).collect(),
        base_positions: points,
        uvs,
        triangles,
        draw_order: Some(500. + index as f32),
        ..Default::default()
    }
}
fn build(root: &Path, case: &str, mode: &str, bind: bool) {
    let dir = root.join(case);
    fs::create_dir_all(&dir).unwrap();
    let rot = case == "M4";
    let mut transforms = vec![Transform {
        id: id(3),
        name: "Head Warp".into(),
        runtime_id: "Head".into(),
        part_id: Some(id(2).into()),
        data: TransformData::Warp(WarpTransform {
            rows: 4,
            columns: 4,
            quad: true,
            points: lattice(0., mode),
            bezier: None,
        }),
        ..Default::default()
    }];
    if rot {
        transforms.push(Transform {
            id: id(4),
            name: "Clip".into(),
            runtime_id: "Clip".into(),
            part_id: Some(id(2).into()),
            data: TransformData::Rotation(RotationTransform {
                base_angle: 0.,
                pose: RotationPose {
                    origin: PreciseVec2::new(0., 175.),
                    ..Default::default()
                },
            }),
            ..Default::default()
        });
    }
    let state = DocumentState::from_owned(OwnedDocument {
        id: id(1),
        setup: Canvas::new(160., 240., Vec2::new(80., 220.), 1.).into(),
        parts: vec![Part {
            id: id(2),
            name: "Hair".into(),
            runtime_id: "Hair".into(),
            ..Default::default()
        }],
        transforms,
        ..Default::default()
    })
    .unwrap();
    let store = ResourceStore::default();
    let mut s = AuthoringSession::new(Snapshot::new(state, Default::default()).unwrap());
    let parameter = Parameter {
        id: id(5),
        runtime_id: "AngleX".into(),
        name: "AngleX".into(),
        minimum: -30.,
        maximum: 30.,
        ..Default::default()
    };
    s.edit("Layered locks", |c| {
        c.create_parameter(parameter)?;
        let axis = BindingAxis::new(id(5), vec![-30., 0., 30.]);
        c.create_scene_binding(SceneBinding {
            id: id(6),
            axes: vec![axis],
            track: SceneTrack::Warp {
                target_id: id(3).into(),
                keyforms: [-30., 0., 30.]
                    .map(|v| WarpKeyform {
                        keys: vec![v],
                        positions: lattice(v / 30., mode),
                        ..Default::default()
                    })
                    .into(),
            },
        })?;
        if rot {
            c.create_scene_binding(SceneBinding {
                id: id(7),
                axes: vec![BindingAxis::new(id(5), vec![-30., 0., 30.])],
                track: SceneTrack::Rotation {
                    target_id: id(4).into(),
                    keyforms: [-30., 0., 30.]
                        .map(|v| RotationKeyform {
                            keys: vec![v],
                            rotation: RotationPose {
                                origin: PreciseVec2::new(0., 175.),
                                angle: v,
                                scale: 1. + v.abs() / 120.,
                                reflect_x: v < 0.,
                                ..Default::default()
                            },
                            ..Default::default()
                        })
                        .into(),
                },
            })?;
        }
        for i in 0..2 {
            let mut pixels = vec![];
            for y in 0..128 {
                for x in 0..32 {
                    let shade = if (7..10).contains(&x) && (16..93).contains(&y) {
                        1.45
                    } else if x > 22 {
                        0.68
                    } else {
                        1.
                    };
                    let color = if i == 0 {
                        [66., 87., 173.]
                    } else {
                        [199., 100., 60.]
                    };
                    pixels.extend(color.map(|v| (v * shade) as u8));
                    pixels.push(255);
                }
            }
            c.create_empty_asset(id(20 + i), format!("Silk {i}"))?;
            c.replace_image(&id(20 + i), store.prepare_rgba(32, 128, Arc::from(pixels))?)?;
            c.create_mesh(strand(i, rot))?;
            let n = 30 + i * 3;
            for j in 0..3 {
                c.create_bone(
                    id(2).into(),
                    Bone {
                        id: id(n + j),
                        name: format!("Lock {i} / {j}"),
                        parent_id: (j > 0).then(|| id(n + j - 1)),
                        length: if j == 0 { 60. } else { 70. },
                        inherit: Default::default(),
                        setup: if j == 0 {
                            BoneLocal {
                                x: if i == 0 { -28.7 } else { 28.7 },
                                y: 200.,
                                rotation: -90.,
                                ..Default::default()
                            }
                        } else {
                            BoneLocal {
                                x: if j == 1 { 60. } else { 70. },
                                ..Default::default()
                            }
                        },
                    },
                )?;
            }
            if bind {
                c.bind_meshes(
                    vec![id(10 + i)],
                    MeshBindTarget::WeightedChain {
                        bones: (n..n + 3).map(id).collect(),
                        sigma: 29.,
                        root_anchor_radius: 15.,
                    },
                    [(id(5), if mode == "side" { 30. } else { 0. })].into(),
                    Default::default(),
                    &Default::default(),
                )?;
                let tips: Vec<_> = (0..=20)
                    .flat_map(|r| {
                        (1..=3).map(move |k| (r * 3 + k, (r as f32 / 4. - 2.5).clamp(0., 1.)))
                    })
                    .collect();
                c.adjust_mesh_weights(&id(10 + i), &id(n + 2), &tips)?;
            }
            if case.starts_with('P') && mode != "rigid" && (case == "P1" || mode.ends_with("_wind"))
            {
                c.edit_rig(RigEdit::CreateConstraint {
                    constraint: RigConstraint {
                        id: id(60 + i),
                        name: format!("Spring {i}"),
                        target: id(n + 2),
                        bones: vec![id(n + 2)],
                        kind: ConstraintKind::Physics(PhysicsConfig {
                            translation: [0., 0.],
                            rotate: 1.,
                            shear: 0.,
                            scale: 0.,
                            scale_y: ScaleYMode::None,
                            fps: 60.,
                            limit: 5000.,
                            reference_scale: 100.,
                        }),
                        setup: Default::default(),
                        skin_required: false,
                        legacy_spine_42: false,
                        globals: vec![],
                    },
                })?;
            }
        }
        Ok(())
    })
    .unwrap();
    let angle: &[(u32, f32)] = match case {
        "P1" => &[(0, 0.), (12, 30.), (120, 30.)],
        "P2" => &[(0, 30.), (120, 30.)],
        "M2" => &[(0, 0.), (90, 0.), (120, 30.)],
        "M4" => &[(0, 0.), (30, 30.), (60, 0.), (90, -30.), (120, 0.)],
        _ => &[(0, 0.), (30, -30.), (60, 0.), (90, 30.), (120, 0.)],
    };
    let key = |j: usize| MotionKey {
        id: id(100 + j as u32),
        time: angle[j].0 as f32 / 60.,
        value: angle[j].1,
    };
    s.edit("Review", |c| {
        c.create_motion(MotionClip {
            id: id(90),
            name: format!("{case}_{mode}"),
            duration: 2.,
            fps: 60.,
            looping: false,
            restricted_beziers: false,
            fade_in: Some(0.),
            fade_out: Some(0.),
            tracks: vec![MotionTrack {
                id: id(91),
                target: MotionTrackTarget::Property {
                    key: zipzi_core::function::PropertyKey::Parameter { parameter: id(5) },
                },
                initial: key(0),
                segments: Arc::new(
                    (1..angle.len())
                        .map(|j| MotionSegment::new(key(j), MotionCurve::Linear {}))
                        .collect(),
                ),
                fade_in: None,
                fade_out: None,
                extensions: Default::default(),
            }]
            .into(),
            track_order: vec![],
            events: Default::default(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        })?;
        for i in 0..2 {
            let sign = if i == 0 { 1. } else { -1. };
            let (bone, channel, keys): (u32, _, &[(u32, f32)]) = match case {
                "P1" if mode != "warp" => (30, BoneChannel::X, &[(0, 0.), (12, 10.), (120, 10.)]),
                "M2" => (
                    32,
                    BoneChannel::Y,
                    &[(0, 0.), (30, 8.), (60, -8.), (90, 0.), (120, 8.)],
                ),
                "P2" => (
                    32,
                    BoneChannel::Y,
                    &[
                        (0, 0.),
                        (15, 10.),
                        (30, 0.),
                        (45, -10.),
                        (60, 0.),
                        (120, 0.),
                    ],
                ),
                "M3" => (
                    32,
                    BoneChannel::Rotation,
                    &[(0, 0.), (30, 15.), (60, 0.), (90, 15.), (120, 0.)],
                ),
                "M1" | "M4" if mode == "swing" => (
                    32,
                    BoneChannel::Rotation,
                    &[(0, 0.), (60, 0.), (90, 20.), (120, 0.)],
                ),
                _ => continue,
            };
            for (k, &(frame, v)) in keys.iter().enumerate() {
                c.edit_motion_curve(
                    &id(90),
                    MotionCurveEdit::WriteBoneKey {
                        bone: id(bone + 3 * i),
                        channel,
                        track_id: id(200 + i),
                        key_id: id(300 + i * 10 + k as u32),
                        time: frame as f32 / 60.,
                        value: Some(sign * v),
                    },
                )?;
            }
        }
        Ok(())
    })
    .unwrap();
    let io = ProjectIo::new(root.join("cache"), store);
    let path = dir.join(format!("{mode}.zipzi"));
    s.save_as(&io, &path, None, || true).unwrap();
    let loaded = io.load(&path, || true).unwrap();
    let model = Snapshot::new(loaded.document, loaded.resources)
        .unwrap()
        .compile_playback()
        .unwrap()
        .clone();
    let mut actor = model.instance();
    actor.select(model.motion(&id(90)).unwrap()).unwrap();
    let mut rows = vec![];
    for f in 0..=120 {
        let packet = actor.advance_to(f as f64 / 60.).unwrap();
        let mut locks = vec![vec![]; 2];
        for d in packet.draws() {
            let i = usize::from(d.id == id(11));
            locks[i] = d.positions.iter().map(|p| [p.x, p.y]).collect();
        }
        assert!(locks.iter().all(|p| p.len() == 63));
        rows.push(serde_json::json!({"frame":f,"locks":locks,"bones":actor.worlds()}));
    }
    fs::write(
        dir.join(format!("{mode}.json")),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
}
fn main() {
    let root = std::path::absolute(std::env::args().nth(1).expect("output folder")).unwrap();
    for (case, modes) in [
        ("M1", &["source", "bound", "swing"][..]),
        ("M2", &["source", "split"]),
        ("M3", &["front", "side"]),
        ("M4", &["source", "swing"]),
        ("P1", &["warp", "drive", "rigid"]),
        (
            "P2",
            &[
                "plain",
                "compress",
                "tilt",
                "curve",
                "plain_wind",
                "compress_wind",
                "tilt_wind",
                "curve_wind",
            ],
        ),
    ] {
        for &mode in modes {
            println!("{case}/{mode}");
            build(Path::new(&root), case, mode, mode != "source");
        }
    }
}
