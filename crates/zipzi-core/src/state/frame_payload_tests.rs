use super::*;
use crate::{
    skeleton::{BoneChannel, BoneLocal},
    ShapeSamples, ShapeValue, WarpShape,
};

fn shape_cell(
    binding: &SceneBinding,
    index: usize,
    field: &str,
    value: ShapeValue,
) -> SceneKeyform {
    let samples = crate::function::GridLayout::new(&binding.axes)
        .sample_ids(index)
        .unwrap();
    let key = binding.track.properties().unwrap().property(field).unwrap();
    SceneKeyform::Property {
        samples,
        key,
        value,
    }
}
fn lattice(binding: &SceneBinding, index: usize) -> WarpShape {
    (*binding.track.properties().unwrap().lattices().unwrap()[index]).clone()
}

use zipzi_contract::authoring::MeshCellEdit;
fn cell(binding: &MeshBinding, slot: usize, value: MeshCellValue) -> MeshCellEdit {
    MeshCellEdit {
        samples: crate::function::GridLayout::new(&binding.axes)
            .sample_ids(slot)
            .unwrap(),
        value,
    }
}
fn opacity(value: f32) -> MeshCellValue {
    MeshCellValue::Scalar {
        channel: crate::document::MeshAppearanceChannel::Opacity,
        value,
    }
}
fn changed(binding: &MeshBinding, slot: usize, edit: impl FnOnce(&mut Vec<Vec2>)) -> MeshCellEdit {
    let mut positions = binding.columns.positions(slot).unwrap().to_vec();
    edit(&mut positions);
    cell(binding, slot, MeshCellValue::Positions { positions })
}
use crate::evaluation::{DrawableFrame, FrameEvaluator, PreviewValues};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}

// Both deformers affect the mesh, so stale prepared parent/selection data changes
// observable geometry. Bound and unbound variants exercise both base and keyforms.
fn fixture(bound: bool) -> DocumentState {
    let points = vec![
        Vec2::new(0., 0.),
        Vec2::new(10., 0.),
        Vec2::new(0., 10.),
        Vec2::new(10., 10.),
    ];
    let mut input = OwnedDocument {
        id: id(1),
        assets: vec![AssetRecord {
            id: id(2),
            name: "image".into(),
            content: AssetContent::Image {
                resource: ResourceKey::new(),
                width: 1,
                height: 1,
            },
        }],
        parameters: vec![Parameter {
            id: id(3),
            runtime_id: "parameter".into(),
            minimum: 0.,
            maximum: 1.,
            default_value: 0.,
            ..Default::default()
        }],
        skeletal: crate::skeleton::SkeletalRecords {
            bones: vec![crate::skeleton::BoneRecord {
                part_id: None,
                skin_required: false,
                display: None,
                bone: crate::skeleton::Bone {
                    id: id(4),
                    runtime_id: "joint".into(),
                    inherit: crate::skeleton::Inherit::Direction,
                    part_visibility: true,
                    ..Default::default()
                },
            }],
            ..Default::default()
        },
        transforms: vec![Transform {
            id: id(5),
            runtime_id: "warp".into(),
            parent_id: crate::SpaceParentId::bone(id(4)),
            warp: crate::WarpTransform {
                rows: 1,
                columns: 1,
                quad: true,
                points: points.clone(),
                bezier: None,
            },
            ..Default::default()
        }],
        meshes: vec![Mesh {
            id: id(6),
            runtime_id: "mesh".into(),
            texture_asset_id: id(2).into(),
            parent_id: crate::SpaceParentId::warp(id(5)),
            vertex_ids: vec![0, 1, 2],
            base_positions: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
            uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
            triangles: vec![[0, 1, 2]],
            ..Default::default()
        }],
        physics: Some(Arc::new(PhysicsAsset::empty(id(10)))),
        ..Default::default()
    };
    if bound {
        input.bindings.push(MeshBinding {
            id: id(7),
            mesh_id: id(6),
            axes: vec![BindingAxis::new(id(3), vec![0., 1.])],
            columns: [0., 1.]
                .map(|_| {
                    (
                        input.meshes[0].base_positions.clone(),
                        Default::default(),
                        None,
                    )
                })
                .into_iter()
                .collect(),
        });
        input.scene_bindings = vec![
            SceneBinding {
                id: id(8),
                axes: vec![BindingAxis::new(id(3), vec![0., 1.])],
                track: SceneTrack::Properties(ShapeSamples::uniform_bone(
                    id(4),
                    &[0., 20.].map(|rotation| BoneLocal {
                        rotation,
                        ..Default::default()
                    }),
                )),
            },
            SceneBinding {
                id: id(9),
                axes: vec![BindingAxis::new(id(3), vec![0., 1.])],
                track: SceneTrack::Properties(ShapeSamples::warp(
                    id(5),
                    1,
                    1,
                    (0..2).map(|_| {
                        (
                            WarpShape {
                                positions: points.clone(),
                                bezier: None,
                            },
                            Default::default(),
                        )
                    }),
                )),
            },
        ];
    }
    DocumentState::from_owned(input).unwrap()
}

#[test]
fn combined_parameter_sets_share_layout_without_reusing_occupied_ids() {
    let base = fixture(true);
    let mut display = base.display_info().clone();
    display.combined_parameters = Some(vec![CdiCombinedSet {
        id: id(20),
        members: vec![ReferenceEntry {
            id: id(21),
            target: CdiParameterRef::Resolved {
                parameter_id: id(3),
            },
        }],
    }]);
    let mut builder = base.builder();
    builder.set_display_info(display.clone()).unwrap();
    assert!(builder.validate_metadata_payload().unwrap());
    let full = freeze_full(builder.clone()).unwrap();
    let linked = builder.freeze().unwrap().state;
    assert!(Arc::ptr_eq(&base.read_cache, &linked.read_cache));
    assert_eq!(linked.display_info(), full.display_info());

    display.combined_parameters.as_mut().unwrap()[0].members[0].id = id(6);
    let mut builder = base.builder();
    builder.set_display_info(display).unwrap();
    assert!(!builder.validate_metadata_payload().unwrap());
    assert_eq!(builder.freeze().unwrap_err().code, "DUPLICATE_ID");
}

#[test]
fn expression_and_pose_metadata_share_layout_and_validate_changed_fields() {
    let mut builder = fixture(true).builder();
    builder
        .edit_expression(ExpressionEdit::Create {
            id: id(30),
            name: "Expression".into(),
        })
        .unwrap();
    builder
        .edit_expression(ExpressionEdit::CreateEntry {
            owner: id(30),
            id: id(31),
            before: None,
        })
        .unwrap();
    builder
        .edit_pose(PoseEdit::CreateGroup {
            pose_id: id(32),
            id: id(33),
            name: "Pose group".into(),
            before: None,
        })
        .unwrap();
    let base = builder.freeze().unwrap().state;

    let mut expression = base.expression(&id(30)).unwrap().clone();
    expression.entries[0].value = 0.5;
    let mut builder = base.builder();
    builder.replace_expression(expression.clone()).unwrap();
    assert!(builder.validate_metadata_payload().unwrap());
    let full = freeze_full(builder.clone()).unwrap();
    let actual = builder.freeze().unwrap().state;
    assert!(Arc::ptr_eq(&base.read_cache, &actual.read_cache));
    assert_eq!(actual.expression(&id(30)), full.expression(&id(30)));
    expression.entries[0].value = f32::NAN;
    let mut builder = base.builder();
    builder.replace_expression(expression).unwrap();
    assert_eq!(
        builder.validate_metadata_payload().unwrap_err().code,
        "INVALID_EXPRESSION_VALUE"
    );

    let mut pose = base.pose().as_deref().unwrap().clone();
    pose.fade_in = Some(0.5);
    pose.groups[0].name = "Renamed group".into();
    let mut builder = base.builder();
    builder.set_pose(Some(Arc::new(pose.clone()))).unwrap();
    assert!(builder.validate_metadata_payload().unwrap());
    let full = freeze_full(builder.clone()).unwrap();
    let actual = builder.freeze().unwrap().state;
    assert!(Arc::ptr_eq(&base.read_cache, &actual.read_cache));
    assert_eq!(actual.pose(), full.pose());
    pose.groups[0].name = "\0".into();
    let mut builder = base.builder();
    builder.set_pose(Some(Arc::new(pose))).unwrap();
    assert_eq!(
        builder.validate_metadata_payload().unwrap_err().code,
        "INVALID_POSE_GROUP_NAME"
    );
}

