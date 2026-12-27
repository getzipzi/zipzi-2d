use super::*;
use crate::document::MotionCurve;
use serde_json::json;

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn parameter(n: u32, kind: ParameterKind) -> Parameter {
    Parameter {
        id: id(n),
        runtime_id: format!("param{n}"),
        kind,
        minimum: 0.,
        maximum: 1.,
        default_value: 0.,
        ..Default::default()
    }
}
fn mesh(n: u32) -> Mesh {
    Mesh {
        id: id(n),
        runtime_id: format!("mesh{n}"),
        part_id: id(2),
        parent_id: crate::SpaceParentId::bone(id(3)),
        vertex_ids: vec![1, 2, 3],
        base_positions: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
        uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
        triangles: vec![[1, 2, 3]],
        ..Default::default()
    }
}
fn clip() -> MotionClipView {
    MotionClipView {
        id: id(30),
        name: "motion".into(),
        duration: 1.,
        fps: 30.,
        looping: false,
        restricted_beziers: false,
        fade_in: None,
        fade_out: None,
        execution_order: Vec::new(),
        track_order: vec![],
        tracks: vec![MotionTrack {
            before_first: zipzi_contract::function::BeforeFirst::Evaluate,
            id: id(31),
            target: MotionTrackTarget::Property {
                key: crate::function::PropertyKey::Parameter { parameter: id(4) },
            },
            initial: MotionKey {
                id: id(32),
                time: 0.,
                value: 0.,
            },
            segments: Arc::new(vec![MotionSegment::new(
                MotionKey {
                    id: id(33),
                    time: 1.,
                    value: 1.,
                },
                MotionCurve::Linear {},
            )]),
            fade_in: None,
            fade_out: None,
            extensions: Default::default(),
        }]
        .into(),
        events: vec![MotionEvent {
            id: id(34),
            time: 0.5,
            value: "event".into(),
            extensions: Default::default(),
            skeletal: None,
        }]
        .into(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: None,
    }
}
fn owned() -> OwnedDocument {
    let mut input = OwnedDocument {
        id: id(1),
        ..Default::default()
    };
    input.assets.push(AssetRecord {
        id: id(50),
        name: "missing".into(),
        content: AssetContent::Unresolved {
            source: "art.png".into(),
        },
    });
    input.parts.push(Part {
        id: id(2),
        runtime_id: "part".into(),
        ..Default::default()
    });
    input.skeletal.bones.push(crate::skeleton::BoneRecord {
        part_id: Some(id(2).into()),
        skin_required: false,
        display: None,
        bone: crate::skeleton::Bone {
            id: id(3),
            runtime_id: "joint".into(),
            inherit: crate::skeleton::Inherit::Direction,
            part_visibility: true,
            ..Default::default()
        },
    });
    input.parameters = vec![
        parameter(4, ParameterKind::Normal),
        parameter(5, ParameterKind::BlendShape),
    ];
    input.meshes = vec![mesh(6), mesh(7)];
    input.bindings.push(MeshBinding {
        id: id(8),
        mesh_id: id(6),
        axes: vec![BindingAxis::new(id(4), vec![0., 1.])],
        columns: vec![
            (mesh(6).base_positions, Default::default(), None),
            (mesh(6).base_positions, Default::default(), None),
        ]
        .into_iter()
        .collect(),
    });
    input.scene_bindings.push(SceneBinding {
        id: id(9),
        axes: vec![],
        track: SceneTrack::Properties(crate::ShapeSamples::uniform_bone(id(3), &[])),
    });
    input.blend_key_tables.push(BlendShapeKeyTable {
        id: id(10),
        parameter_id: id(5),
        keys: vec![0., 1.],
        base_key_idx: 0,
        samples: vec![],
        base_sample_id: String::new(),
    });
    input.blend_constraints.push(BlendShapeConstraint {
        id: id(11),
        parameter_id: id(4),
        keys: vec![0., 1.],
        weights: vec![0., 1.],
        samples: vec![],
    });
    input.blend_bindings.push(BlendShapeBinding {
        constraint_mix: Default::default(),
        id: id(12),
        target_kind: BlendShapeTargetKind::Mesh,
        target_id: id(6),
        key_table_id: id(10),
        constraint_ids: vec![id(11)],
        keyforms: DeltaKeyforms::Mesh(vec![
            DeltaMeshKeyform {
                positions: vec![Vec2::default(); 3],
                ..Default::default()
            },
            DeltaMeshKeyform {
                positions: vec![Vec2::new(1., 0.); 3],
                ..Default::default()
            },
        ]),
    });
    input.glues.push(Glue {
        id: id(13),
        runtime_id: "glue".into(),
        mesh_a_id: id(6).into(),
        mesh_b_id: id(7).into(),
        ..Default::default()
    });
    input.offscreens.push(Offscreen {
        id: id(14),
        runtime_id: "offscreen".into(),
        part_id: id(2),
        ..Default::default()
    });
    input.expressions.push(ExpressionAsset {
        id: id(20),
        name: "expression".into(),
        file_type: None,
        fade_in: Some(0.1),
        fade_out: None,
        entries: vec![ExpressionEntry {
            id: id(21),
            target: ExpressionTarget::Resolved {
                parameter_id: id(4),
            },
            value: 0.5,
            blend: None,
            extensions: Default::default(),
        }],
        extensions: Default::default(),
        source_scene: None,
        opaque_source_ids: None,
        opaque_source_content_hash: None,
    });
    input.motions.push(clip());
    input.motion_groups.push(MotionGroup {
        id: id(35),
        name: "idle".into(),
        entries: vec![MotionRegistration {
            id: id(36),
            clip_id: id(30),
            fade_in: None,
            fade_out: None,
            sound: Some(AttachmentRef::Resolved {
                attachment_id: id(40),
            }),
            extensions: Default::default(),
        }],
    });
    input.pose = Some(Arc::new(PoseAsset {
        id: id(22),
        file_type: None,
        fade_in: Some(0.3),
        groups: vec![PoseGroup {
            id: id(23),
            name: "pose".into(),
            entries: vec![PoseEntry {
                id: id(24),
                part: PosePartRef::Resolved { part_id: id(2) },
                links: None,
                extensions: Default::default(),
            }]
            .into(),
        }]
        .into(),
        extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
    }));
    input.physics = Some(Arc::new(PhysicsAsset::empty(id(25))));
    input.package_attachments.push(PackageAttachment {
        id: id(40),
        path: "sound/a.wav".into(),
        bytes: Some(Arc::new(vec![1, 2, 3])),
    });
    input.missing_attachments.push("unavailable.bin".into());
    input.editor_state.objects.insert(
        id(31),
        ObjectEditorState {
            hidden_in_editor: true,
            locked: false,
            display_color: None,
        },
    );
    input.hierarchy_order.organization = vec![id(2), id(6), id(7)];
    input.hierarchy_order.deformation = vec![id(3), id(6)];
    input.hierarchy_order.glues = vec![id(13)];
    input.draw_order_groups = Some(vec![DrawOrderGroup {
        owner: String::new(),
        items: vec![id(6), id(7)],
        min_order: -10,
        max_order: 10,
    }]);
    input.model3_settings.hit_areas = Some(vec![ModelHitArea {
        id: id(41),
        name: "hit".into(),
        mesh: ModelTargetRef::Resolved { object_id: id(6) },
        extensions: Default::default(),
    }]);
    input.model3_settings.user_data = Some(AttachmentRef::Resolved {
        attachment_id: id(40),
    });
    input
        .model3_settings
        .extensions
        .insert("vendor".into(), json!({"opaque":[1,"keep"]}));
    input.model3_settings.source_content = Some("opaque original".into());
    input
        .display_info
        .extensions
        .insert("vendor".into(), json!({"display":true}));
    input
}
fn complete() -> DocumentState {
    DocumentState::from_owned(owned()).unwrap()
}

#[test]
fn blend_binding_index_follows_retargeting_through_evaluation_wrappers() {
    use crate::evaluation::EvaluationModel;

    fn assert_retargeted(
        state: &impl EvaluationModel,
        source: &str,
        target: &str,
        binding_id: &str,
    ) {
        assert_eq!(
            state.iter_active_blend_bindings_for_target(source).count(),
            0
        );
        assert_eq!(
            state
                .iter_active_blend_bindings_for_target(target)
                .next()
                .unwrap()
                .id,
            binding_id
        );
    }

    let base = Arc::new(complete());
    let source = id(6);
    let target = id(7);
    let binding_id = id(12);
    assert_eq!(
        base.iter_active_blend_bindings_for_target(&source)
            .next()
            .unwrap()
            .id,
        binding_id
    );
    let mut binding = base.blend_binding(&binding_id).unwrap().clone();
    binding.target_id = target.clone();
    let mut builder = base.builder();
    builder.replace_blend_binding(binding).unwrap();
    let state = builder.freeze().unwrap().state;
    assert_retargeted(&Arc::new(state.clone()), &source, &target, &binding_id);
    assert_retargeted(
        &std::borrow::Cow::Borrowed(&state),
        &source,
        &target,
        &binding_id,
    );
}

#[test]
fn frame_payload_shares_layout_and_keeps_distinct_frame_inputs() {
    let base = complete();
    let mesh_id = id(6);
    assert_eq!(base.ordered_parameter_ids(), vec![id(4), id(5)]);
    assert_eq!(base.organization_owner(&mesh_id), Some(id(2).as_str()));
    let mut mesh = base.mesh(&mesh_id).unwrap().clone();
    mesh.base_positions[0].x += 0.25;
    let mut builder = base.builder();
    builder.replace_mesh(mesh.clone()).unwrap();
    let edited = builder.freeze().unwrap().state;
    assert!(Arc::ptr_eq(&base.read_cache, &edited.read_cache));
    assert_eq!(base.evaluation_layout_id(), edited.evaluation_layout_id());
    assert_ne!(base.frame_input_id(), edited.frame_input_id());
    assert_eq!(edited.organization_owner(&mesh_id), Some(id(2).as_str()));
    assert_eq!(edited.ordered_parameter_ids(), base.ordered_parameter_ids());

    let mut info = edited.display_info().clone();
    info.parameters = Some(
        [id(5), id(4)]
            .into_iter()
            .map(|parameter_id| CdiParameterEntry::Resolved {
                parameter_id,
                group_id: None,
                extensions: Default::default(),
            })
            .collect(),
    );
    let mut builder = edited.builder();
    builder.set_display_info(info).unwrap();
    let reordered_parameters = builder.freeze().unwrap().state;
    assert_eq!(
        reordered_parameters.ordered_parameter_ids(),
        vec![id(5), id(4)]
    );
    assert_eq!(base.ordered_parameter_ids(), vec![id(4), id(5)]);
    assert!(!Arc::ptr_eq(
        &base.read_cache,
        &reordered_parameters.read_cache
    ));

    let mut moved = edited.mesh(&mesh_id).unwrap().clone();
    moved.part_id.clear();
    let mut builder = edited.builder();
    builder.replace_mesh(moved).unwrap();
    let moved = builder.freeze().unwrap().state;
    assert_eq!(moved.organization_owner(&mesh_id), None);
    assert_eq!(base.organization_owner(&mesh_id), Some(id(2).as_str()));

    let mut builder = base.builder();
    mesh.base_positions[0].x = f32::NAN;
    builder.replace_mesh(mesh).unwrap();
    assert!(builder.freeze().is_err());

    let mut builder = base.builder();
    let mesh = base.mesh(&mesh_id).unwrap().clone();
    builder.remove_mesh(&mesh_id).unwrap();
    builder.create_mesh(mesh).unwrap();
    let reordered = builder.freeze().unwrap().state;
    assert_ne!(base.mesh_order(), reordered.mesh_order());
    assert_ne!(
        base.evaluation_layout_id(),
        reordered.evaluation_layout_id()
    );
}

#[test]
fn physics_payload_shares_scene_indexes_and_validates_changed_settings() {
    let base = complete();
    let mut builder = base.builder();
    builder
        .patch_physics(&PhysicsPatch {
            asset_id: id(25),
            asset_changes: vec![PhysicsAssetProperty::Fps(Some(60.))],
            rig: None,
        })
        .unwrap();
    let frozen = builder.freeze().unwrap();
    assert!(frozen.writes.animation_inputs_changed);
    let edited = frozen.state;
    assert!(Arc::ptr_eq(&base.read_cache, &edited.read_cache));
    assert_eq!(base.evaluation_layout_id(), edited.evaluation_layout_id());
    assert_eq!(base.frame_input_id(), edited.frame_input_id());
    assert_ne!(base.content_id(), edited.content_id());
    let mut invalid = edited.physics().as_ref().unwrap().as_ref().clone();
    invalid.data.meta.fps = Some(f32::NAN);
    let mut builder = edited.builder();
    builder.set_physics(Some(Arc::new(invalid))).unwrap();
    assert!(builder.freeze().is_err());

    let mut builder = edited.builder();
    builder.validate_candidate().unwrap();
    let mut mesh = edited.mesh(&id(6)).unwrap().clone();
    mesh.base_positions[0].x = f32::NAN;
    builder.replace_mesh(mesh).unwrap();
    builder
        .patch_physics(&PhysicsPatch {
            asset_id: id(25),
            asset_changes: vec![PhysicsAssetProperty::Fps(Some(120.))],
            rig: None,
        })
        .unwrap();
    assert!(builder.freeze().is_err());
}

#[test]
fn owned_construction_covers_every_persistent_domain_and_moves_geometry() {
    let input = owned();
    let positions = input.meshes[0].base_positions.as_ptr();
    let opaque = input.model3_settings.clone();
    let state = DocumentState::from_owned(input).unwrap();
    assert_eq!(
        state.mesh(&id(6)).unwrap().base_positions.as_ptr(),
        positions
    );
    assert_eq!(state.model3_settings(), &opaque);
    assert_eq!(
        state.missing_attachments(),
        &vec!["unavailable.bin".to_owned()]
    );
    assert_eq!(
        state.pose().as_ref().unwrap().groups[0].entries[0].id,
        id(24)
    );
    assert_eq!(state.physics().as_ref().unwrap().id, id(25));
    assert_eq!(
        state.package_attachments()[0]
            .bytes
            .as_ref()
            .unwrap()
            .as_slice(),
        &[1, 2, 3]
    );
    assert_eq!(
        crate::function::GridLayout::new(&state.binding(&id(8)).unwrap().axes)
            .sample_ids(1)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(state.blend_key_table(&id(10)).unwrap().samples.len(), 2);
    assert_eq!(state.blend_constraint(&id(11)).unwrap().samples.len(), 2);
    assert!(state.builder().freeze().unwrap().writes.is_empty());
}

#[test]
fn unrelated_edit_shares_every_domain_root_and_record() {
    let base = complete();
    let mut builder = base.builder();
    let mut parameter = base.parameter(&id(4)).unwrap().clone();
    parameter.name = "renamed".into();
    builder.replace_parameter(parameter).unwrap();
    let result = builder.freeze().unwrap();
    assert_eq!(result.writes.records().len(), 1);
    assert!(result.writes.estimated_bytes() > 0);
    assert!(std::ptr::eq(
        base.mesh(&id(6)).unwrap(),
        result.state.mesh(&id(6)).unwrap()
    ));
    assert!(std::ptr::eq(
        base.binding(&id(8)).unwrap(),
        result.state.binding(&id(8)).unwrap()
    ));
    assert!(std::ptr::eq(
        base.motion(&id(30)).unwrap(),
        result.state.motion(&id(30)).unwrap()
    ));
    assert!(std::ptr::eq(base.pose(), result.state.pose()));
    assert!(std::ptr::eq(base.physics(), result.state.physics()));
    assert!(std::ptr::eq(
        base.model3_settings(),
        result.state.model3_settings()
    ));
    assert!(std::ptr::eq(
        base.package_attachments(),
        result.state.package_attachments()
    ));
    assert!(std::ptr::eq(
        base.editor_state(),
        result.state.editor_state()
    ));
}

#[test]
fn full_graph_rejects_dangling_targets_and_cross_domain_identity_collisions() {
    let mut bad = owned();
    bad.meshes[0].part_id = id(999);
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "MISSING_PART"
    );
    let mut bad = owned();
    bad.meshes[0].triangles[0][0] = 99;
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "MISSING_VERTEX"
    );
    let mut bad = owned();
    bad.parts[0].parent_id = id(2);
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "RELATION_CYCLE"
    );
    let mut bad = owned();
    bad.expressions[0].entries[0].id = id(33);
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "DUPLICATE_ID"
    );
    let mut bad = owned();
    bad.editor_state.objects.insert(id(999), Default::default());
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "INVALID_EDITOR_STATE"
    );
    let mut bad = owned();
    bad.model3_settings.hit_areas.as_mut().unwrap()[0].mesh =
        ModelTargetRef::Resolved { object_id: id(999) };
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "INVALID_MODEL3_HIT_AREAS"
    );
    let mut bad = owned();
    bad.package_attachments[0].path = "../escape".into();
    assert_eq!(
        DocumentState::from_owned(bad).unwrap_err().code,
        "INVALID_ATTACHMENT_PATH"
    );
}

