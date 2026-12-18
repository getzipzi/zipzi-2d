use zipzi_core::document::AllocateModelMetadata;
use zipzi_core::document::MotionCurve;
use zipzi_core::state::*;
use zipzi_core::BindingAxisEditing;
mod common;
use common::*;
use zipzi_cmo3::*;
use zipzi_core::{
    document::*,
    evaluation::{evaluate_frame_including_hidden, PreviewValues},
    DrawableFrame,
};

fn uuid(n: u32) -> String {
    format!("ca030001-0000-4000-8000-{n:012x}")
}

fn initial_scene(n: u32, frames: f32) -> MotionClip {
    MotionClip {
        track_order: Vec::new(),
        id: uuid(n),
        // Deliberately no expression-name convention.
        name: format!("Scene {n}"),
        duration: frames / 30.,
        fps: 30.,
        looping: false,
        restricted_beziers: true,
        fade_in: Some(0.2),
        fade_out: Some(0.5),
        tracks: vec![MotionTrack {
            id: uuid(n + 1),
            target: MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::Parameter {
                    parameter: PARAM.into(),
                },
            },
            initial: MotionKey {
                id: uuid(n + 2),
                time: 0.,
                value: 0.7,
            },
            segments: Default::default(),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        }]
        .into(),
        events: Default::default(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: None,
    }
}

#[test]
fn model3_groups_roundtrip_as_native_playlists_without_reclassifying_registered_motions() {
    let (mut source, _) = fixture();
    // Known registrations establish motion identity even for a static pose.
    source = prepare(&source, |builder| {
        builder.create_motion(initial_scene(100, 8.))
    });
    source = prepare(&source, |builder| {
        builder.create_motion(initial_scene(200, 8.))
    });
    let registration = MotionRegistration {
        id: uuid::Uuid::new_v4().to_string(),
        clip_id: uuid(100),
        fade_in: None,
        fade_out: None,
        sound: None,
        extensions: Default::default(),
    };
    let groups = vec![
        MotionGroup {
            id: uuid::Uuid::new_v4().to_string(),
            name: String::new(),
            entries: vec![
                MotionRegistration {
                    id: uuid::Uuid::new_v4().to_string(),
                    ..registration.clone()
                },
                MotionRegistration {
                    id: uuid::Uuid::new_v4().to_string(),
                    ..registration.clone()
                },
            ],
        },
        MotionGroup {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Scenes".into(),
            entries: vec![MotionRegistration {
                id: uuid::Uuid::new_v4().to_string(),
                ..registration.clone()
            }],
        },
        MotionGroup {
            id: uuid::Uuid::new_v4().to_string(),
            name: "空分组".into(),
            entries: Vec::new(),
        },
    ];
    source = prepare(&source, |builder| builder.set_motion_groups(groups.clone()));
    let bytes = encode_can3(&source, &Default::default()).unwrap().bytes;
    let (mut imported, _) = fixture();
    imported = import_animation(&bytes, &imported).unwrap();
    assert_eq!(
        external_motion_groups(imported.motion_groups()),
        external_motion_groups(&groups)
    );
    assert_eq!(imported.motion_order(), [uuid(100)]);
    assert_eq!(imported.expression_order(), [uuid(200)]);
    let again = encode_can3(&imported, &Default::default()).unwrap().bytes;
    let (mut reopened, _) = fixture();
    reopened = import_animation(&again, &reopened).unwrap();
    assert_eq!(
        external_motion_groups(reopened.motion_groups()),
        external_motion_groups(&groups)
    );
    for unsupported in ["fade_in", "fade_out", "sound", "extension"] {
        let mut groups = groups.clone();
        let entry = &mut groups[0].entries[0];
        match unsupported {
            "fade_in" => entry.fade_in = Some(0.25),
            "fade_out" => entry.fade_out = Some(0.5),
            "sound" => entry.sound = Some("voice.wav".into()),
            _ => {
                entry
                    .extensions
                    .insert("custom".into(), serde_json::json!(true));
            }
        }
        imported = prepare(&imported, |builder| builder.set_motion_groups(groups));
        assert!(encode_can3(&imported, &Default::default()).is_err());
    }
    // Even an empty registration group is metadata a standalone CMO3 cannot
    // carry. With no clips, the ordinary animation-loss guard cannot catch it.
    let (mut groups_only, png) = fixture();
    groups_only = prepare(&groups_only, |builder| {
        builder.set_motion_groups(vec![MotionGroup {
            id: uuid::Uuid::new_v4().to_string(),
            name: "Empty".into(),
            entries: Vec::new(),
        }])
    });
    assert!(encode_cmo3(
        &groups_only,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default(),
    )
    .is_err());
}