#[test]
fn unchanged_binding_payloads_are_not_revalidated_for_unrelated_edits() {
    use crate::model_validation::bindings::take_validation_counts;
    for edit in [
        (|b: &mut DocumentBuilder| {
            let mut mesh = b.mesh(&id(6)).unwrap().clone();
            mesh.name = "Renamed".into();
            b.replace_mesh(mesh)
        }) as fn(&mut DocumentBuilder) -> Result<(), Status>,
        |b| {
            let mut parameter = b.parameter(&id(3)).unwrap().clone();
            parameter.default_value = 0.5;
            b.replace_parameter(parameter)
        },
        |b| {
            b.create_parameter(Parameter {
                id: id(40),
                runtime_id: "unrelated".into(),
                minimum: 0.,
                maximum: 1.,
                ..Default::default()
            })
        },
    ] {
        let base = fixture(true);
        take_validation_counts();
        let mut builder = base.builder();
        edit(&mut builder).unwrap();
        let state = builder.freeze().unwrap().state;
        assert_eq!(take_validation_counts(), (0, 0));
        let mut old = FrameEvaluator::default();
        let mut new = FrameEvaluator::default();
        let before = frame(&mut old, &base, 0.5);
        let after = frame(&mut new, &state, 0.5);
        assert_eq!(before.drawables, after.drawables);
        assert_eq!(before.deformers, after.deformers);
    }
}

#[test]
fn metadata_edits_share_warm_evaluation_without_skipping_invalid_defaults() {
    let base = fixture(true);
    let expected = frame(&mut FrameEvaluator::default(), &base, 0.5);
    let mut builder = base.builder();
    let mut mesh = builder.mesh(&id(6)).unwrap().clone();
    mesh.name = "Renamed mesh".into();
    builder.replace_mesh(mesh).unwrap();
    let mut transform = builder.transform(&id(5)).unwrap().clone();
    transform.name = "Renamed warp".into();
    builder.replace_transform(transform).unwrap();
    let mut parameter = builder.parameter(&id(3)).unwrap().clone();
    parameter.default_value = 0.5;
    builder.replace_parameter(parameter).unwrap();
    assert!(builder.validate_metadata_payload().unwrap());
    let full = freeze_full(builder.clone()).unwrap();
    let edited = builder.freeze().unwrap().state;
    assert!(Arc::ptr_eq(&base.read_cache, &edited.read_cache));
    assert_eq!(
        frame(&mut FrameEvaluator::default(), &edited, 0.5),
        expected
    );
    assert_eq!(frame(&mut FrameEvaluator::default(), &full, 0.5), expected);
    assert_eq!(edited.parameter(&id(3)).unwrap().default_value, 0.5);
    assert_eq!(edited.mesh(&id(6)).unwrap().name, "Renamed mesh");
    let mut evaluator = FrameEvaluator::default();
    let mut output = DrawableFrame::default();
    assert!(evaluator
        .evaluate(&base, &PreviewValues::default(), &mut output)
        .is_ok());
    assert!(evaluator
        .evaluate(&edited, &PreviewValues::default(), &mut output)
        .is_ok());
    assert_eq!(output.drawables, expected.drawables);
    for value in [f32::NAN, -1., 2.] {
        let mut builder = base.builder();
        let mut parameter = builder.parameter(&id(3)).unwrap().clone();
        parameter.default_value = value;
        assert!(builder
            .replace_parameter(parameter)
            .and_then(|_| builder.freeze())
            .is_err());
    }
    // Mixing a label with a structural/reference edit must still validate the graph.
    let mut builder = base.builder();
    let mut mesh = builder.mesh(&id(6)).unwrap().clone();
    mesh.name = "Renamed".into();
    mesh.texture_asset_id = id(99).into();
    builder.replace_mesh(mesh).unwrap();
    assert!(!builder.validate_metadata_payload().unwrap());
    assert!(builder.freeze().is_err());
}

#[test]
fn editor_state_only_shares_layout_and_still_validates_its_references() {
    let base = fixture(true);
    let mut evaluator = FrameEvaluator::default();
    let before = frame(&mut evaluator, &base, 0.5);
    let mut state = base.editor_state().clone();
    state.objects.entry(id(6)).or_default().hidden_in_editor = true;
    let mut builder = base.builder();
    builder.set_editor_state(state.clone()).unwrap();
    let full = freeze_full(builder.clone()).unwrap();
    let edited = builder.freeze().unwrap();
    assert!(edited.writes.root_changed(RootDomain::EditorState));
    assert!(!edited.writes.animation_inputs_changed());
    assert_eq!(edited.state.editor_state(), full.editor_state());
    assert_eq!(edited.state.frame_input_id(), base.frame_input_id());
    assert_eq!(
        edited.state.evaluation_layout_id(),
        base.evaluation_layout_id()
    );
    assert!(Arc::ptr_eq(&edited.state.read_cache, &base.read_cache));
    assert_eq!(frame(&mut evaluator, &edited.state, 0.5), before);

    let mut invalid = base.builder();
    state.objects.entry(id(99)).or_default().locked = true;
    invalid.set_editor_state(state).unwrap();
    assert_eq!(invalid.freeze().unwrap_err().code, "INVALID_EDITOR_STATE");

    // A batch that also changes a scene reference still needs graph validation.
    let mut mixed = edited.state.builder();
    mixed.set_editor_state(base.editor_state().clone()).unwrap();
    let mut mesh = mixed.mesh(&id(6)).unwrap().clone();
    mesh.texture_asset_id = id(99).into();
    mixed.replace_mesh(mesh).unwrap();
    assert!(!mixed.validate_metadata_payload().unwrap());
    assert!(mixed.freeze().is_err());
}

#[test]
fn cached_binding_validation_is_invalidated_by_domains_targets_and_ownership() {
    use crate::model_validation::bindings::take_validation_counts;
    let base = fixture(true);
    for edit in [
        (|b: &mut DocumentBuilder| {
            let mut parameter = b.parameter(&id(3)).unwrap().clone();
            parameter.maximum = 0.75;
            b.replace_parameter(parameter)
        }) as fn(&mut DocumentBuilder) -> Result<(), Status>,
        |b| b.remove_parameter(&id(3)),
        |b| {
            let mut mesh = b.mesh(&id(6)).unwrap().clone();
            mesh.vertex_ids.pop();
            mesh.base_positions.pop();
            mesh.uvs.pop();
            mesh.triangles.clear();
            b.replace_mesh(mesh)
        },
        |b| {
            let mut binding = b.binding(&id(7)).unwrap().clone();
            binding.id = id(40);
            binding.axes[0].id = id(41);
            for (index, sample) in binding.axes[0].samples.iter_mut().enumerate() {
                sample.id = id(42 + index as u32);
            }
            b.create_binding(binding)
        },
    ] {
        let mut builder = base.builder();
        edit(&mut builder).unwrap();
        take_validation_counts();
        let error = builder.freeze().unwrap_err();
        assert!(
            matches!(
                error.code.as_str(),
                "INVALID_KEYS" | "MISSING_PARAMETER" | "INVALID_LENGTH" | "BINDING_CONFLICT"
            ),
            "{error:?}"
        );
        let counts = take_validation_counts();
        // Missing references / duplicate ownership can be rejected during
        // identity admission or normalization before payload validation.
        if matches!(error.code.as_str(), "INVALID_KEYS" | "INVALID_LENGTH") {
            assert!(counts.0 > 0);
        }
    }
    let mut builder = base.builder();
    let mut warp = builder.transform(&id(5)).unwrap().clone();
    let grid = &mut warp.warp;
    grid.columns = 2;
    grid.points = vec![
        Vec2::new(0., 0.),
        Vec2::new(5., 0.),
        Vec2::new(10., 0.),
        Vec2::new(0., 10.),
        Vec2::new(5., 10.),
        Vec2::new(10., 10.),
    ];
    builder.replace_transform(warp).unwrap();
    take_validation_counts();
    assert_eq!(
        builder.freeze().unwrap_err().code,
        "INCOMPATIBLE_WARP_LAYOUT"
    );
    assert!(take_validation_counts().1 > 0);
}

/// Independent oracle: deliberately bypass payload admission and validation reuse.
fn freeze_full(mut builder: DocumentBuilder) -> Result<DocumentState, Status> {
    builder.normalize_touched()?;
    builder.content.validate(&builder.base.content)?;
    builder.finish_scene_initializations()?;
    builder.content.validate(&builder.base.content)?;
    builder.validation = CandidateValidation::Validated(EvaluationReuse::Rebuild);
    Ok(builder.freeze()?.state)
}

