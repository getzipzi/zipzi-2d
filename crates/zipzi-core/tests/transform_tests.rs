mod support;

use std::collections::HashMap;
use support::{image, prepare};
use zipzi_core::state::{DocumentState, RecordDomain};
use zipzi_core::WarpTransform;

use zipzi_core::{
    evaluate_frame, evaluation::evaluate_frame_including_hidden, Appearance, Canvas, DrawableFrame,
    Mesh, Part, Transform, Vec2,
};

fn id(n: i32) -> String {
    format!("{:08x}-1111-4111-8111-111111111111", n)
}

#[test]
fn invalid_bone_scale_units_are_rejected_before_evaluation() {
    let doc =
        DocumentState::new(id(1), Canvas::new(640., 480., Vec2::default(), 100.).into()).unwrap();
    for unit in [
        0.,
        -1.,
        f32::NAN,
        f32::INFINITY,
        f32::MAX,
        f32::MIN_POSITIVE * f32::EPSILON,
    ] {
        let result = prepare(&doc, |builder| {
            builder.create_bone(
                None,
                zipzi_core::skeleton::Bone {
                    id: id(2),
                    runtime_id: "Rotation".into(),
                    scale_unit: unit,
                    ..Default::default()
                },
            )
        });
        assert_eq!(
            result.unwrap_err().code,
            "INVALID_BONE_SETUP",
            "unit={unit}"
        );
        assert!(doc.bone_order().is_empty());
    }
}

#[test]
fn test_hierarchical_transforms_and_warp() {
    hierarchical_transforms_and_warp(1);
    hierarchical_transforms_and_warp(0);
}