#[test]
fn initial_values_classify_as_expressions_regardless_of_duration_or_name() {
    let (mut source, _) = fixture();
    for (n, frames) in [(100, 1.), (200, 8.), (300, 240.)] {
        source = prepare(&source, |builder| {
            builder.create_motion(initial_scene(n, frames))
        });
    }
    let bytes = encode_can3(&source, &Default::default()).unwrap().bytes;
    let (mut imported, _) = fixture();
    imported = import_animation(&bytes, &imported).unwrap();
    assert!(imported.motion_order().is_empty());
    assert_eq!(imported.expression_order().len(), 3);
    for (n, frames) in [(100, 1.), (200, 8.), (300, 240.)] {
        let expression = imported.expression(&uuid(n)).unwrap();
        assert_eq!(expression.name, format!("Scene {n}"));
        assert_eq!(expression.entries.len(), 1);
        assert_eq!(expression.entries[0].value, 0.7);
        assert_eq!(expression.entries[0].blend, Some(ExpressionBlend::Add));
        assert_eq!(expression.fade_in, Some(0.2));
        assert_eq!(expression.fade_out, Some(0.5));
        assert_eq!(expression.source_scene().unwrap().duration, frames / 30.);
        assert!(!expression.has_extensions());
        assert!(expression.extensions.is_empty());
    }
}

#[test]
fn later_keys_events_and_non_parameter_scenes_remain_motions() {
    let (mut source, _) = fixture();
    let mut later = initial_scene(100, 8.);
    later.name = "exp_01".into();
    // Even equal-valued keys are authored animation, not just initial state.
    later.tracks[0].segments = vec![MotionSegment::new(
        MotionKey {
            id: uuid(103),
            time: 4. / 30.,
            value: 0.7,
        },
        MotionCurve::Linear {},
    )]
    .into();
    let mut event = initial_scene(200, 8.);
    event.events.push(MotionEvent {
        id: uuid(203),
        time: 0.,
        value: "event".into(),
        extensions: Default::default(),
        skeletal: None,
    });
    let mut delayed = initial_scene(300, 8.);
    delayed.tracks[0].initial.time = 4. / 30.;
    let mut empty = initial_scene(400, 8.);
    empty.tracks.clear();
    for clip in [later, event, delayed, empty] {
        source = prepare(&source, |builder| builder.create_motion(clip));
    }
    let bytes = encode_can3(&source, &Default::default()).unwrap().bytes;
    let (mut imported, _) = fixture();
    imported = import_animation(&bytes, &imported).unwrap();
    assert_eq!(imported.motion_order().len(), 4);
    assert!(imported.expression_order().is_empty());
}