#[test]
fn mesh_draw_order_updates_bounds_and_reuses_layout_for_base_and_keyforms() {
    for bound in [false, true] {
        let base = fixture(bound);
        let mesh_id = id(6);
        let mut builder = base.builder();
        let keyform = bound.then(|| {
            let binding = base.binding_for_mesh(&mesh_id).unwrap();
            (
                binding.id.clone(),
                crate::function::GridLayout::new(&binding.axes)
                    .sample_ids(1)
                    .unwrap(),
            )
        });
        builder
            .patch_property(PropertyPatch::Mesh {
                id: mesh_id.clone(),
                keyform: keyform.clone(),
                appearance: Appearance::default(),
                draw_order: Some(-420.),
            })
            .unwrap();
        let full = freeze_full(builder.clone()).unwrap();
        let fast = builder.freeze().unwrap().state;
        assert_eq!(fast.evaluation_layout_id(), base.evaluation_layout_id());
        assert_eq!(fast.canvas_topology_id(), base.canvas_topology_id());
        assert_ne!(fast.frame_input_id(), base.frame_input_id());
        assert!(crate::draw_order::resolved_groups(&fast)
            .iter()
            .any(|g| g.min_order == -420));
        let mut evaluator = FrameEvaluator::default();
        for value in [0., 0.5, 1.] {
            assert_eq!(
                frame(&mut evaluator, &fast, value),
                frame(&mut FrameEvaluator::default(), &full, value)
            );
        }
        assert_eq!(
            frame(&mut evaluator, &fast, 1.).drawables[0].draw_order,
            -420
        );
        assert_ne!(
            frame(&mut evaluator, &base, 1.).drawables[0].draw_order,
            -420
        );

        let mut invalid = base.builder();
        let result = invalid.patch_property(PropertyPatch::Mesh {
            id: mesh_id,
            keyform,
            appearance: Appearance::default(),
            draw_order: Some(f32::NAN),
        });
        assert_eq!(
            result
                .and_then(|()| invalid.freeze().map(|_| ()))
                .unwrap_err()
                .code,
            "INVALID_DRAW_ORDER",
        );
    }
}

#[test]
fn draw_order_preparation_survives_a_keyform_edit_across_batch_boundaries() {
    for warm in [false, true] {
        let mut b = fixture(true).builder();
        let mut first = b.mesh(&id(6)).unwrap().clone();
        first.draw_order = Some(0.);
        b.replace_mesh(first.clone()).unwrap();
        b.create_mesh(Mesh {
            id: id(11),
            runtime_id: "second".into(),
            draw_order: Some(1.),
            ..first
        })
        .unwrap();
        let base = b.freeze().unwrap().state;
        let mut evaluator = FrameEvaluator::default();
        let old = warm.then(|| frame(&mut evaluator, &base, 1.));
        let render_order = |frame: &DrawableFrame| {
            frame
                .drawables
                .iter()
                .map(|d| d.render_order)
                .collect::<Vec<_>>()
        };

        for boundary in ["same candidate", "published snapshot", "preview"] {
            let mut b = base.builder();
            b.set_mesh_cell(
                &id(7),
                cell(
                    b.binding(&id(7)).unwrap(),
                    1,
                    MeshCellValue::Order { value: Some(420.) },
                ),
            )
            .unwrap();
            b.validate_candidate().unwrap();
            assert!(matches!(
                b.validation,
                CandidateValidation::Validated(EvaluationReuse::DrawOrder(_))
            ));
            match boundary {
                "published snapshot" => b = b.freeze().unwrap().state.builder(),
                "preview" => assert_eq!(
                    render_order(&frame(&mut evaluator, &b.preview().unwrap(), 1.)),
                    [1, 0]
                ),
                _ => {}
            }
            b.set_mesh_cell(
                &id(7),
                changed(b.binding(&id(7)).unwrap(), 1, |p| p[0].x += 0.125),
            )
            .unwrap();
            let expected = freeze_full(b.clone()).unwrap();
            let actual = b.freeze().unwrap().state;
            assert_eq!(
                actual.binding(&id(7)),
                expected.binding(&id(7)),
                "{boundary}"
            );
            assert_eq!(
                actual.evaluation_layout_id(),
                base.evaluation_layout_id(),
                "{boundary}"
            );
            let expected = frame(&mut FrameEvaluator::default(), &expected, 1.);
            for _ in 0..2 {
                let actual = frame(&mut evaluator, &actual, 1.);
                assert_eq!(render_order(&actual), [1, 0], "{boundary}");
                assert_eq!(
                    actual
                        .drawables
                        .iter()
                        .map(|d| d.draw_order)
                        .collect::<Vec<_>>(),
                    [420, 1]
                );
                assert_eq!(actual, expected, "{boundary}");
            }
        }
        let restored = frame(&mut evaluator, &base, 1.);
        assert_eq!(render_order(&restored), [0, 1]);
        if let Some(old) = old {
            assert_eq!(restored, old);
        }
    }
}

#[test]
fn mesh_bind_positions_share_preparation_and_keep_packed_deform_order() {
    use crate::skeleton::{
        Bone, BoneInfluence, BoneLocal, MeshSkinInfluence, MeshSkinVertex, MeshSkinning,
        RigPoseChannels, RigPoseInput, Skeleton,
    };
    let mut builder = fixture(false).builder();
    builder
        .create_part(Part {
            id: id(30),
            runtime_id: "rig".into(),
            ..Default::default()
        })
        .unwrap();
    builder
        .admit_imported_skeleton(
            id(30).into(),
            Skeleton {
                bones: vec![Bone {
                    id: id(31),
                    name: "root".into(),
                    parent_id: None,
                    setup: BoneLocal {
                        x: 10.,
                        ..Default::default()
                    },
                    length: 1.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Default::default(),
                    ..Default::default()
                }],
                ..Default::default()
            },
        )
        .unwrap();
    let mut mesh = builder.mesh(&id(6)).unwrap().clone();
    mesh.part_id = id(30);
    mesh.parent_id = None;
    // Author order of bind records differs from geometry order. Each vertex
    // also has two distinct influences from the same bone.
    mesh.skinning = Some(Arc::new(MeshSkinning {
        reference: None,
        vertices: mesh
            .vertex_ids
            .iter()
            .zip(&mesh.base_positions)
            .rev()
            .map(|(&vertex_id, &local)| MeshSkinVertex {
                vertex_id,
                influences: [(7, 0.25), (3, 0.75)]
                    .map(|(id, weight)| MeshSkinInfluence {
                        id,
                        bind: BoneInfluence {
                            bone_id: self::id(31),
                            local,
                            weight,
                        },
                    })
                    .into(),
            })
            .collect(),
    }));
    builder.replace_mesh(mesh).unwrap();
    let base = builder.freeze().unwrap().state;
    let mut evaluator = FrameEvaluator::default();
    let channels = RigPoseChannels {
        deforms: [(id(6), vec![0., 0., 0., 0., 4., 0., 0., 0., 0., 0., 0., 0.])].into(),
        ..Default::default()
    };
    let pose = RigPoseInput {
        channels: Some(&channels),
        ..Default::default()
    };
    let mut posed_x = |document: &DocumentState, pose: RigPoseInput| {
        let mut frame = DrawableFrame::default();
        assert!(evaluator
            .evaluate_rig(document, &Default::default(), pose, &mut frame)
            .is_ok());
        frame.drawables[0]
            .positions
            .iter()
            .map(|p| p.x)
            .collect::<Vec<_>>()
    };
    let baseline = posed_x(&base, pose);
    assert_eq!(baseline, vec![10., 12., 10.]);

    let mut builder = base.builder();
    let mut changed = base.mesh(&id(6)).unwrap().clone();
    changed.base_positions[1].x += 2.;
    let skin = Arc::make_mut(changed.skinning.as_mut().unwrap());
    assert_eq!(skin.vertices[1].vertex_id, 1);
    for i in &mut skin.vertices[1].influences {
        i.bind.local.x += 2.;
    }
    builder.replace_mesh(changed.clone()).unwrap();
    let full = freeze_full(builder.clone()).unwrap();
    let fast = builder.freeze().unwrap().state;
    assert!(Arc::ptr_eq(&base.read_cache, &fast.read_cache));
    assert_ne!(base.frame_input_id(), fast.frame_input_id());
    assert_eq!(fast.canvas_topology_id(), base.canvas_topology_id());
    assert_eq!(posed_x(&fast, pose), vec![10., 14., 10.]);
    assert_eq!(posed_x(&fast, pose), posed_x(&full, pose));
    assert_eq!(posed_x(&base, pose), baseline);

    // No deform offsets: the retained layout must read the edited snapshot's
    // bind points, while the fully rebuilt layout can use its own packed copy.
    assert_eq!(posed_x(&base, Default::default()), vec![10., 11., 10.]);
    assert_eq!(posed_x(&fast, Default::default()), vec![10., 13., 10.]);
    assert_eq!(
        posed_x(&fast, Default::default()),
        posed_x(&full, Default::default())
    );

    let mut non_finite = changed.clone();
    Arc::make_mut(non_finite.skinning.as_mut().unwrap()).vertices[1].influences[0]
        .bind
        .local
        .x = f32::INFINITY;
    let mut builder = base.builder();
    builder.replace_mesh(non_finite).unwrap();
    assert_eq!(
        freeze_full(builder.clone()).unwrap_err(),
        builder.freeze().unwrap_err()
    );

    for (reorder, weight, shares_layout) in
        [(false, 0.5, true), (false, 0., false), (true, 0.25, false)]
    {
        let mut rebuilt = changed.clone();
        let skin = Arc::make_mut(rebuilt.skinning.as_mut().unwrap());
        if reorder {
            skin.vertices[1].influences.swap(0, 1);
        } else {
            skin.vertices[1].influences[0].bind.weight = weight;
        }
        let mut builder = base.builder();
        builder.replace_mesh(rebuilt).unwrap();
        let full = freeze_full(builder.clone()).unwrap();
        let next = builder.freeze().unwrap().state;
        assert_eq!(
            base.evaluation_layout_id() == next.evaluation_layout_id(),
            shares_layout
        );
        assert_eq!(
            posed_x(&next, Default::default()),
            posed_x(&full, Default::default())
        );
        assert_eq!(posed_x(&next, pose), posed_x(&full, pose));
    }
}

