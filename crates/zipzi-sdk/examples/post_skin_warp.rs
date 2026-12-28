//! Generate small editable post-skin scenarios and trace the reopened projects.
use std::{fs, path::Path, sync::Arc};
use zipzi_contract::kernel_commands::MeshBindTarget;
use zipzi_core::{
    document::{
        MotionClipView, MotionCurve, MotionKey, MotionSegment, MotionTrack, MotionTrackTarget,
    },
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
fn strand(index: u32, parent: SpaceParentId) -> Mesh {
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
            points.push(if parent.bone_id().is_some() {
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
        parent_id: Some(parent),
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
fn build(root: &Path, case: &str, mode: &str, stage_two: bool) {
    let grid = stage_two && mode != "mesh";
    let bind = !grid && mode != "source";
    let shared = grid && (case == "W1" || case == "W4" || mode.starts_with("shared"));
    let dim = match mode {
        "fine" => 8,
        "shared16" => 16,
        _ => 4,
    };
    let weight = |u: f32, v: f32| match case {
        "W2" => (1. - (8. * u - 3.).abs()).max(0.) * (1. - (8. * v - 1.).abs()).max(0.),
        "W3" => (4. * (1. - v)).clamp(0., 1.),
        _ => ((0.75 - v) * 2.).clamp(0., 1.),
    };
    let dir = root.join(case);
    fs::create_dir_all(&dir).unwrap();
    let clip_parent = matches!(case, "M4" | "A2");
    let parent = if clip_parent {
        SpaceParentId::Bone(id(4))
    } else {
        SpaceParentId::Warp(id(3))
    };
    let mut transforms = vec![Transform {
        id: id(3),
        name: "Head Warp".into(),
        runtime_id: "Head".into(),
        part_id: Some(id(2).into()),
        warp: WarpTransform {
            rows: 4,
            columns: 4,
            quad: true,
            points: lattice(0., mode),
            bezier: None,
        },
        ..Default::default()
    }];
    let clip = clip_parent.then(|| zipzi_core::skeleton::Bone {
        id: id(4),
        name: "Clip".into(),
        runtime_id: "Clip".into(),
        base_angle: 0.,
        setup: zipzi_core::skeleton::BoneLocal {
            x: 0.,
            y: 175.,
            ..Default::default()
        },
        inherit: zipzi_core::skeleton::Inherit::Direction,
        part_visibility: true,
        ..Default::default()
    });
    let rest: Vec<_> = (0..=dim)
        .flat_map(|r| {
            (0..=dim).map(move |c| Vec2::new(c as f32 / dim as f32, r as f32 / dim as f32))
        })
        .collect();
    if grid {
        for i in 0..if shared { 1 } else { 2 } {
            transforms.push(Transform {
                id: id(40 + i),
                name: format!("Hair Warp {i}"),
                runtime_id: format!("HairGrid{i}"),
                parent_id: SpaceParentId::warp(id(3)),
                part_id: Some(id(2).into()),
                warp: WarpTransform {
                    rows: dim,
                    columns: dim,
                    quad: true,
                    points: rest.clone(),
                    bezier: (case == "W4").then(|| WarpBezier::from_lattice(dim, dim, true, &rest)),
                },
                ..Default::default()
            });
        }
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
        if let Some(bone) = clip {
            c.create_bone(Some(id(2).into()), bone)?;
        }
        c.create_parameter(parameter)?;
        let axis = BindingAxis::new(id(5), vec![-30., 0., 30.]);
        c.create_scene_binding(SceneBinding {
            id: id(6),
            axes: vec![axis],
            track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                id(3),
                4,
                4,
                [-30., 0., 30.].map(|v| {
                    (
                        zipzi_core::WarpShape {
                            positions: lattice(v / 30., mode),
                            bezier: None,
                        },
                        Default::default(),
                    )
                }),
            )),
        })?;
        if clip_parent {
            c.create_scene_binding(SceneBinding {
                id: id(7),
                axes: vec![BindingAxis::new(id(5), vec![-30., 0., 30.])],
                track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::uniform_bone(
                    id(4),
                    &[-30., 0., 30.].map(|v| zipzi_core::skeleton::BoneLocal {
                        reflect_x: case == "M4" && v < 0.,
                        x: 0.,
                        y: 175.,
                        rotation: v,
                        scale_x: 1. + v.abs() / 120.,
                        scale_y: 1. + v.abs() / 120.,
                        ..Default::default()
                    }),
                )),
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
            let mut lock = strand(i, parent.clone());
            if grid {
                lock.parent_id = SpaceParentId::warp(id(if shared { 40 } else { 40 + i }));
            }
            if case == "W2" && i == 0 {
                for p in &mut lock.base_positions {
                    p.x -= 0.248 * (1. - p.y);
                    p.y = 0.125 + 0.875 * p.y;
                }
                lock.base_positions[61] = Vec2::new(0.375, 0.125);
            }
            if matches!(case, "W1" | "X1") && i == 0 {
                for layer in 0..3 {
                    let mut m = lock.clone();
                    m.id = id(71 + layer);
                    m.runtime_id = format!("Overlay{layer}");
                    m.name = ["Shadow", "Glint", "Stripe"][layer as usize].into();
                    m.draw_order = Some(502. + layer as f32);
                    m.appearance.opacity = 0.65;
                    let start = layer as usize * 2;
                    let end = 20 - start;
                    m.base_positions = m.base_positions[3 * start..3 * (end + 1)].to_vec();
                    m.uvs = m.uvs[3 * start..3 * (end + 1)].to_vec();
                    for (row, uv) in m
                        .base_positions
                        .chunks_exact_mut(3)
                        .zip(m.uvs.chunks_exact_mut(3))
                    {
                        let (a, b) = match layer {
                            0 => (0., 1.),
                            1 => (-0.5, 0.),
                            _ => (-0.08, 0.08),
                        };
                        let mid = row[1].x;
                        let half = row[2].x - mid;
                        for j in 0..3 {
                            row[j].x = mid + half * (a + (b - a) * j as f32 / 2.);
                            uv[j].x = [0.9, 0.25, 0.55][layer as usize];
                        }
                    }
                    m.vertex_ids.truncate(m.base_positions.len());
                    m.triangles
                        .retain(|t| t.iter().all(|i| *i as usize <= m.vertex_ids.len()));
                    c.create_mesh(m)?;
                }
            }
            let local = lock.base_positions.clone();
            c.create_mesh(lock)?;
            let n = 30 + i * 3;
            let anchored = case.starts_with('A');
            let x: f32 = if i == 0 { -28.7 } else { 28.7 };
            if anchored {
                c.create_bone(
                    Some(id(2).into()),
                    Bone {
                        id: id(85 + i),
                        name: format!("Surface driver {i}"),
                        parent_id: None,
                        length: 10.,
                        inherit: Default::default(),
                        setup: BoneLocal {
                            x: x.into(),
                            y: 200.,
                            ..Default::default()
                        },
                        motion_space: None,
                        surface_anchor: (mode != "Static").then(|| {
                            zipzi_core::skeleton::SurfaceAnchor {
                                source: parent.clone(),
                                point: if clip_parent {
                                    [x, 25.]
                                } else {
                                    [0.5 + x / 100., 1.]
                                },
                                orient: mode == "Tangent",
                            }
                            .into()
                        }),
                        ..Default::default()
                    },
                )?;
            }
            for j in 0..3 {
                c.create_bone(
                    Some(id(2).into()),
                    Bone {
                        id: id(n + j),
                        name: format!("Lock {i} / {j}"),
                        parent_id: (if j == 0 && anchored {
                            Some(id(85 + i))
                        } else {
                            (j > 0).then(|| id(n + j - 1))
                        })
                        .map(zipzi_core::SpaceParentId::Bone),
                        length: if j == 0 { 60. } else { 70. },
                        surface_anchor: None,
                        motion_space: (j == 0 && anchored).then(|| {
                            zipzi_core::skeleton::MotionSpace {
                                neutral: [x.into(), 200., 1., 0., 0., 1.],
                            }
                            .into()
                        }),
                        inherit: Default::default(),
                        setup: if j == 0 {
                            BoneLocal {
                                x: if anchored { 0. } else { x.into() },
                                y: if anchored { 0. } else { 200. },
                                rotation: -90.,
                                ..Default::default()
                            }
                        } else {
                            BoneLocal {
                                x: if j == 1 { 60. } else { 70. },
                                ..Default::default()
                            }
                        },
                        ..Default::default()
                    },
                )?;
            }
            if grid && (!shared || i == 0) {
                c.edit_warp_binding(
                    &id(40 + i),
                    zipzi_contract::kernel_commands::MeshBindingEdit::BindChain {
                        bones: (n..n + 3).map(id).collect(),
                        sigma: 29.,
                        root_anchor_radius: 15.,
                    },
                    &Default::default(),
                    Default::default(),
                    &Default::default(),
                )?;
                let changes = rest
                    .iter()
                    .enumerate()
                    .map(|(k, p)| (k as u32 + 1, weight(p.x, p.y)))
                    .collect::<Vec<_>>();
                c.adjust_mesh_weights(&id(40 + i), &id(n + 2), &changes)?;
            }
            if i == 0 && (case == "X1" || case == "X2" && mode != "Once") {
                for j in 0..2 {
                    c.create_bone(
                        Some(id(2).into()),
                        Bone {
                            id: id(80 + j),
                            name: ["Fixed", "Tip"][j as usize].into(),
                            parent_id: None,
                            length: 8.,
                            surface_anchor: None,
                            motion_space: None,
                            inherit: Default::default(),
                            setup: Default::default(),
                            ..Default::default()
                        },
                    )?;
                }
                let moving = if mode == "Twice" { 30 } else { 81 };
                c.bind_meshes(
                    vec![id(10)],
                    MeshBindTarget::Weighted {
                        bones: vec![id(80), id(moving)],
                    },
                    Default::default(),
                    Default::default(),
                    &Default::default(),
                )?;
                let changes = (1..=63)
                    .map(|k| {
                        (
                            k,
                            if case == "X2" {
                                1.
                            } else {
                                match k {
                                    61 => 0.25,
                                    62 => 0.6,
                                    63 => 1.,
                                    _ => 0.,
                                }
                            },
                        )
                    })
                    .collect::<Vec<_>>();
                c.adjust_mesh_weights(&id(10), &id(moving), &changes)?;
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
                let tips = if stage_two {
                    local
                        .iter()
                        .enumerate()
                        .map(|(k, p)| (k as u32 + 1, weight(p.x, p.y)))
                        .collect()
                } else {
                    tips
                };
                c.adjust_mesh_weights(&id(10 + i), &id(n + 2), &tips)?;
            }
            if anchored
                || case == "X1" && i == 0
                || case.starts_with('P')
                    && mode != "rigid"
                    && (case == "P1" || mode.ends_with("_wind"))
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
        if case == "W4" {
            for (n, name) in [(50, "Curl"), (51, "Lift")] {
                c.create_parameter(Parameter {
                    id: id(n),
                    name: name.into(),
                    runtime_id: name.into(),
                    kind: if n == 51 {
                        ParameterKind::BlendShape
                    } else {
                        ParameterKind::Normal
                    },
                    maximum: 1.,
                    ..Default::default()
                })?;
            }
            c.create_scene_binding(SceneBinding {
                id: id(52),
                axes: vec![BindingAxis::new(id(50), vec![0., 1.])],
                track: zipzi_core::SceneTrack::Properties(zipzi_core::ShapeSamples::warp(
                    id(40),
                    dim,
                    dim,
                    [0., 1.].map(|k| {
                        let mut positions = rest.clone();
                        positions[12].x += 0.12 * k;
                        (
                            zipzi_core::WarpShape {
                                bezier: Some(WarpBezier::from_lattice(dim, dim, true, &positions)),
                                positions,
                            },
                            Default::default(),
                        )
                    }),
                )),
            })?;
            use zipzi_sdk::BlendAuthoringEdit as B;
            c.edit_blend_shape(
                B::CreateTable {
                    table: BlendShapeKeyTable {
                        id: id(53),
                        parameter_id: id(51),
                        keys: vec![0., 1.],
                        base_key_idx: 0,
                        samples: vec![],
                        base_sample_id: String::new(),
                    },
                },
                Default::default(),
                &Default::default(),
            )?;
            c.edit_blend_shape(
                B::CreateBinding {
                    id: id(54),
                    target_id: id(40),
                    target_kind: BlendShapeTargetKind::Warp,
                    key_table_id: id(53),
                },
                Default::default(),
                &Default::default(),
            )?;
            c.replace_blend_binding(BlendShapeBinding {
                id: id(54),
                target_id: id(40),
                target_kind: BlendShapeTargetKind::Warp,
                key_table_id: id(53),
                constraint_ids: vec![],
                constraint_mix: Default::default(),
                keyforms: DeltaKeyforms::Warp(
                    [0., 1.]
                        .map(|v| {
                            let mut points = vec![Vec2::default(); 25];
                            points[7].y = v * 0.08;
                            DeltaWarpKeyform {
                                points,
                                ..Default::default()
                            }
                        })
                        .into(),
                ),
            })?;
        }
        Ok(())
    })
    .unwrap();
    let angle: &[(u32, f32)] = match case {
        "X1" => &[(0, 0.), (30, 30.), (90, 30.), (120, 0.), (150, 0.)],
        "X2" => &[(0, 0.), (120, 0.)],
        "W1" => &[(0, 0.), (30, 30.), (60, 30.), (90, 0.), (120, 0.)],
        "W2" => &[(0, 0.), (120, 0.)],
        "W3" => &[(0, 0.), (60, 0.), (90, 30.), (120, 0.)],
        "W4" => &[(0, 0.), (80, 0.), (100, 30.), (120, 0.)],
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
        let mut tracks = Vec::new();
        if case == "W4" {
            for (j, n) in [50, 51].into_iter().enumerate() {
                let key = |k: u32, v| MotionKey {
                    id: id(600 + n * 4 + k),
                    time: (j as f32 + k as f32) / 3.,
                    value: v,
                };
                tracks.push(MotionTrack {
                    before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                    id: id(400 + n),
                    target: MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::Parameter { parameter: id(n) },
                    },
                    initial: key(0, 0.),
                    segments: Arc::new(vec![MotionSegment::new(
                        key(1, 1.),
                        MotionCurve::Linear {},
                    )]),
                    fade_in: None,
                    fade_out: None,
                    extensions: Default::default(),
                });
            }
        }
        tracks.push(MotionTrack {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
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
        });
        c.create_motion(MotionClipView {
            id: id(90),
            name: format!("{case}_{mode}"),
            duration: if case == "X1" { 2.5 } else { 2. },
            fps: 60.,
            looping: false,
            restricted_beziers: false,
            fade_in: Some(0.),
            fade_out: Some(0.),
            tracks: tracks.into(),
            execution_order: Vec::new(),
            track_order: vec![],
            events: Default::default(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: None,
        })?;
        for i in 0..2 {
            if i == 0 && matches!(mode, "Tip" | "Both" | "Corrected") {
                let samples = if case == "X2" {
                    [(0, 0.), (30, 0.), (60, 2.), (120, 2.)]
                } else {
                    [(0, 0.), (60, 0.), (90, 4.), (120, 0.)]
                };
                for (k, (f, v)) in samples.into_iter().enumerate() {
                    c.edit_motion_curve(
                        &id(90),
                        MotionCurveEdit::WriteBoneKey {
                            bone: id(81),
                            channel: BoneChannel::X,
                            track_id: id(202),
                            key_id: id(330 + k as u32),
                            time: f as f32 / 60.,
                            value: Some(v),
                        },
                    )?;
                }
            }
            let sign = if i == 0 { 1. } else { -1. };
            let (bone, channel, keys): (u32, _, &[(u32, f32)]) = match case {
                "X2" if i == 0 => (30, BoneChannel::X, &[(0, 0.), (30, 10.), (120, 10.)]),
                "X1" if i == 0 && mode != "Tip" => (
                    30,
                    BoneChannel::X,
                    &[(0, 0.), (30, 0.), (36, 10.), (42, 0.), (150, 0.)],
                ),
                "X1" if i == 1 && mode != "Main" => (
                    32,
                    BoneChannel::Rotation,
                    &[(0, 0.), (60, 0.), (90, 12.), (120, 0.)],
                ),
                "W1" if mode != "source" => (
                    32,
                    BoneChannel::Rotation,
                    &[(0, 0.), (30, 0.), (60, 25.), (90, 25.), (120, 0.)],
                ),
                "W2" => (
                    32,
                    BoneChannel::Y,
                    &[(0, 0.), (30, 4.), (60, 0.), (120, 0.)],
                ),
                "W3" => (
                    32,
                    BoneChannel::Y,
                    &[(0, 0.), (30, 8.), (90, 8.), (120, 0.)],
                ),
                "W4" => (
                    32,
                    BoneChannel::Rotation,
                    &[(0, 0.), (60, 0.), (80, 25.), (120, 25.)],
                ),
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
        if case == "W4" {
            for (key, time, v) in [(501, 0., 0.), (502, 40. / 60., 0.), (503, 1., -0.12)] {
                let mut offsets = vec![Vec2::default(); 25];
                offsets[2].x = v;
                c.edit_motion_curve(
                    &id(90),
                    MotionCurveEdit::WriteWarpKey {
                        deformer: id(40),
                        track_id: id(500),
                        key_id: id(key),
                        time,
                        offsets: Some(offsets),
                        bezier: None,
                    },
                )?;
            }
            if mode != "original" {
                for size in if mode == "roundtrip" {
                    &[8, 4][..]
                } else {
                    &[8][..]
                } {
                    c.edit_scene_content(
                        document::SceneContentEdit::ResizeWarp {
                            transform_id: id(40),
                            rows: *size,
                            columns: *size,
                            quad: true,
                        },
                        Default::default(),
                        &Default::default(),
                    )?;
                }
            }
        }
        Ok(())
    })
    .unwrap();
    let io = ProjectIo::new(root.join("cache"), store);
    let path = dir.join(format!("{mode}.zipzi"));
    s.save_as(&io, &path, None, || true).unwrap();
    let loaded = io.load(&path, || true).unwrap();
    if grid {
        let skins: Vec<_> = loaded
            .document
            .transform_order()
            .iter()
            .filter_map(|k| loaded.document.transform(k)?.warp_skinning.as_ref())
            .collect();
        assert_eq!(skins.len(), if shared { 1 } else { 2 });
        fs::write(
            dir.join(format!("{mode}.weights.json")),
            serde_json::to_vec(&skins).unwrap(),
        )
        .unwrap();
    }
    let model = Snapshot::new(loaded.document, loaded.resources)
        .unwrap()
        .compile_playback()
        .unwrap()
        .clone();
    let mut actor = model.instance();
    actor.select(model.motion(&id(90)).unwrap()).unwrap();
    let mut rows = vec![];
    for f in 0..=if case == "X1" { 150 } else { 120 } {
        let packet = actor.advance_to(f as f64 / 60.).unwrap();
        let mut locks = vec![vec![]; 2];
        let mut layers = Vec::<Vec<[f32; 2]>>::new();
        for d in packet.draws() {
            if d.id != id(10) && d.id != id(11) {
                layers.push(d.positions.iter().map(|p| [p.x, p.y]).collect());
                continue;
            }
            let i = usize::from(d.id == id(11));
            locks[i] = d.positions.iter().map(|p| [p.x, p.y]).collect();
        }
        assert!(locks.iter().all(|p| p.len() == 63));
        rows.push(
            serde_json::json!({"frame":f,"locks":locks,"layers":layers,"bones":actor.worlds()}),
        );
    }
    fs::write(
        dir.join(format!("{mode}.json")),
        serde_json::to_vec(&rows).unwrap(),
    )
    .unwrap();
}
fn main() {
    let root = std::path::absolute(std::env::args().nth(1).expect("output folder")).unwrap();
    if std::env::args().nth(2).as_deref() == Some("--anchors") {
        for case in ["A1", "A2"] {
            for mode in ["Static", "Point", "Tangent"] {
                build(&root, case, mode, false);
            }
        }
        return;
    }
    if std::env::args().nth(2).as_deref() == Some("--combined") {
        for (case, modes) in [
            ("X1", ["Main", "Tip", "Both"]),
            ("X2", ["Once", "Twice", "Corrected"]),
        ] {
            for mode in modes {
                build(&root, case, mode, true);
            }
        }
        return;
    }
    let stage_two = std::env::args().nth(2).as_deref() == Some("--grid");
    let mut cases = vec![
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
    ];
    if stage_two {
        cases.retain(|(case, _)| case.starts_with('P'));
        cases.extend([
            ("W1", &["source", "layers"][..]),
            ("W2", &["coarse", "fine", "mesh"][..]),
            ("W3", &["shared4", "shared16", "separate"][..]),
            ("W4", &["original", "dense", "roundtrip"][..]),
        ]);
    }
    for (case, modes) in cases {
        for &mode in modes {
            println!("{case}/{mode}");
            build(Path::new(&root), case, mode, stage_two);
        }
    }
}

#[test]
fn bone_parent_and_surface_source_survive_reopen_and_playback() {
    let root = tempfile::tempdir().unwrap();
    build(root.path(), "M4", "swing", false);
    build(root.path(), "A2", "Tangent", false);
}