#[test]
fn expression_engineering_roundtrip_preserves_setup_and_uses_current_entries() {
    let (mut source, png) = fixture();
    let mut parameter = source.parameter(PARAM).unwrap().clone();
    parameter.default_value = 0.5;
    source = prepare(&source, |builder| builder.replace_parameter(parameter));
    let part = uuid(1);
    source = prepare(&source, |builder| {
        builder.create_part(zipzi_core::Part {
            id: part.clone(),
            runtime_id: "PartArm".into(),
            name: "Arm".into(),
            ..Default::default()
        })
    });
    let mut scene = initial_scene(100, 8.);
    let mut setup = scene.tracks[0].clone();
    setup.id = uuid(110);
    setup.initial.id = uuid(111);
    setup.initial.value = 0.;
    setup.target = MotionTrackTarget::Property {
        key: zipzi_core::function::PropertyKey::PartOpacity { part: part },
    };
    scene.tracks.push(setup);
    let original_scene = scene.clone();
    let model = encode_cmo3(
        &source,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default(),
    )
    .unwrap();
    source = prepare(&source, |builder| builder.create_motion(scene));
    let bytes = encode_can3(&source, &Default::default()).unwrap().bytes;
    // Use a separately decoded model, without source animations.
    let mut imported = resolve_images(&import_model(&model.bytes).unwrap());
    imported = import_animation(&bytes, &imported).unwrap();
    let mut expression = imported.expression(&uuid(100)).unwrap().clone();
    assert_eq!(expression.entries[0].value, 0.7 - 0.5);
    assert_eq!(expression.entries[0].blend, Some(ExpressionBlend::Add));
    assert_eq!(
        expression.source_scene().unwrap().tracks[1].target,
        original_scene.tracks[1].target
    );
    expression.entries[0].value = -0.25;
    // An absent Blend also means Add, including when encoding a CAN3 scene.
    expression.entries[0].blend = None;
    expression.name = "Edited expression".into();
    imported = prepare(&imported, |builder| builder.replace_expression(expression));
    let pair = encode_cubism(
        &imported,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default(),
    )
    .unwrap();
    let mut reopened = resolve_images(&import_model(&pair.cmo3.bytes).unwrap());
    reopened = import_animation(&pair.can3.bytes, &reopened).unwrap();
    assert!(reopened.motion_order().is_empty());
    let expression = reopened.expression(&uuid(100)).unwrap();
    assert_eq!(expression.name, "Edited expression");
    assert_eq!(expression.entries[0].value, -0.25);
    assert_eq!(expression.entries[0].blend, None);
    let scene = expression.source_scene().unwrap();
    assert_eq!(scene.duration, 8. / 30.);
    assert_eq!(scene.tracks[0].initial.value, 0.25);
    assert_eq!(scene.tracks[1].initial.value, 0.);
    let mut multiply = expression.clone();
    multiply.entries[0].blend = Some(ExpressionBlend::Multiply);
    reopened = prepare(&reopened, |builder| builder.replace_expression(multiply));
    let report = inspect_cubism(&reopened).unwrap();
    assert!(report
        .diagnostics
        .iter()
        .any(|d| d.code == "CAN3_EXPRESSION_SEMANTICS"));
    assert!(!report.has_loss());
    assert!(encode_cubism(
        &reopened,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default()
    )
    .is_ok());
}

#[test]
fn exported_model_import_preserves_parameter_bound_geometry_and_texture_pixels() {
    let (mut document, png) = fixture();
    let part_id = uuid(1);
    document = prepare(&document, |builder| {
        builder.create_part(zipzi_core::Part {
            id: part_id.clone(),
            runtime_id: "PartArm".into(),
            name: "手臂 Arm".into(),
            ..Default::default()
        })
    });
    let mut settings = document.model3_settings().clone();
    settings.groups = Some(vec![zipzi_core::document::ModelParameterGroup {
        id: zipzi_core::document::ModelParameterGroup::allocate().id,
        name: "EyeBlink".into(),
        parameters: vec![zipzi_core::document::ReferenceEntry::new(
            zipzi_core::document::ModelTargetRef::Resolved {
                object_id: PARAM.into(),
            },
        )],
        extensions: Default::default(),
    }]);
    document = prepare(&document, |builder| {
        builder.set_model3_settings(settings.clone())
    });
    let artifact = encode_cmo3(
        &document,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default(),
    )
    .unwrap();
    let imported = import_model(&artifact.bytes).unwrap();
    assert_eq!(imported.document.mesh_order().len(), 1);
    assert_eq!(imported.document.parameter_order().len(), 1);
    // CMO3 effect dictionaries carry names and parameter GUIDs, without native
    // authoring identities for the group and reference rows.
    let restored = imported.document.model3_settings().groups.as_ref().unwrap();
    let original = settings.groups.as_ref().unwrap();
    assert_eq!(restored.len(), original.len());
    for (a, b) in restored.iter().zip(original) {
        assert_eq!(a.name, b.name);
        assert_eq!(a.extensions, b.extensions);
        assert_eq!(
            a.parameters.iter().map(|p| &p.target).collect::<Vec<_>>(),
            b.parameters.iter().map(|p| &p.target).collect::<Vec<_>>()
        );
        assert_ne!(a.id, b.id);
    }
    assert!(imported.document.builder().freeze().is_ok());
    assert_eq!(imported.document.part(&part_id).unwrap().name, "手臂 Arm");
    assert_eq!(
        imported.document.display_info().parts,
        Some(vec![CdiPartEntry::Resolved {
            part_id,
            extensions: Default::default(),
        }])
    );
    assert_eq!(imported.images.values().next().unwrap(), &png);
    for value in [-1., -0.4, 0., 0.7, 1.] {
        let preview: PreviewValues = std::collections::HashMap::from([(PARAM.into(), value)]);
        let mut before = DrawableFrame::default();
        let mut after = DrawableFrame::default();
        assert!(evaluate_frame_including_hidden(&document, &preview, &mut before).is_ok());
        assert!(evaluate_frame_including_hidden(&imported.document, &preview, &mut after).is_ok());
        let a = &before.drawables[0];
        let b = &after.drawables[0];
        assert_eq!(a.positions, b.positions);
        assert_eq!(a.uvs, b.uvs);
        assert_eq!(a.opacity, b.opacity);
        assert_eq!(a.indices, b.indices);
    }
}
#[test]
fn malformed_or_corrupt_archives_return_errors() {
    for bytes in [&[][..], b"CAFF", &[0; 60][..]] {
        assert!(import_model(bytes).is_err());
    }
    let (document, png) = fixture();
    let mut artifact = encode_cmo3(
        &document,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default(),
    )
    .unwrap();
    artifact.bytes.truncate(artifact.bytes.len() - 10);
    assert!(import_model(&artifact.bytes).is_err());
}