#[test]
fn bone_setup_edits_match_full_validation_in_constrained_and_animated_poses() {
    use crate::skeleton::{
        Bone, BoneLocal, ConstraintChannel, ConstraintKind, Inherit, RigConstraint, RigPoseInput,
        Skeleton,
    };

    let mut builder = fixture(false).builder();
    builder
        .create_part(Part {
            id: id(30),
            runtime_id: "rig".into(),
            ..Default::default()
        })
        .unwrap();
    let bone = |n, parent, x, y| Bone {
        id: id(n),
        name: format!("bone{n}"),
        parent_id: (Option::<String>::from(parent)).map(crate::SpaceParentId::Bone),
        length: 5.,
        surface_anchor: None,
        motion_space: None,
        inherit: Inherit::Normal,
        setup: BoneLocal {
            x,
            y,
            ..Default::default()
        },
        ..Default::default()
    };
    builder
        .admit_imported_skeleton(
            id(30).into(),
            Skeleton {
                bones: vec![
                    bone(32, Some(id(31)), 5., 0.),
                    bone(31, None, 0., 0.),
                    bone(33, None, 20., 10.),
                ],
                constraints: vec![RigConstraint {
                    id: id(34),
                    name: "aim".into(),
                    target: id(33),
                    bones: vec![id(32)],
                    kind: ConstraintKind::Ik {
                        scale_y: Default::default(),
                    },
                    globals: vec![],
                    setup: [(ConstraintChannel::Stretch, 1.)].into(),
                    skin_required: false,
                    legacy_spine_42: false,
                }],
                ..Default::default()
            },
        )
        .unwrap();
    let mut mesh = builder.mesh(&id(6)).unwrap().clone();
    mesh.part_id = id(30);
    mesh.parent_id = Some(crate::SpaceParentId::Bone(id(32)));
    builder.replace_mesh(mesh).unwrap();
    let base = builder.freeze().unwrap().state;
    let baseline = frame(&mut FrameEvaluator::default(), &base, 0.5);

    let mut document = base.builder();
    let mut evaluator = FrameEvaluator::default();
    for step in 1..=3 {
        let mut root = document.bone(&id(31)).unwrap().clone();
        root.setup = BoneLocal {
            x: step as f64,
            rotation: 15.,
            scale_x: -0.5,
            shear_y: 4.,
            ..root.setup
        };
        document.replace_bone(root, None).unwrap();
        let mut child = document.bone(&id(32)).unwrap().clone();
        child.length = step as f32 * 2.;
        document.replace_bone(child, None).unwrap();
        let full = freeze_full(document.clone()).unwrap();
        document.validate_candidate().unwrap();
        let candidate = document.preview().unwrap();
        assert_eq!(candidate.canvas_topology_id(), base.canvas_topology_id());
        assert_ne!(candidate.frame_input_id(), base.frame_input_id());
        assert!(Arc::ptr_eq(
            &candidate.scene_projection(),
            &base.scene_projection()
        ));
        let CandidateValidation::Validated(EvaluationReuse::RigSetup(prepared)) =
            &document.validation
        else {
            panic!("expected prepared rig setup");
        };
        assert!(Arc::ptr_eq(
            prepared.rig.as_ref().unwrap(),
            candidate
                .prepared_evaluation()
                .unwrap()
                .rig
                .as_ref()
                .unwrap(),
        ));
        let updated = frame(&mut evaluator, &candidate, 0.5);
        assert_eq!(updated, frame(&mut FrameEvaluator::default(), &full, 0.5));
        assert_ne!(updated, baseline);
        let mesh = &updated.drawables[0];
        assert!(Arc::ptr_eq(&mesh.indices, &baseline.drawables[0].indices));
        assert!(Arc::ptr_eq(&mesh.uvs, &baseline.drawables[0].uvs));
        let rig = candidate.prepared_rig().unwrap().unwrap();
        let clean = full.prepared_rig().unwrap().unwrap();
        assert!(std::ptr::eq(rig.binding().rig(), candidate.rig().unwrap()));
        assert!(std::ptr::eq(clean.binding().rig(), full.rig().unwrap()));
        assert_eq!(rig.bind_worlds(), clean.bind_worlds());
        // The drag reads unconstrained bind matrices from the live builder.
        // Each iteration changed the bone setup after the previous lookup.
        let bind_worlds = document.bone_bind_worlds().unwrap();
        for (id, expected) in full.bone_order().iter().zip(clean.bind_worlds()) {
            assert_eq!(&bind_worlds[id], expected);
        }
        assert_eq!(rig.setup_worlds(), clean.setup_worlds());
        assert_ne!(rig.bind_worlds(), rig.setup_worlds());
        let mut locals = rig.bone_tree().setup().to_vec();
        locals[2].y -= 7.;
        let pose = RigPoseInput {
            locals: Some(&locals),
            ..Default::default()
        };
        assert_eq!(
            rig.pose_worlds(pose).unwrap(),
            clean.pose_worlds(pose).unwrap()
        );
    }

    // A rename on a sibling snapshot shares evaluation data, but the canvas
    // selection index must show the new label.
    let mut rename = base.builder();
    let mut bone = rename.bone(&id(31)).unwrap().clone();
    bone.name = "new root label".into();
    rename.replace_bone(bone, None).unwrap();
    let renamed = rename.freeze().unwrap().state;
    assert_eq!(renamed.evaluation_layout_id(), base.evaluation_layout_id());
    assert_ne!(renamed.canvas_topology_id(), base.canvas_topology_id());

    let mut mixed = document.mesh(&id(6)).unwrap().clone();
    mixed.parent_id = None;
    document.replace_mesh(mixed).unwrap();
    document.validate_candidate().unwrap();
    assert!(matches!(
        document.validation,
        CandidateValidation::Validated(EvaluationReuse::Rebuild)
    ));
    assert_ne!(
        document.preview().unwrap().canvas_topology_id(),
        base.canvas_topology_id()
    );
    assert_eq!(frame(&mut evaluator, &base, 0.5), baseline);
}

#[test]
fn bone_setup_preview_rejects_non_finite_worlds_from_finite_locals() {
    use crate::skeleton::{Bone, BoneLocal, Inherit};

    let mut builder = fixture(false).builder();
    let part = id(30);
    builder
        .create_part(Part {
            id: part.clone(),
            runtime_id: "chain".into(),
            ..Default::default()
        })
        .unwrap();
    for n in 31..=39 {
        builder
            .create_bone(
                Some(part.clone().into()),
                Bone {
                    id: id(n),
                    name: format!("bone{n}"),
                    parent_id: ((n > 31).then(|| id(n - 1))).map(crate::SpaceParentId::Bone),
                    length: 1.,
                    surface_anchor: None,
                    motion_space: None,
                    inherit: Inherit::Normal,
                    setup: BoneLocal {
                        scale_x: if n < 39 { 1e35 } else { 1. },
                        ..Default::default()
                    },
                    ..Default::default()
                },
            )
            .unwrap();
    }
    let base = builder.freeze().unwrap().state;
    let mut candidate = base.builder();
    let mut tip = candidate.bone(&id(39)).unwrap().clone();
    tip.setup.scale_x = 1e35;
    candidate.replace_bone(tip, None).unwrap();
    let full = freeze_full(candidate.clone()).unwrap_err();
    let fast = candidate.validate_candidate().unwrap_err();
    assert_eq!(fast.code, "INVALID_BONE_POSE");
    assert_eq!(fast, full);
    assert_eq!(candidate.freeze().unwrap_err(), fast);
    assert_eq!(base.bone(&id(39)).unwrap().setup.scale_x, 1.);
}