#[test]
fn freezing_rechecks_dependencies_changed_outside_their_record() {
    let base = complete();
    let mut builder = base.builder();
    builder.remove_parameter(&id(4)).unwrap();
    assert!(builder.freeze().is_err());
    assert!(base.parameter(&id(4)).is_some());
    let mut builder = base.builder();
    let mut parameter = base.parameter(&id(4)).unwrap().clone();
    parameter.maximum = 0.5;
    builder.replace_parameter(parameter).unwrap();
    assert_eq!(builder.freeze().unwrap_err().code, "INVALID_KEYS");
    let mut builder = base.builder();
    builder.remove_asset(&id(50)).unwrap();
    let result = builder.freeze().unwrap();
    assert!(result.state.asset(&id(50)).is_none());
    assert_eq!(result.writes.records()[0].change, RecordChange::Deleted);
}

#[test]
fn metadata_only_order_changes_and_net_zero_roots_are_tracked() {
    let base = complete();
    let mut builder = base.builder();
    builder
        .reorder(RecordDomain::Mesh, vec![id(7), id(6)])
        .unwrap();
    let mut editor = base.editor_state().clone();
    editor.objects.clear();
    builder.set_editor_state(editor).unwrap();
    builder
        .set_editor_state(base.editor_state().clone())
        .unwrap();
    let mut parameter = base.parameter(&id(4)).unwrap().clone();
    parameter.runtime_id = "temporary".into();
    builder.replace_parameter(parameter).unwrap();
    builder
        .replace_parameter(base.parameter(&id(4)).unwrap().clone())
        .unwrap();
    let result = builder.freeze().unwrap();
    assert!(result.writes.records().is_empty());
    assert!(result.writes.order_changed(RecordDomain::Mesh));
    assert!(!result.writes.root_changed(RootDomain::EditorState));
    assert!(Arc::ptr_eq(
        &base.content.parameter_runtime_ids,
        &result.state.content.parameter_runtime_ids,
    ));
    assert!(std::ptr::eq(
        base.editor_state(),
        result.state.editor_state()
    ));
    let mut builder = base.builder();
    assert!(builder
        .reorder(RecordDomain::Mesh, vec![id(6), id(6)])
        .is_err());
    assert!(builder.freeze().is_err());
}