#[test]
fn opacity_curve_roundtrip_preserves_initial_keys_and_bezier_controls() {
    let (mut source, _) = fixture();
    let mut clip = initial_scene(100, 60.);
    // Arbitrary handle times are effective only in unrestricted curves.
    clip.restricted_beziers = false;
    let track = &mut clip.tracks[0];
    track.target = MotionTrackTarget::Property {
        key: zipzi_core::function::PropertyKey::ModelOpacity,
    };
    track.initial.value = 1.;
    track.segments = vec![
        MotionSegment::new(
            MotionKey {
                id: uuid(103),
                time: 1.,
                value: 0.5,
            },
            MotionCurve::Bezier {
                control1: MotionPoint {
                    time: 0.25,
                    value: 0.9,
                },
                control2: MotionPoint {
                    time: 0.75,
                    value: 0.4,
                },
                preset: None,
            },
        ),
        MotionSegment::new(
            MotionKey {
                id: uuid(104),
                time: 2.,
                value: 0.,
            },
            MotionCurve::Linear {},
        ),
    ]
    .into();
    source = prepare(&source, |builder| builder.create_motion(clip.clone()));
    for _ in 0..2 {
        let bytes = encode_can3(&source, &Default::default()).unwrap().bytes;
        let (mut imported, _) = fixture();
        imported = import_animation(&bytes, &imported).unwrap();
        let actual = &imported.motion(&clip.id).unwrap().tracks[0];
        let expected = &clip.tracks[0];
        assert_eq!(actual.initial.point(), expected.initial.point());
        for (a, b) in actual.segments.iter().zip(expected.segments.iter()) {
            assert_eq!(a.end().point(), b.end().point());
            if let MotionSegment {
                curve:
                    MotionCurve::Bezier {
                        control1, control2, ..
                    },
                ..
            } = a
            {
                let MotionSegment {
                    curve:
                        MotionCurve::Bezier {
                            control1: c1,
                            control2: c2,
                            ..
                        },
                    ..
                } = b
                else {
                    panic!()
                };
                assert_eq!((control1, control2), (c1, c2));
            }
        }
        source = imported;
    }
}