#[test]
fn admitted_keyform_drags_match_full_validation_and_retain_old_snapshots() {
    let base = fixture(true);
    let original = frame(&mut FrameEvaluator::default(), &base, 0.5);
    let mut builder = base.builder();
    builder.validate_candidate().unwrap();
    for step in 0..12 {
        let b = base.binding(&id(7)).unwrap();
        builder
            .set_mesh_cell(&id(7), changed(b, step % 2, |p| p[0].x = step as f32 * 0.2))
            .unwrap();
        builder
            .set_mesh_cell(&id(7), cell(b, step % 2, opacity(0.3 + step as f32 * 0.05)))
            .unwrap();
        assert!(matches!(
            builder.validation,
            CandidateValidation::Validated(EvaluationReuse::Base)
        ));
        let actual = builder.preview().unwrap();
        let expected = freeze_full(builder.clone()).unwrap();
        assert_eq!(actual.binding(&id(7)), expected.binding(&id(7)));
        for value in [0., 0.35, 1.] {
            assert_eq!(
                frame(&mut FrameEvaluator::default(), &actual, value),
                frame(&mut FrameEvaluator::default(), &expected, value)
            );
        }
        assert_eq!(frame(&mut FrameEvaluator::default(), &base, 0.5), original);
    }
    let frozen = builder.freeze().unwrap();
    assert!(!frozen.writes.is_empty());
}

#[test]
fn admitted_deformer_keyform_drags_match_full_validation() {
    let base = fixture(true);
    let original = frame(&mut FrameEvaluator::default(), &base, 0.5);
    let mut builder = base.builder();
    builder.validate_candidate().unwrap();
    for step in 0..6 {
        let i = step % 2;
        let a = builder.scene_binding(&id(8)).unwrap();
        let p = a
            .track
            .properties()
            .unwrap()
            .bone_local(i, Default::default())
            .unwrap();
        let rotation = shape_cell(
            a,
            i,
            "rotation",
            ShapeValue::Scalar {
                value: p.rotation + step as f32 * 10.,
            },
        );
        let b = builder.scene_binding(&id(9)).unwrap();
        let mut shape = lattice(b, i);
        shape.positions[1].x += step as f32;
        let warp = shape_cell(b, i, "points", ShapeValue::Lattice { shape });
        let mut oracle = builder.clone();
        for (binding, form) in [(id(8), rotation), (id(9), warp)] {
            oracle.validation = CandidateValidation::NeedsValidation;
            oracle.set_scene_keyform(&binding, form.clone()).unwrap();
            builder.set_scene_keyform(&binding, form).unwrap();
            assert!(matches!(
                builder.validation,
                CandidateValidation::Validated(EvaluationReuse::Base)
            ));
        }
        let actual = builder.preview().unwrap();
        let expected = freeze_full(oracle).unwrap();
        for binding in [id(8), id(9)] {
            assert_eq!(
                actual.scene_binding(&binding),
                expected.scene_binding(&binding)
            );
        }
        for value in [0., 0.35, 1.] {
            assert_eq!(
                frame(&mut FrameEvaluator::default(), &actual, value),
                frame(&mut FrameEvaluator::default(), &expected, value)
            );
        }
        assert_eq!(frame(&mut FrameEvaluator::default(), &base, 0.5), original);
    }
}

#[test]
fn admitted_deformer_keyform_edits_preserve_errors_and_recheck_dependencies() {
    let base = fixture(true);
    let scale = shape_cell(
        base.scene_binding(&id(8)).unwrap(),
        0,
        "scale_x",
        ShapeValue::Scalar { value: f32::NAN },
    );
    let b = base.scene_binding(&id(9)).unwrap();
    let mut shape = lattice(b, 0);
    shape.positions.pop();
    let warp = shape_cell(b, 0, "points", ShapeValue::Lattice { shape });
    for (binding, form, code) in [
        (id(8), scale, "INVALID_GRID_VALUE"),
        (
            id(8),
            shape_cell(
                base.scene_binding(&id(8)).unwrap(),
                0,
                "scale_x",
                ShapeValue::Scalar { value: 2. },
            ),
            "SHARED_FUNCTION_SOURCE",
        ),
        (id(9), warp, "INVALID_LENGTH"),
    ] {
        let mut builder = base.builder();
        builder.validate_candidate().unwrap();
        let mut oracle = builder.clone();
        oracle.validation = CandidateValidation::NeedsValidation;
        let expected = oracle
            .set_scene_keyform(&binding, form.clone())
            .unwrap_err();
        let actual = builder.set_scene_keyform(&binding, form).unwrap_err();
        assert_eq!(actual.code, code);
        assert_eq!(actual, expected);
        assert_eq!(builder.freeze().unwrap_err(), expected);
    }

    let mut builder = base.builder();
    builder.validate_candidate().unwrap();
    let mut parameter = builder.parameter(&id(3)).unwrap().clone();
    parameter.maximum = 0.5;
    builder.replace_parameter(parameter).unwrap();
    let form = shape_cell(
        b,
        0,
        "points",
        ShapeValue::Lattice {
            shape: lattice(b, 0),
        },
    );
    assert_eq!(
        builder.set_scene_keyform(&id(9), form).unwrap_err().code,
        "INVALID_KEYS"
    );
}

#[test]
fn admitted_keyform_drag_rejects_bad_payload_and_poisoned_candidates() {
    let base = fixture(true);
    let b = base.binding(&id(7)).unwrap();
    for (form, code) in [
        (
            changed(b, 0, |p| {
                p.pop();
            }),
            "INVALID_LENGTH",
        ),
        (changed(b, 0, |p| p[0].x = f32::NAN), "NON_FINITE"),
        (cell(b, 0, opacity(f32::NAN)), "INVALID_OPACITY"),
        (
            MeshCellEdit {
                samples: vec![id(99)],
                value: opacity(1.),
            },
            "INVALID_KEY_COMBINATION",
        ),
    ] {
        let mut builder = base.builder();
        builder.validate_candidate().unwrap();
        let error = builder.set_mesh_cell(&id(7), form).unwrap_err();
        assert_eq!(error.code, code);
        assert_eq!(builder.freeze().unwrap_err().code, code);
    }
}

#[test]
fn keyform_drag_revalidates_after_dependency_or_draw_order_changes() {
    let base = fixture(true);
    let mut builder = base.builder();
    builder.validate_candidate().unwrap();
    let mut parameter = builder.parameter(&id(3)).unwrap().clone();
    parameter.maximum = 0.5;
    builder.replace_parameter(parameter).unwrap();
    let form = cell(base.binding(&id(7)).unwrap(), 0, opacity(0.2));
    assert_eq!(
        builder.set_mesh_cell(&id(7), form).unwrap_err().code,
        "INVALID_KEYS"
    );

    let mut builder = base.builder();
    builder.validate_candidate().unwrap();
    let form = cell(
        base.binding(&id(7)).unwrap(),
        0,
        MeshCellValue::Order { value: Some(750.) },
    );
    builder.set_mesh_cell(&id(7), form).unwrap();
    assert!(matches!(
        builder.validation,
        CandidateValidation::NeedsValidation
    ));
    let expected = freeze_full(builder.clone()).unwrap();
    let actual = builder.freeze().unwrap().state;
    for value in [0., 0.5, 1.] {
        assert_eq!(
            frame(&mut FrameEvaluator::default(), &actual, value),
            frame(&mut FrameEvaluator::default(), &expected, value)
        );
    }
}