#[test]
fn order_only_history_charges_each_reordered_collection() {
    let mut input = owned();
    input.assets.push(AssetRecord {
        id: id(51),
        name: "another image".into(),
        content: AssetContent::Empty,
    });
    let base = DocumentState::from_owned(input).unwrap();
    for (domain, order) in [
        (RecordDomain::Asset, base.asset_order()),
        (RecordDomain::Parameter, base.parameter_order()),
        (RecordDomain::Mesh, base.mesh_order()),
    ] {
        let mut builder = base.builder();
        builder
            .reorder(domain, order.iter().rev().cloned().collect())
            .unwrap();
        let result = builder.freeze().unwrap();
        assert!(result.writes.records().is_empty());
        assert!(result.writes.order_changed(domain));
        let id_bytes: usize = order.iter().map(String::len).sum();
        assert!(result.writes.estimated_bytes() >= 2 * (std::mem::size_of::<Content>() + id_bytes));
    }
}

#[test]
fn motion_rename_estimate_excludes_shared_curve_payloads() {
    fn cost(segments: usize) -> usize {
        let mut input = owned();
        let clip = &mut input.motions[0];
        let track = &mut clip.tracks[0];
        track.segments = Arc::new(
            (0..segments)
                .map(|n| {
                    MotionSegment::new(
                        MotionKey {
                            id: id(1000 + n as u32),
                            time: (n + 1) as f32 / segments as f32,
                            value: 0.,
                        },
                        MotionCurve::Linear {},
                    )
                })
                .collect(),
        );
        let state = DocumentState::from_owned(input).unwrap();
        let before = state.motion(&id(30)).unwrap();
        let mut renamed = before.clone();
        renamed.name = "renamed".into();
        let mut builder = state.builder();
        builder.replace_motion(renamed).unwrap();
        let result = builder.freeze().unwrap();
        assert!(Arc::ptr_eq(
            &before.tracks[0].segments,
            &result.state.motion(&id(30)).unwrap().tracks[0].segments
        ));
        result.writes.estimated_bytes()
    }
    assert_eq!(cost(1), cost(10000));
}