#[test]
fn morph_roundtrip_uses_interpolated_default_pose_and_appearance() {
    use zipzi_core::types::*;
    let (mut source, png) = fixture();
    let mut parameter = source.parameter(PARAM).unwrap().clone();
    parameter.default_value = 0.5;
    source = prepare(&source, |builder| builder.replace_parameter(parameter));
    source = prepare(&source, |builder| {
        builder.create_parameter(Parameter {
            id: uuid(9),
            runtime_id: "GridY".into(),
            name: "Grid Y".into(),
            default_value: 0.25,
            ..Default::default()
        })
    });
    let mut binding = source.binding_for_mesh(MESH).unwrap().clone();
    binding.axes.push(BindingAxis {
        id: Default::default(),
        samples: Default::default(),
        parameter_id: uuid(9),
        keys: vec![-1., 1.],
    });
    binding.keyforms = [-1., 1.]
        .into_iter()
        .flat_map(|y| {
            binding.keyforms.iter().cloned().map(move |mut form| {
                form.keys.push(y);
                form.samples.clear(); // External numeric grid input; derive new coordinates.
                for p in &mut form.positions {
                    p.y += y * 8.;
                }
                form.appearance.multiply = [0.8, 0.8 - y * 0.1, 1.];
                form.appearance.screen = [0.1 + y * 0.1, 0., 0.];
                form
            })
        })
        .collect();
    source = prepare(&source, |builder| builder.replace_binding(binding));
    source = prepare(&source, |builder| {
        builder.create_parameter(Parameter {
            id: uuid(10),
            runtime_id: "Blend".into(),
            name: "Blend".into(),
            kind: ParameterKind::BlendShape,
            minimum: 0.,
            maximum: 1.,
            ..Default::default()
        })
    });
    source = prepare(&source, |builder| {
        builder.create_blend_key_table(BlendShapeKeyTable {
            samples: Default::default(),
            base_sample_id: Default::default(),
            id: uuid(11),
            parameter_id: uuid(10),
            keys: vec![0., 1.],
            base_key_idx: 0,
        })
    });
    source = prepare(&source, |builder| {
        builder.create_blend_binding(BlendShapeBinding {
            constraint_mix: Default::default(),
            id: uuid(12),
            target_id: MESH.into(),
            target_kind: BlendShapeTargetKind::Mesh,
            key_table_id: uuid(11),
            constraint_ids: vec![],
            keyforms: DeltaKeyforms::Mesh(vec![
                DeltaMeshKeyform {
                    positions: vec![Vec2::default(); 3],
                    ..Default::default()
                },
                DeltaMeshKeyform {
                    positions: vec![Vec2::new(10., 0.); 3],
                    opacity: Some(-0.1),
                    multiply: Some([-0.2, 0., 0.]),
                    screen: Some([0., 0.1, 0.]),
                    ..Default::default()
                },
            ]),
        })
    });
    let mut current = source.clone();
    for _ in 0..2 {
        let bytes = encode_cmo3(
            &current,
            &|_: &AssetRecord| Ok(png.clone()),
            &Default::default(),
        )
        .unwrap()
        .bytes;
        current = resolve_images(&import_model(&bytes).unwrap());
        for normal in [-0.5, 0.5, 0.75] {
            for blend in [0., 0.5, 1.] {
                let values = PreviewValues::from([(PARAM.into(), normal), (uuid(10), blend)]);
                let mut before = DrawableFrame::default();
                let mut after = DrawableFrame::default();
                assert!(evaluate_frame_including_hidden(&source, &values, &mut before).is_ok());
                assert!(evaluate_frame_including_hidden(&current, &values, &mut after).is_ok());
                let (a, b) = (&before.drawables[0], &after.drawables[0]);
                assert_eq!(a.positions, b.positions);
                assert!((a.opacity - b.opacity).abs() < 1e-6);
                for (a, b) in a
                    .multiply_color
                    .iter()
                    .zip(b.multiply_color)
                    .chain(a.screen_color.iter().zip(b.screen_color))
                {
                    assert!((a - b).abs() < 1e-6);
                }
            }
        }
    }
}

#[test]
fn expression_source_scene_targets_block_deletion_until_detached() {
    let (mut source, _) = fixture();
    let parameter = uuid(1);
    let part = uuid(2);
    source = prepare(&source, |builder| {
        builder.create_parameter(zipzi_core::Parameter {
            id: parameter.clone(),
            runtime_id: "Unbound".into(),
            name: "Unbound".into(),
            ..Default::default()
        })
    });
    source = prepare(&source, |builder| {
        builder.create_part(zipzi_core::Part {
            id: part.clone(),
            runtime_id: "Part".into(),
            name: "Part".into(),
            ..Default::default()
        })
    });
    let mut scene = initial_scene(100, 8.);
    scene.tracks[0].target = MotionTrackTarget::Property {
        key: zipzi_core::function::PropertyKey::Parameter {
            parameter: parameter.clone(),
        },
    };
    let mut setup = scene.tracks[0].clone();
    setup.id = uuid(110);
    setup.initial.id = uuid(111);
    setup.target = MotionTrackTarget::Property {
        key: zipzi_core::function::PropertyKey::PartOpacity { part: part.clone() },
    };
    scene.tracks.push(setup);
    let mut imported = source.clone();
    source = prepare(&source, |builder| builder.create_motion(scene));
    imported = import_animation(
        &encode_can3(&source, &Default::default()).unwrap().bytes,
        &imported,
    )
    .unwrap();
    let mut expression = imported.expression(&uuid(100)).unwrap().clone();
    // The source scene still refers to this parameter after its runtime entry is removed.
    expression.entries.clear();
    imported = prepare(&imported, |builder| {
        builder.replace_expression(expression.clone())
    });
    for target in [&parameter, &part] {
        assert!(!imported.references_to(target).is_empty());
        let identity = imported.content_id();
        let mut candidate = imported.builder();
        if target == &parameter {
            candidate.remove_parameter(target).unwrap();
        } else {
            candidate.remove_part(target).unwrap();
        }
        assert!(candidate.freeze().is_err(), "referenced object was removed");
        assert_eq!(imported.content_id(), identity);
        assert!(imported.builder().freeze().is_ok());
    }
    expression.source_scene = None;
    imported = prepare(&imported, |builder| builder.replace_expression(expression));
    for target in [&parameter, &part] {
        assert!(imported.references_to(target).is_empty());
        imported = prepare(&imported, |builder| {
            if target == &parameter {
                builder.remove_parameter(target)
            } else {
                builder.remove_part(target)
            }
        });
    }
    assert!(imported.builder().freeze().is_ok());
}