#[test]
fn admitted_keyform_drag_keeps_prior_structural_changes_and_new_layout() {
    let base = fixture(true);
    let mut builder = base.builder();
    let mut mesh = builder.mesh(&id(6)).unwrap().clone();
    mesh.parent_id = crate::SpaceParentId::bone(id(4));
    builder.replace_mesh(mesh).unwrap();
    builder.validate_candidate().unwrap();
    assert!(matches!(
        builder.validation,
        CandidateValidation::Validated(EvaluationReuse::Rebuild)
    ));
    let form = changed(base.binding(&id(7)).unwrap(), 1, |p| p[0].x += 2.);
    builder.set_mesh_cell(&id(7), form).unwrap();
    assert!(matches!(
        builder.validation,
        CandidateValidation::Validated(EvaluationReuse::Rebuild)
    ));
    let expected = freeze_full(builder.clone()).unwrap();
    let actual = builder.freeze().unwrap().state;
    assert_ne!(base.evaluation_layout_id(), actual.evaluation_layout_id());
    for value in [0., 0.5, 1.] {
        assert_eq!(
            frame(&mut FrameEvaluator::default(), &actual, value),
            frame(&mut FrameEvaluator::default(), &expected, value)
        );
    }
}

fn frame(evaluator: &mut FrameEvaluator, state: &DocumentState, value: f32) -> DrawableFrame {
    let values: PreviewValues = [(id(3), value)].into();
    let mut frame = DrawableFrame::default();
    let status = evaluator.evaluate(state, &values, &mut frame);
    assert!(status.is_ok(), "{status:?}");
    frame
}

fn compare_edit(
    bound: bool,
    edit: fn(&mut DocumentBuilder) -> Result<(), Status>,
    shared: bool,
    error: Option<&str>,
) {
    for warm in [false, true] {
        let base = fixture(bound);
        let mut evaluator = FrameEvaluator::default();
        if warm {
            frame(&mut evaluator, &base, 0.5);
            base.ordered_parameter_ids();
            base.binding_for_mesh(&id(6));
            base.warp_binding(&id(5));
        }
        let mut builder = base.builder();
        if let Err(status) = edit(&mut builder) {
            assert_eq!(Some(status.code.as_str()), error);
            assert_eq!(builder.freeze().unwrap_err(), status);
            continue;
        }
        let rig_setup = builder.touched.contains_key(&RecordDomain::Bone);
        if rig_setup {
            assert!(builder.prepare_rig_setup_payload().unwrap().is_some());
        } else if shared {
            match builder.validate_frame_payload() {
                Ok(eligible) => assert!(eligible, "fixture missed the fast path"),
                Err(status) => assert_eq!(Some(status.code.as_str()), error),
            }
        }
        let full = freeze_full(builder.clone());
        let fast = builder.freeze().map(|frozen| frozen.state);
        if let Some(code) = error {
            assert_eq!(fast.unwrap_err().code, code);
            assert_eq!(full.unwrap_err().code, code);
            continue;
        }
        let (fast, full) = (fast.unwrap(), full.unwrap());
        assert_eq!(
            Arc::ptr_eq(&base.read_cache, &fast.read_cache),
            shared && !rig_setup
        );
        assert_eq!(
            base.evaluation_layout_id() == fast.evaluation_layout_id(),
            shared && !rig_setup
        );
        assert!(!Arc::ptr_eq(&base.read_cache, &full.read_cache));
        assert_eq!(fast.bone_order(), full.bone_order());
        if rig_setup {
            assert_eq!(base.canvas_topology_id(), fast.canvas_topology_id());
        }
        for id in fast.bone_order() {
            assert_eq!(fast.bone_record(id), full.bone_record(id));
        }
        assert_eq!(fast.mesh_order(), full.mesh_order());
        assert_eq!(fast.transform_order(), full.transform_order());
        for id in fast.mesh_order() {
            assert_eq!(fast.mesh(id), full.mesh(id));
        }
        for id in fast.transform_order() {
            assert_eq!(fast.transform(id), full.transform(id));
        }
        for id in fast.binding_order() {
            assert_eq!(fast.binding(id), full.binding(id));
        }
        for id in fast.scene_binding_order() {
            assert_eq!(fast.scene_binding(id), full.scene_binding(id));
        }
        assert_eq!(fast.physics(), full.physics());
        assert_eq!(fast.editor_state(), full.editor_state());
        // Reuse one evaluator through edit / undo / redo, including interpolated
        // parameters. The oracle reconstructs caches for the original snapshot.
        let mut cold_base = base.clone();
        cold_base.read_cache = Arc::default();
        for (actual, expected) in [(&fast, &full), (&base, &cold_base), (&fast, &full)] {
            for value in [0., 0.35, 1.] {
                assert_eq!(
                    frame(&mut evaluator, actual, value),
                    frame(&mut FrameEvaluator::default(), expected, value),
                    "warm={warm}, value={value}"
                );
            }
        }
        // Ensure these are observable edits, not vacuous comparisons of empty frames.
        assert_ne!(
            frame(&mut evaluator, &base, 1.),
            frame(&mut evaluator, &fast, 1.)
        );
    }
}

#[test]
fn base_pose_and_appearance_match_full_validation_with_cold_and_warm_caches() {
    for edit in [
        (|b: &mut DocumentBuilder| {
            let mut t = b.bone(&id(4)).unwrap().clone();
            t.setup.rotation = 35.;
            t.setup.appearance.opacity = 0.6;
            b.replace_bone(t, None)
        }) as fn(&mut DocumentBuilder) -> Result<(), Status>,
        |b| {
            let mut t = b.transform(&id(5)).unwrap().clone();
            t.warp.points[0].x += 2.;
            b.replace_transform(t)
        },
        |b| {
            let mut m = b.mesh(&id(6)).unwrap().clone();
            m.base_positions[0].x += 0.2;
            m.appearance.opacity = 0.4;
            b.replace_mesh(m)
        },
    ] {
        compare_edit(false, edit, true, None);
    }
}

#[test]
fn mesh_and_scene_keyforms_match_full_validation_through_snapshot_restoration() {
    for edit in [
        (|b: &mut DocumentBuilder| {
            let mut binding = b.binding(&id(7)).unwrap().clone();
            binding.columns.positions_mut(1).unwrap()[0].x += 0.2;
            Arc::make_mut(binding.columns.components[0].as_mut().unwrap())[1] = 0.4;
            b.replace_binding(binding)
        }) as fn(&mut DocumentBuilder) -> Result<(), Status>,
        |b| {
            let mut binding = b.scene_binding(&id(8)).unwrap().clone();
            let table = binding.track.properties_mut().unwrap();
            for (field, value) in [("rotation", 35.), ("opacity", 0.6)] {
                let key = table.property(field).unwrap();
                table.set(1, &key, ShapeValue::Scalar { value })?;
            }
            b.replace_scene_binding(binding)
        },
        |b| {
            let mut binding = b.scene_binding(&id(9)).unwrap().clone();
            Arc::make_mut(
                &mut binding
                    .track
                    .properties_mut()
                    .unwrap()
                    .lattices_mut()
                    .unwrap()[1],
            )
            .positions[0]
                .x += 2.;
            b.replace_scene_binding(binding)
        },
    ] {
        compare_edit(true, edit, true, None);
    }
}

#[test]
fn structural_edits_rebuild_prepared_inputs() {
    compare_edit(
        false,
        |b| {
            let mut t = b.transform(&id(5)).unwrap().clone();
            t.parent_id = None;
            b.replace_transform(t)?;
            let mut m = b.mesh(&id(6)).unwrap().clone();
            m.uvs[0].x = 0.25;
            b.replace_mesh(m)
        },
        false,
        None,
    );
}

#[test]
fn invalid_payloads_fail_both_validation_paths() {
    compare_edit(
        false,
        |b| {
            let mut t = b.bone(&id(4)).unwrap().clone();
            t.setup.rotation = f32::NAN;
            b.replace_bone(t, None)
        },
        true,
        Some("INVALID_BONE_SETUP"),
    );
    compare_edit(
        true,
        |b| {
            let mut binding = b.scene_binding(&id(9)).unwrap().clone();
            Arc::make_mut(
                &mut binding
                    .track
                    .properties_mut()
                    .unwrap()
                    .lattices_mut()
                    .unwrap()[1],
            )
            .positions
            .pop();
            b.replace_scene_binding(binding)
        },
        true,
        Some("INCOMPATIBLE_WARP_LAYOUT"),
    );
}