#[test]
fn changed_coarse_blocks_charge_both_endpoints_but_noop_has_zero_cost() {
    let base = complete();
    assert_eq!(base.builder().freeze().unwrap().writes.estimated_bytes(), 0);
    let mut builder = base.builder();
    let mut changed = base.mesh(&id(6)).unwrap().clone();
    changed.base_positions[0].x = 0.1;
    builder.replace_mesh(changed).unwrap();
    let result = builder.freeze().unwrap();
    assert_eq!(result.writes.records()[0].domain, RecordDomain::Mesh);
    assert!(result.writes.estimated_bytes() >= 2 * std::mem::size_of::<Mesh>());
    assert_eq!(base.mesh(&id(6)).unwrap().base_positions[0].x, 0.);
}

#[test]
fn attachment_step_estimate_deduplicates_shared_bytes_and_retains_old_versions() {
    fn cost(length: usize) -> usize {
        let base = DocumentState::new(id(1), Default::default()).unwrap();
        let bytes = Arc::new(vec![0u8; length]);
        let mut builder = base.builder();
        builder
            .set_package_attachments(vec![
                PackageAttachment {
                    id: id(100),
                    path: "a.bin".into(),
                    bytes: Some(bytes.clone()),
                },
                PackageAttachment {
                    id: id(101),
                    path: "b.bin".into(),
                    bytes: Some(bytes),
                },
            ])
            .unwrap();
        builder.freeze().unwrap().writes.estimated_bytes()
    }
    assert_eq!(cost(10000) - cost(1000), 9000);
    let base = complete();
    let old = base.package_attachments()[0]
        .bytes
        .as_ref()
        .unwrap()
        .clone();
    let mut attachments = base.package_attachments().clone();
    attachments[0].bytes = Some(Arc::new(vec![9; 10000]));
    let mut builder = base.builder();
    builder.set_package_attachments(attachments).unwrap();
    let result = builder.freeze().unwrap();
    assert!(result.writes.root_changed(RootDomain::PackageAttachments));
    assert!(result.writes.estimated_bytes() >= 10003);
    assert_eq!(&**old, &[1, 2, 3]);
    assert_eq!(
        result.state.package_attachments()[0]
            .bytes
            .as_ref()
            .unwrap()[0],
        9
    );
}

#[test]
fn invalid_business_records_and_metadata_fail_freeze_without_publishing() {
    let base = complete();
    let mut builder = base.builder();
    let mut clip = base.motion(&id(30)).unwrap().clone();
    clip.tracks[0].initial.value = f32::NAN;
    builder.replace_motion(clip).unwrap();
    assert_eq!(builder.freeze().unwrap_err().code, "INVALID_MOTION_POINT");
    let mut builder = base.builder();
    let mut expression = base.expression(&id(20)).unwrap().clone();
    expression.entries[0].target = ExpressionTarget::Resolved {
        parameter_id: id(999),
    };
    builder.replace_expression(expression).unwrap();
    assert_eq!(builder.freeze().unwrap_err().code, "MISSING_PARAMETER");
    let mut builder = base.builder();
    let mut pose = base.pose().as_ref().unwrap().as_ref().clone();
    pose.fade_in = Some(-1.);
    builder.set_pose(Some(Arc::new(pose))).unwrap();
    assert_eq!(builder.freeze().unwrap_err().code, "INVALID_POSE_FADE");
    let mut builder = base.builder();
    let mut physics = base.physics().as_ref().unwrap().as_ref().clone();
    physics.data.meta.fps = Some(-1.);
    builder.set_physics(Some(Arc::new(physics))).unwrap();
    assert!(builder.freeze().is_err());
    let mut builder = base.builder();
    let mut info = base.display_info().clone();
    info.parameters = Some(vec![CdiParameterEntry::Resolved {
        parameter_id: id(999),
        group_id: None,
        extensions: Default::default(),
    }]);
    builder.set_display_info(info).unwrap();
    assert!(builder.freeze().is_err());
    assert!(base.builder().freeze().is_ok());
}