fn hierarchical_transforms_and_warp(flag: u8) {
    let doc = DocumentState::new(
        id(1),
        Canvas::with_flag(640.0, 480.0, Vec2::new(320.0, 240.0), 100.0, flag).into(),
    )
    .unwrap();

    let mut builder = doc.builder();
    builder
        .create_asset(image(id(2), "texture", 128, 128))
        .unwrap();

    // Root Part
    builder
        .create_part(Part {
            id: id(3),
            runtime_id: "RootPart".to_string(),
            name: "Root Part".to_string(),
            parent_id: String::new(),
            enabled: true,
            draw_order: 1.0,
        })
        .unwrap();

    // Root bone with direction inheritance
    let mut root = zipzi_core::skeleton::Bone {
        id: id(4),
        runtime_id: "RootRot".to_string(),
        name: "Root Bone".to_string(),
        base_angle: 0.0,
        setup: zipzi_core::skeleton::BoneLocal {
            appearance: Appearance {
                opacity: 1.0,
                multiply: [1.0, 1.0, 1.0],
                screen: [0.0, 0.0, 0.0],
            },
            x: f64::from(320.0f32),
            y: f64::from(240.0f32),
            rotation: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            ..Default::default()
        },
        inherit: zipzi_core::skeleton::Inherit::Direction,
        part_visibility: true,
        ..Default::default()
    };
    builder
        .create_bone(zipzi_core::PartId::optional(id(3)), root.clone())
        .unwrap();

    // Child Warp Transform (2x2 grid = 9 points)
    let child = Transform {
        id: id(5),
        runtime_id: "ChildWarp".to_string(),
        name: "Child Warp".to_string(),
        part_id: zipzi_core::PartId::optional(id(3)),
        parent_id: zipzi_core::SpaceParentId::bone(id(4)),
        appearance: Appearance {
            opacity: 0.8,
            multiply: [0.9, 0.9, 0.9],
            screen: [0.1, 0.0, 0.0],
        },
        warp: WarpTransform {
            bezier: None,
            rows: 2,
            columns: 2,
            quad: true,
            points: vec![
                Vec2::new(-50.0, -50.0),
                Vec2::new(0.0, -50.0),
                Vec2::new(50.0, -50.0),
                Vec2::new(-50.0, 0.0),
                Vec2::new(0.0, 0.0),
                Vec2::new(50.0, 0.0),
                Vec2::new(-50.0, 50.0),
                Vec2::new(0.0, 50.0),
                Vec2::new(50.0, 50.0),
            ],
        },
        ..Default::default()
    };
    builder.create_transform(child.clone()).unwrap();

    // Mesh under child warp
    let mesh = Mesh {
        id: id(6),
        runtime_id: "TestMesh".to_string(),
        name: "Test Mesh".to_string(),
        texture_asset_id: id(2).into(),
        part_id: id(3),
        parent_id: zipzi_core::SpaceParentId::warp(id(5)),
        vertex_ids: vec![0, 1, 2, 3],
        base_positions: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(0.5, 0.0),
            Vec2::new(0.5, 0.5),
            Vec2::new(0.0, 0.5),
        ],
        uvs: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ],
        triangles: vec![[0, 1, 2], [0, 2, 3]],
        appearance: Appearance {
            opacity: 1.0,
            multiply: [1.0, 1.0, 1.0],
            screen: [0.0, 0.0, 0.0],
        },
        ..Default::default()
    };
    builder.create_mesh(mesh).unwrap();

    let doc = builder.freeze().unwrap().state;

    // Frame evaluation
    let mut frame = DrawableFrame::default();
    assert!(evaluate_frame(&doc, &HashMap::new(), &mut frame).is_ok());
    assert_eq!(frame.drawables.len(), 1);
    let d = &frame.drawables[0];
    assert!(d.visible);
    assert_eq!(d.positions.len(), 4);
    assert!((d.opacity - 0.8).abs() < 1e-4);

    // Rotate root transform 90 degrees
    root.setup.rotation = 90.0;
    let edited = prepare(&doc, |builder| builder.replace_bone(root, None)).unwrap();
    assert_eq!(edited.writes.records()[0].domain, RecordDomain::Bone);
    assert!(!edited.writes.order_changed(RecordDomain::Bone));
    let doc = edited.state;
    assert!(evaluate_frame(&doc, &HashMap::new(), &mut frame).is_ok());
    let d2 = &frame.drawables[0];
    assert!(d2.visible);

    // Both kinds of evaluated controls must survive a frame round trip,
    // including their final coordinates for either canvas Y convention.
    assert_eq!(frame.deformers.len(), 1);
    assert_eq!(frame.bones.len(), 1);
    let rotation = frame.bones.iter().find(|d| d.id == id(4)).unwrap();
    let warp = frame.deformers.iter().find(|d| d.id == id(5)).unwrap();
    assert!(rotation.enabled && warp.enabled);
    assert_eq!(rotation.origin, [320., 240.]);
    assert!((rotation.x_axis[1] - 1.).abs() < 1e-6);
    assert_eq!(warp.points.len(), 9);
    let json = serde_json::to_string(&frame).unwrap();
    let restored: DrawableFrame = serde_json::from_str(&json).unwrap();
    assert_eq!(restored, frame);

    // A PSD still needs the mesh's transformed pixels when its parent is
    // disabled. The normal preview continues to leave that geometry empty.
    let visible_positions = d2.positions.clone();
    let mut disabled_root = doc.bone(&id(4)).unwrap().clone();
    disabled_root.enabled = false;
    let doc = prepare(&doc, |builder| builder.replace_bone(disabled_root, None))
        .unwrap()
        .state;
    assert!(evaluate_frame(&doc, &HashMap::new(), &mut frame).is_ok());
    assert!(!frame.drawables[0].visible);
    assert!(frame.drawables[0]
        .positions
        .iter()
        .all(|point| *point == Vec2::default()));
    assert!(evaluate_frame_including_hidden(&doc, &HashMap::new(), &mut frame).is_ok());
    assert!(!frame.drawables[0].visible);
    assert_eq!(frame.drawables[0].positions, visible_positions);
}