#[test]
fn validation_proofs_survive_only_validated_physics_patches() {
    for structural in [false, true] {
        let base = fixture(false);
        let mut b = base.builder();
        if structural {
            let mut mesh = b.mesh(&id(6)).unwrap().clone();
            mesh.uvs[0].x = 0.25;
            b.replace_mesh(mesh).unwrap();
        }
        b.validate_candidate().unwrap();
        let assert_proof = |b: &DocumentBuilder| {
            if structural {
                assert!(matches!(
                    b.validation,
                    CandidateValidation::Validated(EvaluationReuse::Rebuild)
                ));
            } else {
                assert!(matches!(
                    b.validation,
                    CandidateValidation::Validated(EvaluationReuse::Base)
                ));
            }
        };
        assert_proof(&b);
        let mut patch = PhysicsPatch {
            asset_id: id(10),
            asset_changes: vec![PhysicsAssetProperty::Fps(Some(60.))],
            rig: None,
        };
        b.patch_physics(&patch).unwrap();
        assert_proof(&b);
        let full = freeze_full(b.clone()).unwrap();
        let fast = b.clone().freeze().unwrap().state;
        assert_eq!(fast.physics(), full.physics());
        assert_eq!(Arc::ptr_eq(&base.read_cache, &fast.read_cache), !structural);

        patch.asset_changes = vec![PhysicsAssetProperty::Fps(Some(f32::NAN))];
        assert!(b.patch_physics(&patch).is_err());
        assert!(matches!(b.validation, CandidateValidation::NeedsValidation));
        assert!(b.validate_candidate().is_err());
        assert!(b.freeze().is_err());
    }
}

#[test]
fn admitted_bone_keyform_drags_share_layout_and_match_full_validation() {
    let base = {
        let mut builder = fixture(true).builder();
        builder
            .create_part(Part {
                id: id(24),
                runtime_id: "rig".into(),
                ..Default::default()
            })
            .unwrap();
        builder
            .admit_imported_skeleton(
                id(24).into(),
                crate::skeleton::Skeleton {
                    bones: vec![crate::skeleton::Bone {
                        id: id(20),
                        name: "RootBone".into(),
                        parent_id: None,
                        length: 10.,
                        surface_anchor: None,
                        motion_space: None,
                        inherit: crate::skeleton::Inherit::Normal,
                        setup: crate::skeleton::BoneLocal::default(),
                        ..Default::default()
                    }],
                    ..Default::default()
                },
            )
            .unwrap();
        let binding = SceneBinding {
            id: id(21),
            axes: vec![BindingAxis::new(id(3), vec![0., 1.])],
            track: SceneTrack::Properties(ShapeSamples::bone(
                id(20),
                false,
                &BoneChannel::ALL[..7],
                &[0., 30.].map(|rotation| BoneLocal {
                    rotation,
                    ..Default::default()
                }),
            )),
        };
        builder.create_scene_binding(binding).unwrap();
        let state = builder.freeze().unwrap().state;
        state.prepared_evaluation().unwrap();
        state
    };
    let binding = base.scene_binding(&id(21)).unwrap();
    let mut builder = base.builder();
    builder.validate_candidate().unwrap();
    for (field, value) in [
        ("x", ShapeValue::Coordinate { value: 4. }),
        ("y", ShapeValue::Coordinate { value: -2. }),
        ("rotation", ShapeValue::Scalar { value: 45. }),
        ("scale_x", ShapeValue::Scalar { value: 1.25 }),
    ] {
        builder
            .set_scene_keyform(&id(21), shape_cell(binding, 1, field, value))
            .unwrap();
    }
    assert!(matches!(
        builder.validation,
        CandidateValidation::Validated(EvaluationReuse::Base)
    ));
    let expected = freeze_full(builder.clone()).unwrap();
    let actual = builder.freeze().unwrap().state;
    assert_eq!(base.evaluation_layout_id(), actual.evaluation_layout_id());
    assert_eq!(base.canvas_topology_id(), actual.canvas_topology_id());
    for value in [0., 0.5, 1.] {
        assert_eq!(
            frame(&mut FrameEvaluator::default(), &actual, value),
            frame(&mut FrameEvaluator::default(), &expected, value)
        );
    }

    // Even a fresh builder (NeedsValidation) validates bone keyform payload edits with shared layout.
    let mut fresh = base.builder();
    let mut binding = fresh.scene_binding(&id(21)).unwrap().clone();
    let table = binding.track.properties_mut().unwrap();
    let key = table.property("x").unwrap();
    table
        .set(1, &key, ShapeValue::Coordinate { value: 7. })
        .unwrap();
    fresh.replace_scene_binding(binding).unwrap();
    assert!(matches!(
        fresh.validation,
        CandidateValidation::NeedsValidation
    ));
    fresh.validate_candidate().unwrap();
    assert!(matches!(
        fresh.validation,
        CandidateValidation::Validated(EvaluationReuse::Base)
    ));
    let actual = fresh.freeze().unwrap().state;
    assert_eq!(base.evaluation_layout_id(), actual.evaluation_layout_id());
    assert_eq!(base.canvas_topology_id(), actual.canvas_topology_id());

    // An untouched builder from an admitted DocumentState preserves shared layout on
    // set_scene_keyform without first calling validate_candidate or canonicalize_scene_binding.
    let mut untouched = base.builder();
    let original = base.scene_binding(&id(21)).unwrap();
    for (field, value) in [
        ("x", ShapeValue::Coordinate { value: 11. }),
        ("y", ShapeValue::Coordinate { value: -3. }),
        ("rotation", ShapeValue::Scalar { value: 22. }),
        ("scale_x", ShapeValue::Scalar { value: 1.1 }),
    ] {
        untouched
            .set_scene_keyform(&id(21), shape_cell(original, 1, field, value))
            .unwrap();
    }
    assert!(matches!(
        untouched.validation,
        CandidateValidation::Validated(EvaluationReuse::Base)
    ));
    let untouched_expected = freeze_full(untouched.clone()).unwrap();
    let untouched_actual = untouched.freeze().unwrap().state;
    assert_eq!(
        base.evaluation_layout_id(),
        untouched_actual.evaluation_layout_id()
    );
    assert_eq!(
        base.canvas_topology_id(),
        untouched_actual.canvas_topology_id()
    );
    for value in [0., 0.5, 1.] {
        assert_eq!(
            frame(&mut FrameEvaluator::default(), &untouched_actual, value),
            frame(&mut FrameEvaluator::default(), &untouched_expected, value)
        );
    }

    // Non-finite bone keyform payload is rejected immediately.
    let mut bad = base.builder();
    assert_eq!(
        bad.set_scene_keyform(
            &id(21),
            shape_cell(original, 1, "x", ShapeValue::Coordinate { value: f64::NAN }),
        )
        .unwrap_err()
        .code,
        "INVALID_GRID_VALUE"
    );
}

#[test]
fn mesh_function_tracks_same_size_vertex_replacements_and_skips_unrelated_rows() {
    let base = fixture(true);
    let grid = base.mesh_shape_for_target(&id(6)).unwrap();
    let crate::function::Column::Positions { vertex_ids, values } =
        &grid.definition.outputs["positions"]
    else {
        unreachable!()
    };
    assert_eq!(vertex_ids.as_slice(), [0, 1, 2]);
    assert_eq!(
        grid.call.arguments[&grid.definition.axes[0].id]
            .input()
            .unwrap(),
        id(3)
    );
    assert_eq!(grid.definition.outputs.len(), 9);
    let FunctionRecord::Published { view, .. } = base.content.bindings.get(&id(7)).unwrap() else {
        panic!("missing mesh function");
    };
    base.prepared_evaluation().unwrap();
    let mut frame = crate::DrawableFrame::default();
    assert!(crate::evaluate_frame(&base, &Default::default(), &mut frame).is_ok());
    assert!(view.get().is_none());

    let mut changed = base.mesh(&id(6)).unwrap().clone();
    changed.vertex_ids = vec![10, 11, 12];
    changed.triangles = vec![[10, 11, 12]];
    let mut builder = base.builder();
    builder.replace_mesh(changed).unwrap();
    let result = builder.freeze().unwrap();
    let new = result.state.mesh_shape(&id(7)).unwrap();
    assert_eq!(new.call, grid.call);
    let crate::function::Column::Positions {
        vertex_ids: next,
        values: rows,
    } = &new.definition.outputs["positions"]
    else {
        unreachable!()
    };
    assert!(Arc::ptr_eq(rows, values));
    assert_eq!(next.as_slice(), [10, 11, 12]);
    assert_eq!(vertex_ids.as_slice(), [0, 1, 2]);
    assert!(result
        .writes
        .records()
        .iter()
        .any(|w| w.domain == RecordDomain::Binding && w.id == id(7)));
    assert!(std::ptr::eq(
        base.scene_function(&id(9)).unwrap(),
        result.state.scene_function(&id(9)).unwrap()
    ));
}

