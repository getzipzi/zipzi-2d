//! Compare direction and matrix inheritance on lattice and reflected hierarchies.
use zipzi_core::{
    deformers::warp_points,
    skeleton::{skin_vertex, Bone, BoneLocal, BoneTree, Inherit},
    state::{AssetContent, AssetRecord, DocumentState, OwnedDocument, ResourceKey},
    DrawableFrame, FrameEvaluator, Mesh, Transform, Vec2, WarpTransform,
};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

fn evaluate(bones: Vec<Bone>, transforms: Vec<Transform>, samples: &[Vec2]) -> DrawableFrame {
    let mesh = Mesh {
        id: id(3),
        runtime_id: "surface".into(),
        texture_asset_id: id(2).into(),
        parent_id: transforms
            .last()
            .map(|t| zipzi_core::SpaceParentId::Warp(t.id.clone()))
            .or_else(|| {
                bones
                    .last()
                    .map(|b| zipzi_core::SpaceParentId::Bone(b.id.clone()))
            }),
        base_positions: samples.to_vec(),
        uvs: vec![Vec2::default(); samples.len()],
        vertex_ids: (1..=samples.len() as u32).collect(),
        triangles: vec![[1, 2, samples.len() as u32]],
        ..Default::default()
    };
    let document = DocumentState::from_owned(OwnedDocument {
        id: id(1),
        assets: vec![AssetRecord {
            id: id(2),
            name: "tile".into(),
            content: AssetContent::Image {
                resource: ResourceKey::new(),
                width: 1,
                height: 1,
            },
        }],
        meshes: vec![mesh],
        transforms,
        skeletal: zipzi_core::skeleton::SkeletalRecords {
            bones: bones
                .into_iter()
                .map(|bone| zipzi_core::skeleton::BoneRecord {
                    part_id: None,
                    bone,
                    skin_required: false,
                    display: None,
                })
                .collect(),
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap();
    let mut frame = DrawableFrame::default();
    let status = FrameEvaluator::default().evaluate(&document, &Default::default(), &mut frame);
    assert!(status.is_ok(), "{status:?}");
    frame
}

fn bone(n: u32, parent: Option<u32>, setup: BoneLocal) -> Bone {
    Bone {
        id: id(n),
        name: format!("bone{n}"),
        parent_id: (parent.map(id)).map(zipzi_core::SpaceParentId::Bone),
        length: 1.,
        surface_anchor: None,
        motion_space: None,
        inherit: Inherit::Normal,
        setup,
        ..Default::default()
    }
}

fn directional(n: u32, parent: Option<u32>, base_angle: f32, setup: BoneLocal) -> Bone {
    Bone {
        base_angle,
        inherit: Inherit::Direction,
        ..bone(n, parent, setup)
    }
}

fn compare_warp_vertices() {
    let samples = [-0.4, 0., 0.3, 0.5, 0.9, 1., 1.3]
        .into_iter()
        .flat_map(|x| [-0.2, 0., 0.5, 0.7, 1., 1.2].map(|y| Vec2::new(x, y)))
        .collect::<Vec<_>>();
    let flat: Vec<_> = samples.iter().flat_map(|p| [p.x, p.y]).collect();
    let mut count = 0;
    let mut max_grid_error = 0_f64;
    let mut max_vertex_error = 0_f64;
    for angle in [-90., 0., 31., 170.] {
        for scale in [0.01, 1., 2.] {
            for (rx, ry) in [(false, false), (true, false), (false, true), (true, true)] {
                let base = 17.;
                let origin = Vec2::new(32., -19.);
                let pose = BoneLocal {
                    x: origin.x.into(),
                    y: origin.y.into(),
                    rotation: angle,
                    scale_x: scale,
                    scale_y: scale,
                    reflect_x: rx,
                    reflect_y: ry,
                    ..Default::default()
                };
                let root = directional(4, None, base, pose);
                let local = BoneLocal {
                    x: origin.x.into(),
                    y: origin.y.into(),
                    rotation: base + angle,
                    scale_x: if rx { -scale } else { scale },
                    scale_y: if ry { -scale } else { scale },
                    ..Default::default()
                };
                let tree = BoneTree::prepare(&[bone(4, None, local)]).unwrap();
                let world = tree.evaluate(tree.setup()).unwrap()[0];
                for smile in [0., 0.5, 1.] {
                    let mut grid = Vec::new();
                    for row in 0..3 {
                        for col in 0..3 {
                            let offset = if row == 1 && col == 1 { 3. * smile } else { 0. };
                            grid.push(Vec2::new(10. * col as f32, 6. * row as f32 + offset));
                        }
                    }
                    let proposed: Vec<_> = grid
                        .iter()
                        .flat_map(|p| world.point([p.x.into(), p.y.into()]).map(|x| x as f32))
                        .collect();
                    for quad in [false, true] {
                        let warp = Transform {
                            id: id(5),
                            runtime_id: "warp".into(),
                            parent_id: zipzi_core::SpaceParentId::bone(id(4)),
                            warp: WarpTransform {
                                rows: 2,
                                columns: 2,
                                quad,
                                points: grid.clone(),
                                bezier: None,
                            },
                            ..Default::default()
                        };
                        let frame = evaluate(vec![root.clone()], vec![warp], &samples);
                        let controls = &frame
                            .deformers
                            .iter()
                            .find(|d| d.id == id(5))
                            .unwrap()
                            .points;
                        max_grid_error = max_grid_error.max(max_error(&proposed, controls));
                        let mut xy = vec![0.; flat.len()];
                        warp_points(2, 2, quad, &proposed, &flat, &mut xy, samples.len());
                        max_vertex_error =
                            max_vertex_error.max(max_error(&xy, &frame.drawables[0].positions));
                        count += 1;
                    }
                }
            }
        }
    }
    println!("{count} poses, {} vertices/pose, max grid error {max_grid_error:.8}, max vertex error {max_vertex_error:.8}", samples.len());
}

fn compare_mirrored_chain() {
    let mirrored = BoneLocal {
        reflect_x: true,
        ..Default::default()
    };
    let frame = evaluate(
        vec![
            directional(4, None, 0., mirrored),
            directional(5, Some(4), 0., Default::default()),
        ],
        vec![],
        &[Vec2::new(1., 0.), Vec2::new(0., 1.), Vec2::new(0., 0.)],
    );
    let tree = BoneTree::prepare(&[
        bone(
            4,
            None,
            BoneLocal {
                scale_x: -1.,
                ..Default::default()
            },
        ),
        bone(5, Some(4), Default::default()),
    ])
    .unwrap();
    println!(
        "mirrored parent and identity child, local (1,0): Rotation {:?}, Bone {:?}",
        frame.drawables[0].positions[0],
        tree.evaluate(tree.setup()).unwrap()[1].point([1., 0.])
    );
}

// Both bones bind the same point at the origin and each has 50% weight.
fn compare_weighted_offset() {
    let tree = BoneTree::prepare(&[
        bone(4, None, BoneLocal::default()),
        bone(
            5,
            Some(4),
            BoneLocal {
                rotation: 90.,
                ..Default::default()
            },
        ),
    ])
    .unwrap();
    let worlds = tree.evaluate(tree.setup()).unwrap();
    let skin = |p| skin_vertex(worlds.iter().map(|w| (w, p, 0.5)));
    let delta = Vec2::new(1., 0.);
    let before = skin(delta);
    let after = skin(Vec2::default());
    println!(
        "one local X unit before skinning: {before:?}, model X unit after skinning: {:?}",
        Vec2::new(after.x + delta.x, after.y + delta.y)
    );
}

fn main() {
    compare_warp_vertices();
    compare_mirrored_chain();
    compare_weighted_offset();
}

fn max_error(xy: &[f32], points: &[Vec2]) -> f64 {
    assert_eq!(xy.len(), 2 * points.len());
    assert!(xy.iter().all(|value| value.is_finite()));
    assert!(points.iter().all(|p| p.x.is_finite() && p.y.is_finite()));
    xy.chunks_exact(2)
        .zip(points)
        .map(|(a, b)| (f64::from(a[0]) - f64::from(b.x)).hypot(f64::from(a[1]) - f64::from(b.y)))
        .fold(0., f64::max)
}