#[test]
fn captured_capabilities_follow_owned_locks_without_session_handles() {
    use zipzi_contract::authoring::CapabilityState as C;
    let before = complete();
    assert!(matches!(
        before.expression_capabilities(&id(20)).unwrap().delete,
        C::Available
    ));
    assert!(matches!(
        before.pose_capabilities(&id(22)).unwrap().delete,
        C::Available
    ));
    assert!(matches!(
        before.motion_capabilities(&id(30)).unwrap().delete,
        C::Available
    ));
    assert!(matches!(
        before.physics_capabilities(&id(25)).unwrap().patch,
        C::Available
    ));
    let mut builder = before.builder();
    let mut flags = before.editor_state().clone();
    for child in [21, 24, 32, 36, 25] {
        flags.objects.entry(id(child)).or_default().locked = true;
    }
    builder.set_editor_state(flags).unwrap();
    let after = builder.freeze().unwrap().state;
    let locked = |state| {
        matches!(
            state,
            C::Unavailable {
                code: "OBJECT_LOCKED"
            }
        )
    };
    assert!(locked(
        after.expression_capabilities(&id(20)).unwrap().delete
    ));
    assert!(locked(after.pose_capabilities(&id(22)).unwrap().delete));
    assert!(locked(after.motion_capabilities(&id(30)).unwrap().delete));
    assert!(locked(after.motion_capabilities(&id(31)).unwrap().delete));
    assert!(locked(after.motion_capabilities(&id(35)).unwrap().delete));
    assert!(locked(after.physics_capabilities(&id(25)).unwrap().patch));
    // Parent patch availability is independent of deleting a locked descendant.
    assert!(matches!(
        after.expression_capabilities(&id(20)).unwrap().patch,
        C::Available
    ));
    // Earlier snapshots retain their own capability answers.
    assert!(matches!(
        before.motion_capabilities(&id(30)).unwrap().delete,
        C::Available
    ));
    assert!(matches!(
        before.pose_capabilities(&id(22)).unwrap().delete,
        C::Available
    ));
    assert_eq!(
        after.pose_capabilities(&id(30)).unwrap_err().code,
        "MISSING_OBJECT"
    );
    assert_eq!(
        after.expression_capabilities(&id(99)).unwrap_err().code,
        "MISSING_OBJECT"
    );
    assert_eq!(
        after
            .builder()
            .edit_expression(ExpressionEdit::Delete { id: id(20) })
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
    assert_eq!(
        after
            .builder()
            .edit_pose(PoseEdit::Delete { ids: vec![id(22)] })
            .unwrap_err()
            .code,
        "OBJECT_LOCKED"
    );
}

#[test]
fn typed_collection_queries_validate_roles_and_inherit_locks() {
    use zipzi_contract::{
        authoring::{CapabilityState as C, ObjectKind as K},
        kernel_wire::CollectionTarget as T,
    };
    let before = complete();
    assert!(before.contains_object(K::Mesh, &id(6)));
    assert!(!before.contains_object(K::Parameter, &id(6)));
    assert!(before.contains_object(K::DrawOrderGroup, before.id()));
    assert!(!before.contains_object(K::DrawOrderGroup, &id(6)));
    let entries = T::ExpressionEntries {
        expression_id: id(20),
    };
    assert!(matches!(
        before.collection_capabilities(&entries).unwrap().create,
        C::Available
    ));
    assert_eq!(
        before
            .collection_capabilities(&T::ExpressionEntries {
                expression_id: id(21)
            })
            .unwrap_err()
            .code,
        "MISSING_OBJECT"
    );
    assert_eq!(
        before
            .collection_capabilities(&T::Pose(PoseCollection::Entries { group_id: id(24) }))
            .unwrap_err()
            .code,
        "MISSING_OBJECT"
    );
    assert!(matches!(
        before
            .binding_capabilities(K::MeshBinding, &id(8))
            .unwrap()
            .patch,
        C::Available
    ));
    assert!(matches!(
        before.scene_capabilities(K::Mesh, &id(6)).unwrap().patch,
        C::Available
    ));
    assert!(matches!(
        before
            .resource_capabilities(K::Asset, &id(50))
            .unwrap()
            .load_content,
        C::Available
    ));
    assert!(matches!(
        before
            .reference_capabilities(K::ModelHitArea, &id(41))
            .unwrap()
            .patch,
        C::Available
    ));
    let mut builder = before.builder();
    let mut flags = before.editor_state().clone();
    for owner in [2, 20, 23, 35, 40, 50] {
        flags.objects.entry(id(owner)).or_default().locked = true;
    }
    builder.set_editor_state(flags).unwrap();
    let after = builder.freeze().unwrap().state;
    let locked = |state| {
        matches!(
            state,
            C::Unavailable {
                code: "OBJECT_LOCKED"
            }
        )
    };
    assert!(locked(
        after.collection_capabilities(&entries).unwrap().create
    ));
    assert!(locked(
        after
            .collection_capabilities(&T::Pose(PoseCollection::Entries { group_id: id(23) }))
            .unwrap()
            .create
    ));
    assert!(locked(
        after
            .collection_capabilities(&T::Motion(MotionContainer::Group(id(35))))
            .unwrap()
            .create
    ));
    assert!(locked(
        after
            .collection_capabilities(&T::Organization(OrganizationCollection::PartMembers {
                part_id: Some(id(2))
            }))
            .unwrap()
            .create
    ));
    assert!(locked(
        after
            .binding_capabilities(K::MeshBinding, &id(8))
            .unwrap()
            .patch
    ));
    assert!(locked(
        after.scene_capabilities(K::Mesh, &id(6)).unwrap().patch
    ));
    assert!(locked(
        after
            .scene_content_capabilities(K::Mesh, &id(6))
            .unwrap()
            .edit
    ));
    assert!(locked(
        after
            .resource_capabilities(K::Asset, &id(50))
            .unwrap()
            .patch
    ));
    assert!(locked(
        after
            .attachment_capabilities(K::Attachment, &id(40))
            .unwrap()
            .patch
    ));
    assert!(matches!(
        before.collection_capabilities(&entries).unwrap().create,
        C::Available
    ));
}

#[test]
fn glue_grid_links_only_to_its_declared_scene_target() {
    use crate::function::*;
    let mut input = owned();
    let axis = BindingAxis::new(id(4), vec![0., 1.]);
    input.glues[0].binding = Some(GlueBinding {
        keyforms: axis
            .samples
            .iter()
            .map(|s| GlueKeyform {
                samples: vec![s.id.clone()],
                intensity: s.value,
            })
            .collect(),
        axes: vec![axis],
    });
    let state = DocumentState::from_owned(input).unwrap();
    let source = state.glue_grid(&id(13)).unwrap();
    let (input, driver) = state.character_input(&id(4)).unwrap();
    let mut graph = FunctionGraph::default();
    graph.functions.insert(
        source.call.function_id.clone(),
        FunctionDef::GlueGrid(source.definition.clone()),
    );
    graph.functions.insert(
        "character".into(),
        FunctionDef::Composite(Composite {
            inputs: vec![input.clone()],
            calls: vec![source.call.clone()],
            outputs: vec![source.export()],
        }),
    );
    graph.instances.insert(
        "actor".into(),
        Instance {
            mix_modes: Default::default(),
            function_id: "character".into(),
            drivers: BTreeMap::from([(input.id.clone(), driver.clone())]),
            applications: vec![source.application.clone()],
        },
    );
    let targets = SceneTargets {
        glues: std::slice::from_ref(state.glue(&id(13)).unwrap()),
        ..Default::default()
    };
    let plan = FunctionPlan::compile_scene(&graph, "actor", &[], targets).unwrap();
    assert!(
        matches!(&plan.applications("actor").unwrap()[0].output, BoundOutput::Glue {grid, inputs} if *grid == &source.definition && inputs == &[input])
    );
    assert_eq!(
        FunctionPlan::compile_scene(&graph, "actor", &[], Default::default())
            .err()
            .unwrap()
            .code,
        "MISSING_GLUE"
    );
    let FunctionDef::GlueGrid(grid) = graph.functions.get_mut(&source.call.function_id).unwrap()
    else {
        unreachable!()
    };
    grid.table.rows[0].intensity = f32::NAN;
    assert_eq!(
        FunctionPlan::compile_scene(&graph, "actor", &[], targets)
            .err()
            .unwrap()
            .code,
        "INVALID_GLUE"
    );
}

#[test]
fn shared_weight_calls_link_to_two_delta_sources_independent_of_declaration_order() {
    use crate::function::*;
    let mut input = owned();
    let mut other = input.blend_bindings[0].clone();
    other.id = id(72);
    other.target_id = id(7);
    input.blend_bindings.push(other);
    let state = DocumentState::from_owned(input).unwrap();
    let table = state.weight_function(&id(10)).unwrap();
    let constraint = state.constraint_function(&id(11)).unwrap();
    let mut graph = FunctionGraph::default();
    let mut character = Composite::default();
    let mut actor = Instance {
        mix_modes: Default::default(),
        function_id: "character".into(),
        drivers: BTreeMap::new(),
        applications: vec![],
    };
    for id in state.parameter_order() {
        let (input, driver) = state.character_input(id).unwrap();
        character.inputs.push(input.clone());
        actor.drivers.insert(id.clone(), driver.clone());
    }
    for id in state.blend_binding_order() {
        let delta = state.delta_function(id).unwrap();
        character.calls.push(delta.call.clone());
        actor.applications.push(delta.application.clone());
        character.outputs.push(delta.export());
        graph.functions.insert(
            delta.call.function_id.clone(),
            FunctionDef::Delta(delta.definition.clone()),
        );
    }
    character
        .calls
        .extend([table.call.clone(), constraint.call.clone()]);
    graph.functions.insert(
        table.call.function_id.clone(),
        FunctionDef::SampleWeights(table.definition.clone()),
    );
    graph.functions.insert(
        constraint.call.function_id.clone(),
        FunctionDef::WeightConstraint(constraint.definition.clone()),
    );
    graph
        .functions
        .insert("character".into(), FunctionDef::Composite(character));
    graph.instances.insert("actor".into(), actor);
    let mut reopened: FunctionGraph =
        serde_json::from_slice(&serde_json::to_vec(&graph).unwrap()).unwrap();
    assert_eq!(reopened, graph);
    let meshes = [
        state.mesh(&id(6)).unwrap().clone(),
        state.mesh(&id(7)).unwrap().clone(),
    ];
    let plan = FunctionPlan::compile(&reopened, "actor", &[], &meshes).unwrap();
    let apps = plan.applications("actor").unwrap();
    assert_eq!(apps.len(), 2);
    assert_ne!(apps[0].source_id, apps[1].source_id);
    let bound: Vec<_> = apps
        .iter()
        .map(|app| {
            let BoundOutput::Delta {
                weights, inputs, ..
            } = &app.output
            else {
                panic!("expected deltas")
            };
            assert!(weights.active());
            assert_eq!(inputs[0].id, id(5));
            assert_eq!(inputs[1].id, id(4));
            assert_eq!(weights.constraints, [&constraint.definition]);
            weights.table.unwrap()
        })
        .collect();
    assert!(std::ptr::eq(bound[0], bound[1]));
    let failure = |graph: &FunctionGraph| {
        FunctionPlan::compile(graph, "actor", &[], &meshes)
            .err()
            .unwrap()
            .code
    };
    let FunctionDef::SampleWeights(def) =
        reopened.functions.get_mut(&table.call.function_id).unwrap()
    else {
        unreachable!()
    };
    def.samples[1].id = id(99);
    assert_eq!(failure(&reopened), "INVALID_SAMPLE_REFERENCE");
    let FunctionDef::Composite(def) = graph.functions.get_mut("character").unwrap() else {
        unreachable!()
    };
    def.calls[0].weights.as_mut().unwrap().table = Some(constraint.call.id.clone());
    assert_eq!(failure(&graph), "INCOMPATIBLE_FUNCTION_INPUT");

    let FunctionRecord::Published { view, .. } = state.content.blend_bindings.get(&id(12)).unwrap()
    else {
        panic!()
    };
    state.prepared_evaluation().unwrap();
    assert!(
        view.get().is_none(),
        "preparation must not copy all vertex deltas"
    );
}

#[test]
fn motion_time_and_fades_belong_to_an_instance_shared_by_multiple_registrations() {
    let mut input = owned();
    let mut root = input.motion_groups[0].entries[0].clone();
    root.id = id(70);
    root.fade_in = Some(0.3);
    input.motion_roots.push(root);
    let state = DocumentState::from_owned(input).unwrap();
    let source = state.motion_source(&id(30)).unwrap();
    assert_eq!(source.duration(), 1.);
    assert_eq!(source.fps(), 30.);
    assert!(!source.looping());
    for n in [36, 70] {
        assert!(std::ptr::eq(
            source,
            state.registered_motion_source(&id(n)).unwrap()
        ));
    }
    let first = state.motion_handle(&source.id).unwrap();
    assert!(Arc::ptr_eq(
        &first,
        &state.motion_handle(&source.id).unwrap()
    ));
    let mut changed = (*first).clone();
    changed.looping = true;
    changed.fps = 24.;
    changed.fade_in = Some(0.8);
    let mut draft = state.builder();
    draft.replace_motion(changed.clone()).unwrap();
    let after = draft.freeze().unwrap();
    assert_eq!(after.writes.records().len(), 1);
    let current = after.state.registered_motion_source(&id(36)).unwrap();
    assert_eq!(current.function_id, source.function_id);
    assert_eq!(current.id, source.id);
    assert!(current.looping());
    assert_eq!(current.fps(), 24.);
    assert_eq!(current.fade_in, Some(0.8));
    assert_eq!(
        after.state.motion_registration(&id(70)).unwrap().1.fade_in,
        Some(0.3)
    );
    assert_eq!(after.state.motion(&id(30)), Some(&changed));
    assert_eq!(first.fps, 30.);
    assert!(Arc::ptr_eq(&source.tracks, &current.tracks));
    let curve = source.tracks.get(&id(31)).unwrap();
    assert!(Arc::ptr_eq(
        &curve.motion_channel_curve().segments,
        &first.tracks[0].segments
    ));
    assert_eq!(
        curve.application.target,
        crate::function::Target::parameter(id(4), crate::document::ExpressionBlend::Overwrite)
    );
    assert!(std::ptr::eq(&source.events()[0], &current.events()[0]));
}

#[test]
fn editing_one_curve_keeps_equal_legacy_tracks_independent_and_reuses_untouched_keys() {
    let mut input = owned();
    let clip = &mut input.motions[0];
    let mut second = clip.tracks[0].clone();
    second.id = id(71);
    second.initial.id = id(72);
    Arc::make_mut(&mut second.segments)[0].end.id = id(73);
    second.target = MotionTrackTarget::Property {
        key: crate::function::PropertyKey::PartOpacity { part: id(2) },
    };
    clip.push_curve_track(second);
    let state = DocumentState::from_owned(input).unwrap();
    let before = &state.motion_source(&id(30)).unwrap().tracks;
    let first = before.get(&id(31)).unwrap();
    let second = before.get(&id(71)).unwrap();
    assert_ne!(first.call.function_id, second.call.function_id);
    let mut edited = state.motion(&id(30)).unwrap().clone();
    Arc::make_mut(&mut edited.tracks[0].segments)[0].end.value = 0.25;
    edited.tracks[1].fade_out = Some(0.7);
    edited.track_order = vec![id(71), id(31)];
    let mut draft = state.builder();
    draft.replace_motion(edited.clone()).unwrap();
    let after = draft.freeze().unwrap().state;
    let current = &after.motion_source(&id(30)).unwrap().tracks;
    assert_eq!(current.iter().next().unwrap().call, first.call);
    assert_eq!(
        current
            .get(&id(31))
            .unwrap()
            .motion_channel_curve()
            .segments[0]
            .end
            .value,
        0.25
    );
    assert_eq!(first.motion_channel_curve().segments[0].end.value, 1.0);
    assert!(Arc::ptr_eq(
        &current.get(&id(71)).unwrap().definition,
        &second.definition
    ));
    assert_eq!(after.motion(&id(30)), Some(&edited));
}

#[test]
fn allocated_empty_skeletal_tracks_and_out_of_order_events_survive_motion_edits() {
    use crate::function::Timeline;
    use crate::skeleton::{SkeletalChannels, SkeletalMotion};
    let mut input = owned();
    let clip = &mut input.motions[0];
    let mut channels = SkeletalChannels::default();
    channels.draw_order.id = id(74);
    clip.skeletal = Some(SkeletalMotion {
        binding_name: "original".into(),
        channels: Arc::new(channels),
    });
    let mut earlier = clip.events[0].clone();
    earlier.id = id(76);
    earlier.time = 0.;
    clip.events[0].time = 0.7;
    clip.events.push(earlier);
    let state = DocumentState::from_owned(input).unwrap();
    let source = state.motion_source(&id(30)).unwrap();
    let timelines = &source.tracks;
    assert!(
        matches!(&*timelines.get(&id(74)).unwrap().definition,crate::function::FunctionDef::Timeline(Timeline::DrawOrder(keys)) if keys.is_empty())
    );
    assert_eq!(
        source
            .preview_events()
            .map(|event| event.time)
            .collect::<Vec<_>>(),
        [0.7, 0.]
    );
    let mut clip = state.motion(&id(30)).unwrap().clone();
    assert!(Arc::ptr_eq(
        &clip.skeletal.as_ref().unwrap().channels,
        timelines.channels()
    ));
    clip.events[0].value = "updated".into();
    let mut draft = state.builder();
    draft.replace_motion(clip.clone()).unwrap();
    let edited = draft.freeze().unwrap().state;
    let after = edited.motion_source(&id(30)).unwrap();
    assert!(Arc::ptr_eq(&source.tracks, &after.tracks));
    assert_ne!(source.events()[0].value, after.events()[0].value);
    assert_eq!(edited.motion(&id(30)), Some(&clip));
}

#[test]
fn complete_function_data_uses_stable_inputs_and_no_domain_cache() {
    let state = complete();
    let data = state.function_data().unwrap();
    let bytes = serde_json::to_vec(&data).unwrap();
    let parsed: FunctionData = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(data, parsed);
    let actor = &data.function_graph.instances[&data.character_instance];
    for id in state.parameter_order() {
        assert_eq!(
            Some(&actor.drivers[id]),
            state.character_input(id).map(|p| p.1)
        );
    }
    assert_eq!(data.motion_instances, state.motion_order());
    let source = state.motion_source(&id(30)).unwrap();
    let motion = &data.function_graph.instances[&source.id];
    assert_eq!(motion.applications.len(), source.tracks.iter().len() + 1);
    assert_eq!(
        motion.applications.last(),
        Some(&source.event_stream.as_ref().unwrap().application)
    );
}

fn static_scene() -> OwnedDocument {
    let mut scene = owned();
    scene.parameters.clear();
    scene.bindings.clear();
    scene.scene_bindings.clear();
    scene.blend_key_tables.clear();
    scene.blend_constraints.clear();
    scene.blend_bindings.clear();
    scene.glues.clear();
    scene.offscreens.clear();
    scene.motions.clear();
    scene.expressions.clear();
    scene
}

#[test]
fn restoring_functions_keeps_detached_definitions_through_a_normal_edit() {
    let state = complete();
    let mut data = state.function_data().unwrap();
    let curve = state
        .motion_source(&id(30))
        .unwrap()
        .tracks
        .get(&id(31))
        .unwrap();
    data.function_graph
        .functions
        .insert("unused".into(), (*curve.definition).clone());
    let restored = DocumentState::from_function_data(static_scene(), data.clone()).unwrap();
    assert_eq!(restored.function_data().unwrap(), data);
    assert_eq!(restored.motion(&id(30)), state.motion(&id(30)));
    let mut edited = restored.motion(&id(30)).unwrap().clone();
    edited.name = "different".into();
    let mut draft = restored.builder();
    draft.replace_motion(edited).unwrap();
    let next = draft.freeze().unwrap().state;
    data.motion_properties.get_mut(&id(30)).unwrap().name = "different".into();
    assert_eq!(next.function_data().unwrap(), data);
    assert!(DocumentState::from_function_data(owned(), data).is_err());
}

#[test]
fn deleted_bindings_release_private_functions_without_changing_previous_snapshots() {
    let state = complete();
    let mut draft = state.builder();
    draft.remove_scene_binding(&id(9)).unwrap();
    draft.remove_blend_binding(&id(12)).unwrap();
    draft.remove_blend_key_table(&id(10)).unwrap();
    draft.remove_blend_constraint(&id(11)).unwrap();
    draft.remove_binding(&id(8)).unwrap();
    let next = draft.freeze().unwrap().state;
    let before = state.function_data().unwrap().function_graph;
    let after = next.function_data().unwrap().function_graph;
    for (prefix, n) in [
        ("mesh", 8),
        ("scene", 9),
        ("weights", 10),
        ("constraint", 11),
        ("delta", 12),
    ] {
        let name = format!("{prefix}/{}", id(n));
        assert!(before.functions.contains_key(&name));
        assert!(!after.functions.contains_key(&name), "{name}");
    }
}

#[test]
fn loading_collects_only_unreferenced_native_binding_bodies() {
    use crate::function::{Composite, FunctionDef};
    let state = complete();
    let mut data = state.function_data().unwrap();
    let functions = &mut data.function_graph.functions;
    let grid = functions[&format!("scene/{}", id(9))].clone();
    let unused = format!("scene/{}", id(80));
    let shared = format!("scene/{}", id(81));
    let other = format!("mesh/{}", id(82));
    for name in [&unused, &shared, &other] {
        functions.insert(name.clone(), grid.clone());
    }
    let custom = format!("mesh/{}", id(83));
    let FunctionDef::Table(mut table) = functions[&format!("mesh/{}", id(8))].clone() else {
        panic!("Expected a native mesh table");
    };
    let positions = table.outputs.remove("positions").unwrap();
    table.outputs.insert("opacity".into(), positions);
    functions.insert(custom.clone(), FunctionDef::Table(table.clone()));
    functions.insert("scene/artist".into(), grid.clone());
    functions.insert(
        "saved-composite".into(),
        FunctionDef::Composite(Composite {
            calls: vec![crate::function::Call {
                id: "read".into(),
                function_id: shared.clone(),
                ..Default::default()
            }],
            ..Default::default()
        }),
    );
    let restored = DocumentState::from_function_data(static_scene(), data).unwrap();
    let after = restored.function_data().unwrap().function_graph.functions;
    assert!(!after.contains_key(&unused));
    assert_eq!(after[&shared], grid);
    assert_eq!(after[&other], grid);
    assert_eq!(after[&custom], FunctionDef::Table(table));
    assert_eq!(after["scene/artist"], grid);
}

#[test]
fn retaining_a_deleted_motion_shares_unrelated_library_meshes() {
    let state = complete();
    let mut data = state.function_data().unwrap();
    let grid = state.mesh_shape(&state.binding_order()[0]).unwrap();
    data.function_graph.functions.insert(
        "detached-grid".into(),
        crate::function::FunctionDef::Table(grid.definition.clone()),
    );
    let before = DocumentState::from_function_data(static_scene(), data).unwrap();
    let mut draft = before.builder();
    draft
        .edit_motion(MotionEdit::DeleteClip { clip: id(30) })
        .unwrap();
    let frozen = draft.freeze().unwrap();
    let after = &frozen.state.content.function_library;
    assert!(Arc::ptr_eq(
        &before.content.function_library["detached-grid"],
        &after["detached-grid"]
    ));
    let root = &before.motion_source(&id(30)).unwrap().function_id;
    assert!(after.contains_key(root));
    assert!(
        frozen.writes.estimated_bytes()
            >= 2 * std::mem::size_of::<Content>()
                + 2 * std::mem::size_of::<crate::function::FunctionDef>()
    );
}

#[test]
fn part_opacity_resolves_real_parameter_and_guards_new_aliases() {
    use crate::function::{PropertyAddress, PropertyKey as K};
    let part = K::PartOpacity { part: id(2) };
    let parameter = K::Parameter { parameter: id(4) };
    let setup = || {
        let mut input = owned();
        input.parts[0].runtime_id = input.parameters[0].runtime_id.clone();
        input
    };
    let state = DocumentState::from_owned(setup()).unwrap();
    let mut input = setup();
    let list = state.properties(PropertyHost::Motion(&id(30))).unwrap();
    let alias = list.iter().find(|d| d.key == part).unwrap();
    assert_eq!(alias.resolved.as_ref(), Some(&parameter));
    assert_eq!(alias.unavailable, Some("BINDING_CONFLICT"));
    assert_eq!(alias.applications, [id(31)]);
    let slot = state
        .property_slot(&PropertyAddress::State {
            key: part.clone(),
            application: None,
            blend: None,
        })
        .unwrap();
    assert!(
        matches!(slot.address,PropertyAddress::State{key,blend:Some(ExpressionBlend::Overwrite),..}if key==parameter)
    );
    let mut alias = input.motions[0].tracks[0].clone();
    alias.id = id(71);
    alias.initial.id = id(72);
    alias.segments = Arc::new(vec![]);
    alias.target = MotionTrackTarget::Property { key: part.clone() };
    input.motions[0].push_curve_track(alias);
    let mut b = state.builder();
    assert_eq!(
        b.replace_authored_motion(input.motions[0].clone())
            .unwrap_err()
            .code,
        "BINDING_CONFLICT"
    );
    // Previous order is preserved when importing a file that already has both.
    let imported = DocumentState::from_owned(input).unwrap();
    let mut clip = imported.motion(&id(30)).unwrap().clone();
    clip.tracks[1].initial.value = 0.25;
    let mut b = imported.builder();
    b.replace_authored_motion(clip).unwrap();
    b.freeze().unwrap();
}

#[test]
fn part_opacity_virtual_channel_reports_missing_pose_host() {
    use crate::function::PropertyKey as K;
    let mut input = owned();
    input.pose = None;
    let state = DocumentState::from_owned(input).unwrap();
    for (host, reason) in [
        (
            PropertyHost::Parameter(&id(4)),
            Some("POSE_PLAYBACK_REQUIRED"),
        ),
        (PropertyHost::Motion(&id(30)), None),
    ] {
        let d = state
            .properties(host)
            .unwrap()
            .into_iter()
            .find(|d| matches!(d.key, K::PartOpacity { .. }))
            .unwrap();
        assert_eq!(d.unavailable, reason);
        assert_eq!(d.diagnostic, Some("PART_OPACITY_WITHOUT_POSE"));
        assert!(d.resolved.is_none());
    }
}