fn external_motion_groups(
    groups: &[zipzi_core::document::MotionGroup],
) -> Vec<zipzi_core::document::MotionGroup> {
    let mut groups = groups.to_vec();
    for group in &mut groups {
        group.id.clear();
        for entry in &mut group.entries {
            entry.id.clear();
        }
    }
    groups
}

#[test]
fn host_workspace_refuses_model_and_animation_before_expansion() {
    let (source, png) = fixture();
    let model = encode_cmo3(
        &source,
        &|_: &zipzi_core::state::AssetRecord| Ok(png.clone()),
        &Default::default(),
    )
    .unwrap();
    let animation = encode_can3(&source, &Default::default()).unwrap();
    assert!(import_model_with_budget(&model.bytes, 64).is_err());
    assert!(animation_model_paths_with_budget(&animation.bytes, 64).is_err());
    let target = source.clone();
    assert!(import_animation_with_budget(&animation.bytes, &target, 64).is_err());
    assert_eq!(target.content_id(), source.content_id());
    assert!(import_model_with_budget(&model.bytes, 512 << 20).is_ok());
    assert!(animation_model_paths_with_budget(&animation.bytes, 512 << 20).is_ok());
}

#[test]
fn imported_deformers_do_not_invent_original_shapes() {
    let (mut source, assets) = fixture();
    for (id, parent, data) in [
        (
            uuid(900),
            None,
            zipzi_core::TransformData::Rotation(Default::default()),
        ),
        (
            uuid(901),
            Some(uuid(900).into()),
            zipzi_core::TransformData::Warp(zipzi_core::WarpTransform {
                rows: 1,
                columns: 1,
                quad: false,
                bezier: None,
                points: vec![
                    zipzi_core::Vec2::new(0., 0.),
                    zipzi_core::Vec2::new(1., 0.),
                    zipzi_core::Vec2::new(0., 1.),
                    zipzi_core::Vec2::new(1., 1.),
                ],
            }),
        ),
    ] {
        source = prepare(&source, |builder| {
            builder.create_transform(zipzi_core::Transform {
                runtime_id: id.clone(),
                id,
                parent_id: parent,
                data,
                ..Default::default()
            })
        });
    }
    let points = source
        .transform(&uuid(901))
        .unwrap()
        .warp()
        .unwrap()
        .points
        .clone();
    source = prepare(&source, |builder| {
        builder.create_scene_binding(zipzi_core::SceneBinding {
            id: uuid(902),
            axes: vec![zipzi_core::BindingAxis::new(PARAM, vec![-1., 1.])],
            track: zipzi_core::SceneTrack::Warp {
                target_id: uuid(901).into(),
                keyforms: [-1., 1.]
                    .into_iter()
                    .map(|v| zipzi_core::WarpKeyform {
                        keys: vec![v],
                        positions: points.clone(),
                        ..Default::default()
                    })
                    .collect(),
            },
        })
    });
    let artifact = encode_cmo3(
        &source,
        &|_: &zipzi_core::state::AssetRecord| Ok(assets.clone()),
        &Default::default(),
    )
    .unwrap();
    let imported = import_model(&artifact.bytes).unwrap().document;
    assert_eq!(
        imported.transform_order().len(),
        source.transform_order().len()
    );
    for id in imported.transform_order() {
        assert!(
            imported.transform(id).unwrap().original_shape.is_none(),
            "{id}"
        );
    }
}