#[test]
fn grid_writes_normalize_only_the_source_before_resolving_slots() {
    let base = fixture(true);
    let mut builder = base.builder();
    let mesh = base.binding(&id(7)).unwrap();
    let form = cell(mesh, 0, opacity(0.25));
    let scene = base.scene_binding(&id(8)).unwrap();
    let rotation = shape_cell(scene, 1, "rotation", ShapeValue::Scalar { value: 45. });
    builder.replace_scene_binding(scene.clone()).unwrap();
    builder.set_mesh_cell(&id(7), form.clone()).unwrap();
    builder.set_scene_keyform(&id(8), rotation).unwrap();
    let edited = builder.freeze().unwrap().state;
    let actual = edited.binding(&id(7)).unwrap();
    let mut expected = mesh.clone();
    Arc::make_mut(expected.columns.components[0].as_mut().unwrap())[0] = 0.25;
    assert_eq!(actual, &expected);
    let table = edited
        .scene_binding(&id(8))
        .unwrap()
        .track
        .properties()
        .unwrap();
    assert_eq!(
        table.bone_local(1, Default::default()).unwrap().rotation,
        45.
    );
    assert_eq!(
        table.bone_local(0, Default::default()).unwrap().rotation,
        0.
    );
}

#[test]
fn grid_conversion_normalizes_numeric_input_and_rejects_inconsistent_coordinates() {
    use crate::document::{AxisReduction, BindingGridEdit, GridOperation};
    let base = fixture(true);
    let mut binding = base.binding(&id(7)).unwrap().clone();
    Arc::make_mut(binding.columns.components[0].as_mut().unwrap())[1] = 0.25;
    let reduce = BindingGridEdit::Edit {
        owner: id(7),
        operation: GridOperation::RemoveAxis {
            axis_id: binding.axes[0].id.clone(),
            reduction: Some(AxisReduction::Slice(1.)),
            keep_pending: false,
        },
    };
    let mut invalid = base.builder();
    let mut conflicting = binding.clone();
    conflicting.axes[0].keys[0] = 0.1;
    invalid.replace_binding(conflicting).unwrap();
    assert_eq!(
        invalid
            .edit_binding_grid(reduce.clone(), Default::default(), &Default::default())
            .unwrap_err()
            .code
            .as_str(),
        "STALE_SAMPLE_VALUES"
    );
    assert!(invalid.freeze().is_err());

    binding.axes[0].samples.clear();
    let mut builder = base.builder();
    builder.replace_binding(binding).unwrap();
    builder
        .edit_binding_grid(reduce, Default::default(), &Default::default())
        .unwrap();
    let edited = builder.freeze().unwrap().state;
    assert_eq!(edited.mesh(&id(6)).unwrap().appearance.opacity, 0.25);
    assert!(edited.binding(&id(7)).unwrap().columns.is_empty());
}

#[test]
fn mesh_frame_rechecks_positions_and_falls_back_for_changed_uvs() {
    let base = fixture(false);
    for i in 0..4 {
        let mut m = base.mesh(&id(6)).unwrap().clone();
        match i {
            0 => m.base_positions[1].x = f32::NAN,
            1 => m.base_positions.clear(),
            2 => m.uvs[0].x = f32::INFINITY,
            _ => m.triangles[0][1] = 9,
        }
        let mut b = base.builder();
        b.replace_mesh(m).unwrap();
        let expected = freeze_full(b.clone()).unwrap_err();
        assert_eq!(b.preview().unwrap_err().code, expected.code);
        assert_eq!(b.freeze().unwrap_err().code, expected.code);
    }
}

fn deformation_clip() -> MotionClipView {
    let clip: MotionClipView = serde_json::from_value(serde_json::json!({
        "id": id(100), "name":"Motion", "duration":1., "fps":30., "looping":false,
        "restricted_beziers":false, "track_order":[], "tracks":[], "events":[],
        "extensions":{}, "meta_extensions":{}
    }))
    .unwrap();
    clip
}

fn with_offset(clip: &MotionClipView, vertex: u32, key_id: String, x: f32) -> MotionClipView {
    use crate::skeleton::{
        DeformKey, MeshVertexOffset, SkeletalChannels, SkeletalKeyTrack, SkeletalMotion,
    };
    let mut edited = clip.clone();
    let key = DeformKey {
        id: key_id,
        time: 0.3,
        offset: 0,
        values: Default::default(),
        interpolation: None,
        vertex_offsets: Some(
            vec![MeshVertexOffset {
                vertex_id: vertex,
                offset: Vec2::new(x, 1.),
            }]
            .into(),
        ),
        influence_offsets: None,
    };
    edited.skeletal = Some(SkeletalMotion {
        binding_name: "test".into(),
        channels: Arc::new(SkeletalChannels {
            deforms: [(
                id(6),
                SkeletalKeyTrack {
                    id: id(101),
                    keys: vec![key].into(),
                },
            )]
            .into(),
            ..Default::default()
        }),
    });
    edited
}

#[test]
fn scoped_mesh_keys_match_full_validation_and_reject_bad_references() {
    let mut builder = fixture(false).builder();
    let clip = deformation_clip();
    builder.create_motion(clip.clone()).unwrap();
    let base = builder.freeze().unwrap().state;
    for (vertex, key_id, valid) in [(0, id(102), true), (99, id(102), false), (0, id(6), false)] {
        let edited = with_offset(&clip, vertex, key_id, 2.);
        let mut b = base.builder();
        b.replace_motion(edited).unwrap();
        let full = freeze_full(b.clone());
        if valid {
            let candidate = b.preview().unwrap();
            assert_eq!(candidate.motion(&id(100)), full.unwrap().motion(&id(100)));
            assert_eq!(
                candidate.evaluation_layout_id(),
                base.evaluation_layout_id()
            );
        } else {
            assert_eq!(b.preview().unwrap_err().code, full.unwrap_err().code);
        }
    }
}

#[test]
fn gesture_reuses_private_deform_schedule_only_for_compatible_previews() {
    use crate::function::{Composite, FunctionDef};
    let clip = deformation_clip();
    let mut b = fixture(false).builder();
    b.create_motion(clip.clone()).unwrap();
    b.edit_functions(|graph, _| {
        graph
            .functions
            .insert("other".into(), FunctionDef::Composite(Composite::default()));
        Ok(())
    })
    .unwrap();
    let base = b.freeze().unwrap().state;
    let sample = |doc: &DocumentState, vertex, value| {
        let mut b = doc.builder();
        b.replace_motion(with_offset(&clip, vertex, id(102), value))
            .unwrap();
        b
    };
    let (first, hint) = sample(&base, 0, 2.).preview_with_writes(None).unwrap();
    let next = sample(&base, 0, 9.);
    let (second, writes) = next.preview_with_writes(Some(&hint)).unwrap();
    let expected = next.freeze().unwrap();
    let first_program = first.function_program().unwrap();
    let second_program = second.function_program().unwrap();
    assert!(std::ptr::eq(
        first_program.instances(),
        second_program.instances()
    ));
    assert_ne!(first_program.graph(), second_program.graph());
    assert_eq!(
        second_program.graph(),
        expected.state.function_program().unwrap().graph()
    );
    assert_eq!(
        second_program.graph(),
        &second.function_data().unwrap().function_graph
    );
    assert_eq!(writes.into_writes(), expected.writes);
    assert!(sample(&base, 99, 3.)
        .preview_with_writes(Some(&hint))
        .is_err());

    let (third, _) = sample(&second, 0, 4.).preview_with_writes(None).unwrap();
    assert!(std::ptr::eq(
        second_program.instances(),
        third.function_program().unwrap().instances()
    ));
    assert_eq!(
        third.function_program().unwrap().graph(),
        &third.function_data().unwrap().function_graph
    );

    let mut other = base.builder();
    other
        .edit_functions(|graph, _| {
            graph.functions.insert(
                "unrelated".into(),
                FunctionDef::Composite(Composite::default()),
            );
            Ok(())
        })
        .unwrap();
    let other = other.freeze().unwrap().state;
    let (foreign, _) = sample(&other, 0, 5.)
        .preview_with_writes(Some(&hint))
        .unwrap();
    assert!(foreign
        .function_program()
        .unwrap()
        .definition("unrelated")
        .is_some());
    assert_eq!(
        foreign.function_program().unwrap().graph(),
        &foreign.function_data().unwrap().function_graph
    );
}

#[test]
fn editor_hidden_drawables_follow_bone_and_warp_ancestry() {
    let base = fixture(true);
    assert!(base.editor_hidden_drawables().is_empty());
    for source in [4, 5, 6] {
        let mut state = base.editor_state().clone();
        state
            .objects
            .entry(id(source))
            .or_default()
            .hidden_in_editor = true;
        let mut builder = base.builder();
        builder.set_editor_state(state).unwrap();
        let edited = builder.freeze().unwrap().state;
        assert!(edited.editor_hidden_drawables().contains(id(6).as_str()));
        assert_eq!(edited.frame_input_id(), base.frame_input_id());
    }
}