#[test]
fn bone_axes_preserve_direction_for_tiny_nested_scales_and_large_origins() {
    for reflect_x in [false, true] {
        let doc = DocumentState::new(id(80), Canvas::new(256., 256., Vec2::default(), 1.).into())
            .unwrap();
        let mut builder = doc.builder();
        for (number, parent, base_angle, angle, origin) in [
            (81, None, 11., 13., Vec2::new(100_000., 100_000.)),
            (82, Some(81), 7., -3.5, Vec2::new(0.25, 0.25)),
        ] {
            builder
                .create_bone(
                    None,
                    zipzi_core::skeleton::Bone {
                        id: id(number),
                        runtime_id: format!("Rotation{number}"),
                        parent_id: (parent.map(|number| id(number).into()))
                            .map(zipzi_core::SpaceParentId::Bone),
                        base_angle,
                        setup: zipzi_core::skeleton::BoneLocal {
                            x: f64::from((origin).x),
                            y: f64::from((origin).y),
                            rotation: angle,
                            scale_x: if number == 81 && reflect_x {
                                -0.0001
                            } else {
                                0.0001
                            },
                            scale_y: 0.0001,
                            ..Default::default()
                        },
                        inherit: zipzi_core::skeleton::Inherit::Direction,
                        part_visibility: true,
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        let doc = builder.freeze().unwrap().state;
        let mut frame = DrawableFrame::default();
        assert!(evaluate_frame(&doc, &HashMap::new(), &mut frame).is_ok());
        for (number, angle, sign) in [
            (81, 24_f32, if reflect_x { -1. } else { 1. }),
            (82, 27.5, 1.),
        ] {
            let bone = frame.bones.iter().find(|b| b.id == id(number)).unwrap();
            let x = bone.x_axis.map(|v| v as f32);
            let y = bone.y_axis.map(|v| v as f32);
            let scale = if number == 81 {
                0.0001
            } else {
                0.0001 * 0.0001
            };
            let (sin, cos) = angle.to_radians().sin_cos();
            assert!((x[0] / scale - sign * cos).abs() < 1e-6);
            assert!((x[1] / scale - sign * sin).abs() < 1e-6);
            assert!((y[0] / scale + sin).abs() < 1e-6);
            assert!((y[1] / scale - cos).abs() < 1e-6);
            // Adding the axis to the pivot would lose precision in viewport space.
            assert_eq!(
                bone.origin.map(|v| v as f32),
                [bone.origin[0] as f32 + x[0], bone.origin[1] as f32 + x[1]]
            );
        }
        let json = serde_json::to_string(&frame).unwrap();
        assert_eq!(serde_json::from_str::<DrawableFrame>(&json).unwrap(), frame);
    }
}

#[test]
fn direction_inheritance_handles_signed_axis_scales() {
    for (reflect_x, reflect_y, scale, origin_x, axis_x) in [
        (false, false, 1., 1., 1.),
        (true, false, 1., -1., 1.),
        (false, true, 1., 1., -1.),
        (false, false, -1., -1., 1.),
        (false, false, 0., 0., 0.),
    ] {
        let mut doc = zipzi_core::state::OwnedDocument {
            id: id(1),
            ..Default::default()
        };
        for n in [10, 11] {
            doc.parts.push(Part {
                id: id(n),
                runtime_id: format!("part{n}"),
                enabled: true,
                ..Default::default()
            });
        }
        for n in [2, 3] {
            use zipzi_core::skeleton::{Bone, BoneLocal, BoneRecord, Inherit};
            let setup = if n == 2 {
                BoneLocal {
                    scale_x: if reflect_x { -scale } else { scale },
                    scale_y: if reflect_y { -scale } else { scale },
                    ..Default::default()
                }
            } else {
                BoneLocal {
                    x: 1.,
                    ..Default::default()
                }
            };
            doc.skeletal.bones.push(BoneRecord {
                part_id: Some(id(n + 8).into()),
                skin_required: false,
                display: None,
                bone: Bone {
                    id: id(n),
                    runtime_id: format!("node{n}"),
                    parent_id: (n == 3).then(|| zipzi_core::SpaceParentId::Bone(id(2))),
                    setup,
                    inherit: Inherit::Direction,
                    part_visibility: true,
                    ..Default::default()
                },
            });
        }
        let state = DocumentState::from_owned(doc).unwrap();
        let mut frame = DrawableFrame::default();
        evaluate_frame_including_hidden(&state, &HashMap::new(), &mut frame)
            .into_result()
            .unwrap();
        let child = frame.bones.iter().find(|t| t.id == id(3)).unwrap();
        assert!(child.enabled);
        assert_eq!(child.origin, [origin_x, 0.]);
        let axis = child.x_axis;
        assert!(
            (axis[0] - axis_x).abs() < 1e-6 && axis[1].abs() < 1e-6,
            "{axis:?}"
        );
    }
}
