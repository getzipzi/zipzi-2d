use zipzi_core::skeleton::{
    Bone, BoneDisplay, BoneLocal, BoneRecord, Inherit, Placeholder, RigPoseInput, Skeleton, Skin,
    SkinEntry, Slot, SlotMember, SlotSelection,
};
use zipzi_core::state::{
    skeletal_records_from_import, AssetContent, AssetRecord, DocumentState, OwnedDocument,
    RecordChange, RecordDomain, RecordWrite, ResourceKey, RootDomain,
};
use zipzi_core::{DrawableFrame, FrameEvaluator, Mesh, Part, SceneReference, Vec2};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn bone(n: u32, parent: Option<u32>, x: f32) -> Bone {
    Bone {
        id: id(n),
        name: format!("bone{n}"),
        parent_id: (parent.map(id)).map(zipzi_core::SpaceParentId::Bone),
        length: 5.,
        surface_anchor: None,
        motion_space: None,
        inherit: Inherit::Normal,
        setup: BoneLocal {
            x: x.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn two_bone_ik(
    upper: Bone,
    lower: Bone,
    target: [f64; 2],
    mix: f32,
    bend_positive: bool,
) -> DocumentState {
    use zipzi_core::skeleton::{BoneRecord, ConstraintChannel, ConstraintKind, RigConstraint};

    let mut target_bone = bone(42, None, target[0] as f32);
    target_bone.setup.y = target[1];
    DocumentState::from_owned(OwnedDocument {
        id: id(1),
        parts: vec![Part {
            id: id(2),
            runtime_id: "rig".into(),
            ..Default::default()
        }],
        skeletal: zipzi_core::skeleton::SkeletalRecords {
            bones: [upper, lower, target_bone]
                .into_iter()
                .map(|bone| BoneRecord {
                    part_id: Some(id(2).into()),
                    bone,
                    display: None,
                    skin_required: false,
                })
                .collect(),
            skeletal_constraints: vec![RigConstraint {
                id: id(50),
                name: "aim".into(),
                target: id(42),
                bones: vec![id(40), id(41)],
                kind: ConstraintKind::Ik {
                    scale_y: Default::default(),
                },
                globals: vec![],
                setup: [
                    (ConstraintChannel::Mix, mix),
                    (
                        ConstraintChannel::BendPositive,
                        if bend_positive { 1. } else { 0. },
                    ),
                ]
                .into(),
                skin_required: false,
                legacy_spine_42: false,
            }],
            ..Default::default()
        },
        ..Default::default()
    })
    .unwrap()
}

#[test]
fn ik_calls_bind_the_chain_once_and_capture_pose_at_the_solver() {
    use zipzi_core::function::{FunctionDef, SourceKind, Target};
    for count in [1, 2] {
        let base = two_bone_ik(
            bone(40, None, 0.),
            bone(41, Some(40), 5.),
            [3., 5.],
            0.6,
            true,
        );
        let mut b = base.builder();
        let mut c = base.skeletal_constraint(&id(50)).unwrap().clone();
        c.bones.truncate(count);
        b.replace_skeletal_constraint(c.clone()).unwrap();
        let doc = b.freeze().unwrap().state;
        let binding = doc.constraint_binding(&c.id).unwrap();
        let program = doc.function_snapshot().unwrap();
        let root = &binding.instance_id;
        assert!(program.requires_session(root, "pose"));
        assert_eq!(
            program.sample(root, &Default::default()).unwrap_err().code,
            "FUNCTION_SESSION_REQUIRED"
        );
        let app = &program.instances()[root].applications[0];
        let Target::Rig { binding } = &app.target else {
            panic!()
        };
        assert_eq!(binding.bones, c.bones);
        assert_eq!(binding.target, c.target);
        let rows = doc.function_sources(&c.bones[0]).unwrap();
        let row = rows
            .iter()
            .find(|r| r.kind == SourceKind::RigConstraint)
            .unwrap();
        assert_eq!(row.path, ["solve"]);
        let FunctionDef::RigSolver(def) = program
            .definition(row.definition.as_ref().unwrap())
            .unwrap()
        else {
            panic!()
        };
        assert_eq!(def.solver, c.kind);
        let mut pose = zipzi_core::evaluation::EvaluatedRigPose {
            function_trace: Some(Default::default()),
            ..Default::default()
        };
        let status = FrameEvaluator::default().evaluate_rig_with_pose(
            &doc,
            &Default::default(),
            Default::default(),
            &mut Default::default(),
            &mut pose,
        );
        assert!(status.is_ok(), "{status:?}");
        let steps = &pose.function_trace.as_ref().unwrap().solvers;
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].applied.bone_ids, c.bones);
        assert_eq!(steps[0].target.as_ref().unwrap().world.origin, [3., 5.]);
        assert_eq!(steps[0].after.len(), count);
        assert_ne!(steps[0].before[0].world, steps[0].after[0].world);
        assert_eq!(steps[0].after[0].world, pose.worlds[0]);
    }
}

#[test]
fn two_bone_ik_only_drives_bones_when_it_can_solve_the_chain() {
    use zipzi_core::skeleton::TransformProperty;
    for (inherit, mix, drives) in [
        (Inherit::Normal, 1., true),
        (Inherit::Normal, 0., false),
        (Inherit::OnlyTranslation, 1., false),
    ] {
        let upper = bone(40, None, 0.);
        let mut lower = bone(41, Some(40), 5.);
        lower.inherit = inherit;
        let doc = two_bone_ik(upper.clone(), lower.clone(), [6., 4.], mix, true);
        let disabled = two_bone_ik(upper, lower, [6., 4.], 0., true);
        let rig = doc.prepared_rig().unwrap().unwrap();
        let effects = rig.bone_constraint_effects(Default::default()).unwrap();
        for effect in &effects[..2] {
            assert_eq!(effect.active, drives);
            for property in [
                TransformProperty::X,
                TransformProperty::Y,
                TransformProperty::Rotate,
                TransformProperty::ScaleX,
                TransformProperty::ScaleY,
            ] {
                assert_eq!(effect.drives(property), drives);
            }
        }
        let before = disabled.prepared_rig().unwrap().unwrap().setup_worlds();
        assert_eq!(rig.setup_worlds() == before, !drives);
        if drives {
            let [x, y] = rig.setup_worlds()[1].point([5., 0.]);
            assert!((x - 6.).hypot(y - 4.) < 1e-5);
        }
    }
}

#[test]
fn two_bone_ik_preserves_a_forward_evaluated_tip_with_mirror_and_shear() {
    for scale_x in [-1., 1.] {
        for axis_angle in [-60., 60.] {
            let mut upper = bone(40, None, 0.);
            upper.setup.scale_x = scale_x;
            let mut lower = bone(41, Some(40), 5.);
            lower.setup.shear_x = 20.;
            lower.setup.rotation = axis_angle - lower.setup.shear_x;
            let baseline = two_bone_ik(upper.clone(), lower.clone(), [0., 0.], 0., true);
            let expected =
                baseline.prepared_rig().unwrap().unwrap().setup_worlds()[1].point([5., 0.]);
            assert!((expected[0] - 7.5 * f64::from(scale_x)).abs() < 1e-5);
            let bend_positive = axis_angle * scale_x > 0.;
            let doc = two_bone_ik(upper, lower, expected, 1., bend_positive);
            let rig = doc.prepared_rig().unwrap().unwrap();
            let [x, y] = rig.setup_worlds()[1].point([5., 0.]);
            assert!(
                (x - expected[0]).hypot(y - expected[1]) < 1e-5,
                "{scale_x}, {axis_angle}: {x}, {y} vs {expected:?}"
            );
        }
    }
}

fn mesh(n: u32) -> Mesh {
    Mesh {
        id: id(n),
        runtime_id: format!("mesh{n}"),
        part_id: id(2),
        texture_asset_id: SceneReference::Resolved { object_id: id(3) },
        vertex_ids: vec![1, 2, 3],
        triangles: vec![[1, 2, 3]],
        base_positions: vec![Vec2::new(1., 0.), Vec2::new(2., 0.), Vec2::new(1., 1.)],
        uvs: vec![Vec2::default(); 3],
        ..Default::default()
    }
}
fn slot(n: u32, key: Option<u32>) -> Slot {
    Slot {
        draw_order: 0,
        members: Default::default(),
        legacy_attachment_ties: false,
        id: id(n),
        name: format!("slot{n}"),
        bone_id: id(6),
        placeholders: key
            .into_iter()
            .map(|i| Placeholder {
                id: id(i),
                name: "open".into(),
            })
            .collect(),
        setup_placeholder_id: key.map(id),
        color: [1., 0.5, 1., 0.75],
        dark_color: None,
    }
}
fn mesh_member(mesh: u32) -> SlotMember {
    SlotMember::Mesh {
        mesh_id: id(mesh),
        name: format!("mesh{mesh}"),
        region: false,
        timeline_source: None,
    }
}
fn entry(slot: u32, key: u32, target: u32) -> SkinEntry {
    SkinEntry {
        slot_id: id(slot),
        placeholder_id: id(key),
        target_id: id(target),
    }
}
fn bone_record(bone: Bone) -> BoneRecord {
    BoneRecord {
        bone,
        part_id: Some(id(2).into()),
        skin_required: false,
        display: None,
    }
}

fn setup() -> OwnedDocument {
    let mut rig = Skeleton {
        bones: vec![bone(6, Some(5), 2.), bone(5, None, 3.)],
        ..Default::default()
    };
    rig.slots = vec![slot(10, Some(11)), slot(12, None), slot(13, Some(14))];
    for (rank, slot) in rig.slots.iter_mut().enumerate() {
        slot.draw_order = rank as i32;
    }
    rig.slots[0].members = vec![mesh_member(20), mesh_member(21)].into();
    rig.slots[2].members.push(mesh_member(22));
    rig.default_skin_id = Some(id(18));
    rig.skins = vec![
        Skin {
            id: id(18),
            name: "default".into(),
            entries: vec![entry(10, 11, 20), entry(13, 14, 22)],
        },
        Skin {
            id: id(19),
            name: "alternate".into(),
            entries: vec![entry(10, 11, 21)],
        },
    ];
    OwnedDocument {
        id: id(1),
        skeletal: skeletal_records_from_import(id(2).into(), rig).unwrap(),
        parts: vec![Part {
            id: id(2),
            runtime_id: "rig_part".into(),
            ..Default::default()
        }],
        assets: vec![AssetRecord {
            id: id(3),
            name: "page".into(),
            content: AssetContent::Image {
                resource: ResourceKey::new(),
                width: 1,
                height: 1,
            },
        }],
        meshes: [22, 21, 20]
            .map(|n| Mesh {
                parent_id: Some(zipzi_core::SpaceParentId::Bone(id(6))),
                ..mesh(n)
            })
            .to_vec(),
        ..Default::default()
    }
}
fn draw(frame: &DrawableFrame, n: u32) -> &zipzi_core::Drawable {
    frame.drawables.iter().find(|d| d.id == id(n)).unwrap()
}
#[test]
fn slot_setup_edits_share_geometry_and_match_full_evaluation() {
    use std::sync::Arc;
    let base = DocumentState::from_owned(setup()).unwrap();
    let evaluate = |doc: &DocumentState| {
        let mut out = DrawableFrame::default();
        assert!(FrameEvaluator::default()
            .evaluate(doc, &Default::default(), &mut out)
            .is_ok());
        out
    };
    let original = evaluate(&base);
    let mut builder = base.builder();
    for (priority, key, color) in [(17, Some(id(11)), [0.5; 4]), (-3, None, [1.; 4])] {
        let mut owned = setup();
        let slot = &mut owned.skeletal.slots[0];
        slot.draw_order = priority;
        slot.setup_placeholder_id = key;
        slot.color = color;
        builder.replace_slot(slot.clone()).unwrap();
        let next = builder.preview().unwrap();
        assert_eq!(next.canvas_topology_id(), base.canvas_topology_id());
        let actual = evaluate(&next);
        assert_eq!(actual, evaluate(&DocumentState::from_owned(owned).unwrap()));
        assert!(Arc::ptr_eq(
            &draw(&original, 22).indices,
            &draw(&actual, 22).indices
        ));
        assert_eq!(actual.slot_draw_orders[0], priority);
    }
    for (key, color) in [(Some(id(14)), [1.; 4]), (None, [f32::NAN; 4])] {
        let mut builder = base.builder();
        let mut slot = base.slot(&id(10)).unwrap().clone();
        slot.setup_placeholder_id = key;
        slot.color = color;
        builder.replace_slot(slot).unwrap();
        assert!(builder.freeze().is_err());
    }
}

#[test]
fn frames_follow_slot_order_pose_skin_and_visibility_without_changing_the_snapshot() {
    let doc = DocumentState::from_owned(setup()).unwrap();
    let mut evaluator = FrameEvaluator::default();
    let mut setup_frame = DrawableFrame::default();
    assert!(evaluator
        .evaluate(&doc, &Default::default(), &mut setup_frame)
        .is_ok());
    let mouth = draw(&setup_frame, 20);
    assert_eq!(mouth.positions[0], Vec2::new(6., 0.));
    assert_eq!((mouth.opacity, mouth.multiply_color[1]), (0.75, 0.5));
    assert!(mouth.render_order < draw(&setup_frame, 22).render_order);
    assert_eq!(setup_frame.slot_members, [Some(0), None, Some(0)]);
    assert_eq!(draw(&setup_frame, 22).draw_order, 2);
    assert!(draw(&setup_frame, 21).indices.is_empty());
    let rig = doc.prepared_rig().unwrap().unwrap();
    assert_eq!(
        rig.slot_members(None, &[]).unwrap(),
        [Some(0), None, Some(0)]
    );
    let tree = rig.bone_tree();
    let mut locals = tree.setup().to_vec();
    locals[1].rotation = 90.;
    let skin = id(19);
    assert_eq!(
        rig.slot_members(Some(&skin), &[]).unwrap(),
        [Some(1), None, Some(0)]
    );
    let input = RigPoseInput {
        skin_id: Some(&skin),
        locals: Some(&locals),
        slots: &[],
        ..Default::default()
    };
    let mut frame = DrawableFrame::default();
    assert!(evaluator
        .evaluate_rig(&doc, &Default::default(), input, &mut frame)
        .is_ok());
    let p = draw(&frame, 21).positions[0];
    assert!((p.x - 3.).abs() < 1e-5 && (p.y - 3.).abs() < 1e-5);
    assert!(draw(&frame, 20).indices.is_empty());
    assert_eq!(draw(&frame, 20).positions.len(), 3);
    assert!(draw(&frame, 22).visible, "fallback to default skin");
    let s = id(10);
    let clear = [SlotSelection {
        slot_id: &s,
        placeholder_id: None,
    }];
    assert!(evaluator
        .evaluate_rig(
            &doc,
            &Default::default(),
            RigPoseInput {
                slots: &clear,
                ..input
            },
            &mut frame
        )
        .is_ok());
    assert!(!draw(&frame, 21).visible && draw(&frame, 21).indices.is_empty());
    assert!(draw(&frame, 22).visible);
    let before = frame.clone();
    assert!(!evaluator
        .evaluate_rig(
            &doc,
            &Default::default(),
            RigPoseInput {
                skin_id: Some("missing"),
                ..input
            },
            &mut frame
        )
        .is_ok());
    assert_eq!(frame, before);
    assert!(evaluator
        .evaluate(&doc, &Default::default(), &mut frame)
        .is_ok());
    assert_eq!(frame, setup_frame);
    let mut builder = doc.builder();
    let mut part = doc.part(&id(2)).unwrap().clone();
    part.enabled = false;
    builder.replace_part(part).unwrap();
    let hidden = builder.freeze().unwrap().state;
    assert!(evaluator
        .evaluate(&hidden, &Default::default(), &mut frame)
        .is_ok());
    assert!(frame.drawables.iter().all(|d| !d.visible));
}
#[test]
fn editing_bones_invalidates_only_the_new_snapshot() {
    let doc = DocumentState::from_owned(setup()).unwrap();
    let original = doc.bone(&id(6)).unwrap().clone();
    let mut builder = doc.builder();
    builder.replace_bone(original.clone(), None).unwrap();
    let same = builder.freeze().unwrap();
    assert!(same.writes.is_empty());
    let old = doc.prepared_rig().unwrap().unwrap();
    let mut bone = original;
    bone.setup.x = 7.;
    let mut edit = doc.builder();
    edit.replace_bone(bone, None).unwrap();
    let changed = edit.freeze().unwrap();
    assert!(!changed.writes.root_changed(RootDomain::SkinSettings));
    assert_eq!(
        changed.writes.records(),
        &[RecordWrite {
            domain: RecordDomain::Bone,
            id: id(6),
            change: RecordChange::Replaced,
        }]
    );
    assert!(changed.writes.estimated_bytes() > 0);
    assert_ne!(
        doc.evaluation_layout_id(),
        changed.state.evaluation_layout_id()
    );
    assert_eq!(old.setup_worlds()[0].origin, [5., 0.]);
    assert_eq!(
        changed
            .state
            .prepared_rig()
            .unwrap()
            .unwrap()
            .setup_worlds()[0]
            .origin,
        [10., 0.]
    );
}

#[test]
fn bone_display_edits_reuse_prepared_geometry_and_track_only_the_bone() {
    let doc = DocumentState::from_owned(setup()).unwrap();
    let prepared = doc.prepared_rig().unwrap().unwrap();
    let display = BoneDisplay {
        icon: "circle".into(),
        ..Default::default()
    };
    let mut builder = doc.builder();
    builder
        .replace_bone(doc.bone(&id(5)).unwrap().clone(), Some(display.clone()))
        .unwrap();
    let changed = builder.freeze().unwrap();
    assert_eq!(
        changed.writes.records(),
        &[RecordWrite {
            domain: RecordDomain::Bone,
            id: id(5),
            change: RecordChange::Replaced,
        }]
    );
    assert!(!changed.writes.animation_inputs_changed());
    assert!(!changed.writes.root_changed(RootDomain::SkinSettings));
    assert_eq!(
        changed.state.evaluation_layout_id(),
        doc.evaluation_layout_id()
    );
    assert!(std::ptr::eq(
        prepared,
        changed.state.prepared_rig().unwrap().unwrap()
    ));
    assert!(doc.bone_record(&id(5)).unwrap().display.is_none());
    assert_eq!(
        changed.state.bone_record(&id(5)).unwrap().display.as_ref(),
        Some(&display)
    );
    assert_eq!(changed.state.rig().unwrap().bone_display[&id(5)], display);
    assert!(std::ptr::eq(
        doc.rig().unwrap().slots[0].members.as_ptr(),
        changed.state.rig().unwrap().slots[0].members.as_ptr(),
    ));
    assert!(std::ptr::eq(
        doc.bone(&id(6)).unwrap(),
        changed.state.bone(&id(6)).unwrap()
    ));
}

#[test]
fn legacy_display_admission_validates_owned_entries() {
    for n in [5, 99] {
        let mut input = setup();
        let skeleton = Skeleton {
            bones: input
                .skeletal
                .bones
                .into_iter()
                .map(|record| record.bone)
                .collect(),
            bone_display: [(
                id(n),
                BoneDisplay {
                    icon_rotation: f32::NAN,
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        };
        input.skeletal.bones = skeletal_records_from_import(id(2).into(), skeleton)
            .unwrap()
            .bones;
        let result = DocumentState::from_owned(input);
        if n == 5 {
            assert_eq!(result.unwrap_err().code, "INVALID_BONE_DISPLAY");
        } else {
            assert!(!result
                .unwrap()
                .rig()
                .unwrap()
                .bone_display
                .contains_key(&id(n)));
        }
    }
}

#[test]
fn attachment_mesh_deletion_reviews_and_removes_only_its_mappings() {
    use zipzi_core::document::{DeletionField, DeletionKind, DeletionRequest, DeletionTarget};
    let mut input = setup();
    let rig = &mut input.skeletal;
    rig.slots[0].placeholders.push(Placeholder {
        id: id(41),
        name: "Spare".into(),
    });
    rig.skins[1].skin.entries.push(entry(10, 41, 20));
    let doc = DocumentState::from_owned(input).unwrap();
    let request = DeletionRequest {
        roots: vec![DeletionTarget::Mesh(id(20))],
        ..Default::default()
    };
    let report = doc
        .analyze_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    assert!(report.structural_blockers.is_empty());
    assert!(report
        .removed
        .iter()
        .any(|r| r.object.kind == DeletionKind::Mesh && r.object.id == id(20)));
    assert_eq!(
        report
            .rewritten
            .iter()
            .filter(|r| matches!(r.field, DeletionField::SkinMapping { .. }))
            .count(),
        2
    );
    let mut edit = doc.builder();
    edit.edit_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    let deleted = edit.freeze().unwrap().state;
    assert!(deleted.mesh(&id(20)).is_none());
    assert!(deleted.slot_member(&id(20)).is_none());
    assert_eq!(deleted.skin(&id(18)).unwrap().entries, [entry(13, 14, 22)]);
    assert_eq!(deleted.skin(&id(19)).unwrap().entries, [entry(10, 11, 21)]);
    assert_eq!(
        deleted
            .slot(&id(10))
            .unwrap()
            .members
            .iter()
            .map(SlotMember::target_id)
            .collect::<Vec<_>>(),
        [id(21)]
    );
    assert!(deleted.mesh(&id(21)).is_some());
    for locked in [2, 10, 20] {
        let mut edit = doc.builder();
        let mut flags = doc.editor_state().clone();
        flags.objects.entry(id(locked)).or_default().locked = true;
        edit.set_editor_state(flags).unwrap();
        let locked_doc = edit.freeze().unwrap().state;
        let mut edit = locked_doc.builder();
        let outcome = edit
            .review_deletion(&request, Default::default(), &Default::default())
            .unwrap();
        assert!(outcome
            .report
            .blockers
            .iter()
            .any(|b| b.source_id == id(locked)));
        assert!(edit.freeze().unwrap().writes.is_empty());
        let error = locked_doc
            .builder()
            .edit_deletion(&request, Default::default(), &Default::default())
            .unwrap_err();
        assert_eq!(
            (error.code.as_str(), error.message),
            ("OBJECT_LOCKED", id(locked))
        );
    }
}

#[test]
fn scene_lock_parents_follow_slot_membership_changes_in_a_candidate() {
    let mut input = setup();
    input.meshes.push(mesh(23));
    let base = DocumentState::from_owned(input).unwrap();
    let mesh = id(23);
    let slot = id(12);
    base.visit_scene_lock_parents(std::iter::once(mesh.as_str()), |_, parents| {
        assert!(parents.hierarchy().next().is_none());
    });

    let mut builder = base.builder();
    builder.add_mesh_member(&slot, &mesh).unwrap();
    let mut flags = base.editor_state().clone();
    flags.objects.entry(slot.clone()).or_default().locked = true;
    builder.set_editor_state(flags).unwrap();
    let error = builder.authoring_unlocked(&mesh).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.message.as_str()),
        ("OBJECT_LOCKED", slot.as_str())
    );

    let updated = builder.freeze().unwrap().state;
    updated.visit_scene_lock_parents(std::iter::once(mesh.as_str()), |_, parents| {
        assert_eq!(parents.hierarchy().collect::<Vec<_>>(), [slot.as_str()]);
    });
    base.visit_scene_lock_parents(std::iter::once(mesh.as_str()), |_, parents| {
        assert!(parents.hierarchy().next().is_none());
    });
}

#[test]
fn locked_parent_blocks_deformation_sibling_reorder_and_child_bone_duplication() {
    use zipzi_core::document::HierarchyProjection;
    let mut input = setup();
    input.skeletal.bones.push(bone_record(bone(7, Some(6), 1.)));
    let doc = DocumentState::from_owned(input).unwrap();
    let mut flags = doc.editor_state().clone();
    flags.objects.entry(id(6)).or_default().locked = true;
    let mut builder = doc.builder();
    builder.set_editor_state(flags).unwrap();
    let locked = builder.freeze().unwrap().state;
    let reorder = |doc: &DocumentState| {
        let mut builder = doc.builder();
        builder.reorder_siblings(HierarchyProjection::Deformer, &[id(20)], &id(22), false)?;
        builder.freeze()
    };
    let error = reorder(&locked).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.message),
        ("OBJECT_LOCKED", id(6))
    );
    assert!(!reorder(&doc).unwrap().writes.is_empty());

    let error = locked.builder().duplicate_bone_subtree(&id(7)).unwrap_err();
    assert_eq!(
        (error.code.as_str(), error.message),
        ("OBJECT_LOCKED", id(6))
    );
    let mut builder = doc.builder();
    let copy = builder.duplicate_bone_subtree(&id(7)).unwrap();
    let duplicated = builder.freeze().unwrap().state;
    assert_eq!(
        duplicated.bone(&copy).unwrap().parent_id,
        zipzi_core::SpaceParentId::bone(id(6))
    );
}

#[test]
fn deleting_a_mesh_keeps_linked_and_animated_slot_content_protected() {
    use zipzi_core::document::{DeletionRequest, DeletionTarget, MotionClipView};
    use zipzi_core::skeleton::{AttachmentKey, AttachmentTrack, SkeletalChannels, SkeletalMotion};
    let mut input = setup();
    let rig = &mut input.skeletal;
    let SlotMember::Mesh {
        timeline_source, ..
    } = &mut rig.slots[0].members[1]
    else {
        unreachable!()
    };
    *timeline_source = Some(id(20));
    input.motions.push(MotionClipView {
        id: id(52),
        name: "Equip".into(),
        duration: 1. / 30.,
        fps: 30.,
        looping: false,
        restricted_beziers: false,
        fade_in: Some(0.),
        fade_out: Some(0.),
        execution_order: Vec::new(),
        track_order: vec![],
        tracks: Default::default(),
        events: Default::default(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: Some(SkeletalMotion {
            binding_name: "Equip".into(),
            channels: SkeletalChannels {
                attachments: vec![AttachmentTrack {
                    id: id(50),
                    slot: id(10),
                    keys: vec![AttachmentKey {
                        id: id(51),
                        time: 0.,
                        placeholder_id: Some(id(11)),
                    }],
                }],
                ..Default::default()
            }
            .into(),
        }),
    });
    let doc = DocumentState::from_owned(input).unwrap();
    let request = DeletionRequest {
        roots: vec![DeletionTarget::Mesh(id(20))],
        ..Default::default()
    };
    let mut edit = doc.builder();
    let outcome = edit
        .review_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    let blockers = &outcome.report.structural_blockers;
    assert!(blockers.iter().any(|b| b.object_id == id(21)));
    assert!(blockers
        .iter()
        .any(|b| b.object_id == doc.skeletal_motion_by_name("Equip").unwrap().id));
    assert!(edit.freeze().unwrap().writes.is_empty());
}

#[test]
fn deletion_reports_bone_users_and_removes_an_unreferenced_leaf() {
    use zipzi_contract::authoring::ObjectKind;
    use zipzi_core::document::DeletionRequest;
    let doc = DocumentState::from_owned(setup()).unwrap();
    let request = |doc: &DocumentState, n| DeletionRequest {
        roots: vec![doc.deletion_target(ObjectKind::Bone, &id(n)).unwrap()],
        ..Default::default()
    };
    let report = doc
        .analyze_deletion(&request(&doc, 5), Default::default(), &Default::default())
        .unwrap();
    assert!(report
        .structural_blockers
        .iter()
        .any(|b| b.code == "BONE_IN_USE" && b.object_id == id(6)));

    let mut edit = doc.builder();
    edit.create_bone(Some(id(2).into()), bone(7, Some(6), 0.))
        .unwrap();
    let with_leaf = edit.freeze().unwrap().state;
    let mut edit = with_leaf.builder();
    edit.edit_deletion(
        &request(&with_leaf, 7),
        Default::default(),
        &Default::default(),
    )
    .unwrap();
    let removed = edit.freeze().unwrap();
    assert_eq!(
        removed.writes.records(),
        &[RecordWrite {
            domain: RecordDomain::Bone,
            id: id(7),
            change: RecordChange::Deleted,
        }]
    );
    assert!(with_leaf.bone(&id(7)).is_some());
    assert!(removed.state.bone(&id(7)).is_none());
    assert_eq!(removed.state.rig(), doc.rig());
}
#[test]
fn deleting_a_bone_branch_preserves_sibling_order_and_the_original_snapshot() {
    use zipzi_contract::authoring::ObjectKind;
    use zipzi_core::document::DeletionRequest;
    let mut owned = setup();
    let rig = &mut owned.skeletal;
    rig.bones.extend([
        bone_record(bone(70, Some(5), 0.)),
        bone_record(bone(71, Some(5), 0.)),
        bone_record(bone(72, Some(70), 0.)),
    ]);
    let doc = DocumentState::from_owned(owned).unwrap();
    let original = doc.rig().unwrap();
    let request = DeletionRequest {
        roots: [72, 70]
            .into_iter()
            .map(|n| doc.deletion_target(ObjectKind::Bone, &id(n)).unwrap())
            .collect(),
        ..Default::default()
    };
    let mut builder = doc.builder();
    builder
        .edit_deletion(&request, Default::default(), &Default::default())
        .unwrap();
    let result = builder.freeze().unwrap();
    let projected = &result.state.rig().unwrap().bones;
    let surviving = [6, 5, 71].map(id);
    assert_eq!(result.state.bone_order(), surviving);
    assert!(projected.iter().map(|bone| &bone.id).eq(&surviving));
    assert_eq!(result.writes.records().len(), 2);
    assert!(doc.bone(&id(70)).is_some());
    assert!(doc.bone(&id(72)).is_some());
    assert!(original
        .bones
        .iter()
        .map(|bone| &bone.id)
        .eq(&[6, 5, 70, 71, 72].map(id)));
}

#[test]
fn moving_an_attachment_in_a_blank_document_returns_a_missing_record_error() {
    let doc = DocumentState::new(id(1), Default::default()).unwrap();
    assert_eq!(
        doc.builder()
            .move_mesh_to_slot(&id(15), &id(10))
            .unwrap_err()
            .code,
        "MISSING_RIG_ATTACHMENT"
    );
}

#[test]
fn native_slot_admission_preserves_order_and_reserves_every_placeholder_id() {
    let input = || {
        let mut input = setup();
        let count = 512;
        input
            .skeletal
            .slots
            .extend((0..count).map(|i| slot(1000 + i, Some(2000 + i))));
        input
    };
    let valid = DocumentState::from_owned(input()).unwrap();
    assert_eq!(valid.slot_order().last(), Some(&id(1511)));
    assert_eq!(valid.slot(&id(1511)).unwrap().placeholders[0].id, id(2511));
    // Collide with an existing placeholder, a later slot, or a later placeholder.
    for duplicate in [11, 1511, 2511] {
        let mut input = input();
        let first_added = input
            .skeletal
            .slots
            .iter_mut()
            .find(|slot| slot.id == id(1000))
            .unwrap();
        first_added.placeholders[0].id = id(duplicate);
        assert_eq!(
            DocumentState::from_owned(input).unwrap_err().code,
            "DUPLICATE_ID"
        );
    }
}

#[test]
fn skin_activation_checks_only_parts_of_changed_members() {
    use zipzi_core::skeleton::{BoneRecord, ConstraintKind, RigConstraint};

    let mut input = setup();
    input.parts.push(Part {
        id: id(40),
        runtime_id: "free".into(),
        ..Default::default()
    });
    input.skeletal.bones.push(BoneRecord {
        part_id: Some(id(40).into()),
        bone: bone(41, None, 0.),
        display: None,
        skin_required: true,
    });
    input.skeletal.skeletal_constraints.push(RigConstraint {
        id: id(42),
        name: "Follow".into(),
        target: id(5),
        bones: vec![id(41)],
        kind: ConstraintKind::Ik {
            scale_y: Default::default(),
        },
        setup: Default::default(),
        globals: vec![],
        skin_required: true,
        legacy_spine_42: false,
    });
    let doc = DocumentState::from_owned(input).unwrap();
    let mut draft = doc.builder();
    draft
        .set_skin_activation(&id(18), vec![id(5)], vec![id(42)])
        .unwrap();
    let mut flags = doc.editor_state().clone();
    flags.objects.entry(id(2)).or_default().locked = true;
    draft.set_editor_state(flags).unwrap();
    let locked = draft.freeze().unwrap().state;
    for (skin, bones, constraints) in [
        (18, vec![], vec![id(42)]),
        (18, vec![id(5)], vec![]),
        (19, vec![id(5)], vec![]),
        (19, vec![], vec![id(42)]),
    ] {
        let mut draft = locked.builder();
        assert_eq!(
            draft
                .set_skin_activation(&id(skin), bones, constraints)
                .unwrap_err()
                .code,
            "OBJECT_LOCKED"
        );
        assert!(draft.freeze().is_err());
    }
    let mut draft = locked.builder();
    draft
        .set_skin_activation(&id(18), vec![id(5), id(41)], vec![id(42)])
        .unwrap();
    let edited = draft.freeze().unwrap().state;
    assert_eq!(
        edited.skin_record(&id(18)).unwrap().bones.as_deref(),
        Some([id(5), id(41)].as_slice())
    );
}

#[test]
fn invalid_graph_edits_fail_before_publication() {
    let doc = DocumentState::from_owned(setup()).unwrap();
    let mut edit = doc.builder();
    edit.remove_part(&id(2)).unwrap();
    assert!(edit.freeze().is_err());
    let mut input = setup();
    input.skeletal.skins[1].skin.entries[0].placeholder_id = id(14);
    assert_eq!(
        DocumentState::from_owned(input).unwrap_err().code,
        "INVALID_RIG"
    );
    let mut input = setup();
    input.skeletal.slots[2].members.push(mesh_member(20));
    assert_eq!(
        DocumentState::from_owned(input).unwrap_err().code,
        "DUPLICATE_SLOT_MEMBER"
    );
    let mut input = setup();
    input.skeletal.bones[0].bone.parent_id = zipzi_core::SpaceParentId::bone(id(6));
    assert_eq!(
        DocumentState::from_owned(input).unwrap_err().code,
        "BONE_CYCLE"
    );
}

fn bind_preserving(
    doc: &DocumentState,
    children: &[u32],
    parent: u32,
) -> Result<DocumentState, zipzi_core::Status> {
    use zipzi_core::document::{ReparentEdit, ReparentStrategy, SceneEdit};
    let edit = ReparentEdit {
        strategy: ReparentStrategy::PreserveParameterDomain,
        context: Some(Default::default()),
        ..ReparentEdit::keep_local(children.iter().copied().map(id).collect(), id(parent))
    };
    let mut builder = doc.builder();
    builder.edit_scene(
        SceneEdit::Reparent { edit },
        Default::default(),
        &Default::default(),
    )?;
    Ok(builder.freeze()?.state)
}

#[test]
fn bone_parent_evaluates_rigid_mesh_and_warp_subtree_once_in_the_constrained_frame() {
    use zipzi_core::{Transform, WarpTransform};
    let mut owned = setup();
    let rig = &mut owned.skeletal;
    rig.bones[0].bone.setup = BoneLocal {
        x: 7.,
        y: -2.,
        rotation: 31.,
        scale_x: -1.5,
        scale_y: 0.8,
        shear_y: 19.,
        ..Default::default()
    };
    rig.bones.push(bone_record(bone(7, Some(5), 12.)));
    rig.skeletal_constraints
        .push(zipzi_core::skeleton::RigConstraint {
            id: id(50),
            name: "aim".into(),
            target: id(7),
            bones: vec![id(6)],
            kind: zipzi_core::skeleton::ConstraintKind::Ik {
                scale_y: Default::default(),
            },
            globals: vec![],
            setup: Default::default(),
            skin_required: false,
            legacy_spine_42: false,
        });
    let grid = vec![
        Vec2::new(-3., -1.),
        Vec2::new(9., -1.),
        Vec2::new(-3., 5.),
        Vec2::new(9., 5.),
    ];
    owned.transforms.push(Transform {
        id: id(40),
        runtime_id: "warp".into(),
        part_id: Some(id(2).into()),
        warp: WarpTransform {
            rows: 1,
            columns: 1,
            quad: false,
            points: grid.clone(),
            bezier: None,
        },
        ..Default::default()
    });
    owned.meshes.push(mesh(30));
    let mut nested = mesh(31);
    nested.parent_id = zipzi_core::SpaceParentId::warp(id(40));
    nested.base_positions = vec![
        Vec2::new(0., 0.),
        Vec2::new(0.6, 0.4),
        Vec2::new(1.25, -0.2),
    ];
    owned.meshes.push(nested);
    let base = DocumentState::from_owned(owned).unwrap();
    let mut evaluator = FrameEvaluator::default();
    let mut before = DrawableFrame::default();
    assert!(evaluator
        .evaluate(&base, &Default::default(), &mut before)
        .is_ok());
    let bound = bind_preserving(&base, &[30, 40], 6).unwrap();
    assert_eq!(bound.mesh(&id(31)), base.mesh(&id(31)));
    let rig = bound.prepared_rig().unwrap().unwrap();
    let mut locals = rig.bone_tree().setup().to_vec();
    let before_world = rig.setup_worlds()[0];
    let mut frame = DrawableFrame::default();
    for angle in [0., 52., -114.] {
        locals[1].rotation = angle;
        locals[2].y = f64::from(angle * 0.1);
        let pose = RigPoseInput {
            locals: Some(&locals),
            ..Default::default()
        };
        let after_world = rig.pose_worlds(pose).unwrap()[0];
        assert!(evaluator
            .evaluate_rig(&bound, &Default::default(), pose, &mut frame)
            .is_ok());
        let compare = |a: &[Vec2], b: &[Vec2]| {
            assert_eq!(a.len(), b.len());
            for (old, new) in a.iter().zip(b) {
                let local = before_world
                    .inverse_point([old.x.into(), old.y.into()])
                    .unwrap();
                let [x, y] = after_world.point(local);
                assert!(
                    (new.x as f64 - x).hypot(new.y as f64 - y) < 2e-5,
                    "{angle}: {old:?} -> {new:?}, expected {x}, {y}"
                );
            }
        };
        for n in [30, 31] {
            compare(&draw(&before, n).positions, &draw(&frame, n).positions);
        }
        compare(&grid, &frame.deformers[0].points);
    }
    let reparented = bind_preserving(&base, &[20], 5).unwrap();
    assert_eq!(reparented.mesh(&id(20)).unwrap().parent(), id(5));
    assert_eq!(reparented.rig(), base.rig());
    assert!(evaluator
        .evaluate(&reparented, &Default::default(), &mut frame)
        .is_ok());
    for (p, q) in draw(&frame, 20)
        .positions
        .iter()
        .zip(&draw(&before, 20).positions)
    {
        assert!((p.x - q.x).hypot(p.y - q.y) < 2e-5);
    }
    let mut singular = bound.bone(&id(5)).unwrap().clone();
    singular.setup.scale_x = 0.;
    let mut builder = base.builder();
    builder.replace_bone(singular, None).unwrap();
    let singular = builder.freeze().unwrap().state;
    assert_eq!(
        bind_preserving(&singular, &[30], 5).unwrap_err().code,
        "SINGULAR_PARENT"
    );
    assert_eq!(singular.scene_deformer_parent(&id(30)), Some(""));
}

#[test]
fn preserving_a_bone_parent_uses_the_captured_parameter_pose_and_ik_target() {
    use zipzi_core::document::{
        ConversionDomain, ReparentContext, ReparentEdit, ReparentStrategy, SceneEdit,
    };
    use zipzi_core::{BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack};

    let mut owned = setup();
    owned.meshes.push(mesh(30));
    owned.transforms.push(zipzi_core::Transform {
        id: id(40),
        runtime_id: "sleeve".into(),
        part_id: Some(id(2).into()),
        parent_id: Some(zipzi_core::SpaceParentId::Bone(id(6))),
        warp: zipzi_core::WarpTransform {
            rows: 1,
            columns: 1,
            quad: false,
            bezier: None,
            points: vec![
                Vec2::new(0., 0.),
                Vec2::new(1., 0.),
                Vec2::new(0., 1.),
                Vec2::new(1., 1.),
            ],
        },
        ..Default::default()
    });
    let rig = &mut owned.skeletal;
    rig.bones.push(bone_record(bone(7, Some(5), 12.)));
    rig.skeletal_constraints
        .push(zipzi_core::skeleton::RigConstraint {
            id: id(50),
            name: "aim".into(),
            target: id(7),
            bones: vec![id(6)],
            kind: zipzi_core::skeleton::ConstraintKind::Ik {
                scale_y: Default::default(),
            },
            setup: Default::default(),
            globals: vec![],
            skin_required: false,
            legacy_spine_42: false,
        });
    for (bone, parameter, binding) in [(5, 51, 52), (7, 53, 54)] {
        owned.parameters.push(Parameter {
            id: id(parameter),
            runtime_id: format!("p{parameter}"),
            maximum: 1.,
            ..Default::default()
        });
        let axis = BindingAxis::new(id(parameter), vec![0., 1.]);
        let setup = rig
            .bones
            .iter()
            .find(|record| record.bone.id == id(bone))
            .unwrap()
            .bone
            .setup;
        let poses = axis
            .samples
            .iter()
            .map(|sample| BoneLocal {
                y: setup.y + f64::from(sample.value) * 10.,
                ..setup
            })
            .collect::<Vec<_>>();
        owned.scene_bindings.push(SceneBinding {
            id: id(binding),
            axes: vec![axis],
            track: SceneTrack::Properties(zipzi_core::ShapeSamples::bone(
                id(bone),
                false,
                &zipzi_core::skeleton::BoneChannel::ALL[..7],
                &poses,
            )),
        });
    }
    let source = DocumentState::from_owned(owned).unwrap();
    let preserve = |source: &DocumentState, context: ReparentContext, strategy| {
        let mut builder = source.builder();
        builder.edit_scene(
            SceneEdit::Reparent {
                edit: ReparentEdit {
                    context: Some(context),
                    strategy,
                    ..ReparentEdit::keep_local(vec![id(30)], id(6))
                },
            },
            Default::default(),
            &Default::default(),
        )?;
        Ok::<_, zipzi_core::Status>(builder.freeze()?.state)
    };
    let context = ReparentContext {
        parameter_values: [(id(51), 1.), (id(53), 0.5)].into(),
        ..Default::default()
    };
    let after = preserve(
        &source,
        context.clone(),
        ReparentStrategy::PreserveEditState,
    )
    .unwrap();
    let positions = |doc| {
        let mut frame = DrawableFrame::default();
        assert!(FrameEvaluator::default()
            .evaluate(doc, &context.parameter_values, &mut frame)
            .is_ok());
        draw(&frame, 30).positions.clone()
    };
    for (a, b) in positions(&source).iter().zip(positions(&after).iter()) {
        assert!((a.x - b.x).hypot(a.y - b.y) < 1e-5, "{a:?} vs {b:?}");
    }
    let mut builder = source.builder();
    builder
        .edit_scene_content(
            zipzi_core::document::SceneContentEdit::DeformerOriginal {
                transform_id: id(40),
                target: zipzi_core::document::OriginalShapeTarget::Base,
                action: zipzi_core::DeformerOriginalAction::Update,
                context: context.parameter_values.clone(),
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap();
    let captured = builder.freeze().unwrap().state;
    let snapshot = captured
        .transform(&id(40))
        .unwrap()
        .original_shape
        .as_ref()
        .unwrap()
        .snapshot
        .as_ref()
        .unwrap();
    let zipzi_core::DeformerOriginalShape::Warp { warp, .. } = &snapshot.shape else {
        panic!("expected Warp original")
    };
    let mut frame = DrawableFrame::default();
    assert!(FrameEvaluator::default()
        .evaluate(&source, &context.parameter_values, &mut frame)
        .is_ok());
    for (a, b) in warp.points.iter().zip(&frame.deformers[0].points) {
        assert!((a.x - b.x).hypot(a.y - b.y) < 1e-5, "{a:?} vs {b:?}");
    }
    for parameter in [51, 53] {
        let mut missing = context.clone();
        missing.parameter_values.remove(&id(parameter));
        assert_eq!(
            preserve(&source, missing, ReparentStrategy::PreserveEditState)
                .unwrap_err()
                .code,
            "MISSING_EDIT_PARAMETER"
        );
        let mut varying = context.clone();
        varying.parameter_domain.push(ConversionDomain {
            parameter_id: id(parameter),
            minimum: 0.,
            maximum: 1.,
        });
        assert_eq!(
            preserve(&source, varying, ReparentStrategy::PreserveParameterDomain)
                .unwrap_err()
                .code,
            "PARAMETER_DOMAIN_UNPROVEN"
        );
    }

    let mut inactive = source.rig().unwrap().clone();
    inactive.constraints[0]
        .setup
        .insert(zipzi_core::skeleton::ConstraintChannel::Mix, 0.);
    let mut builder = source.builder();
    builder
        .replace_skeletal_constraint(inactive.constraints.remove(0))
        .unwrap();
    let frozen = builder.freeze().unwrap();
    assert_eq!(
        frozen.writes.records(),
        &[RecordWrite {
            domain: RecordDomain::SkeletalConstraint,
            id: source.skeletal_constraint_order()[0].clone(),
            change: RecordChange::Replaced,
        }]
    );
    let inactive = frozen.state;
    let mut root_only = context;
    root_only.parameter_values.remove(&id(53));
    preserve(
        &inactive,
        root_only,
        ReparentStrategy::PreserveParameterDomain,
    )
    .unwrap();
}

#[test]
fn matrix_and_direction_bones_agree_with_reflection_and_small_scale() {
    for (scale, mirror_x, mirror_y) in [
        (1.75, false, false),
        (0.8, true, false),
        (0.8, false, true),
        (1e-6, true, true),
    ] {
        let mut owned = setup();
        let parent = owned.skeletal.bones[1].bone.setup;
        let rotation = -56.;
        let root = &mut owned.skeletal.bones[1].bone;
        root.setup = BoneLocal {
            rotation,
            scale_x: if mirror_x { -scale } else { scale },
            scale_y: if mirror_y { -scale } else { scale },
            ..parent
        };
        owned.skeletal.bones.push(zipzi_core::skeleton::BoneRecord {
            part_id: Some(id(2).into()),
            bone: zipzi_core::skeleton::Bone {
                id: id(40),
                runtime_id: "joint".into(),
                base_angle: 0.,
                setup: zipzi_core::skeleton::BoneLocal {
                    x: f64::from(
                        (zipzi_core::PreciseVec2::new(parent.x.into(), parent.y.into())).x,
                    ),
                    y: f64::from(
                        (zipzi_core::PreciseVec2::new(parent.x.into(), parent.y.into())).y,
                    ),
                    rotation,
                    scale_x: if mirror_x { -scale } else { scale },
                    scale_y: if mirror_y { -scale } else { scale },
                    ..Default::default()
                },
                inherit: zipzi_core::skeleton::Inherit::Direction,
                part_visibility: true,
                ..Default::default()
            },
            skin_required: false,
            display: None,
        });
        for (n, space) in [
            (30, zipzi_core::SpaceParentId::Bone(id(5))),
            (31, zipzi_core::SpaceParentId::Bone(id(40))),
        ] {
            let mut m = mesh(n);
            m.base_positions = vec![Vec2::new(-3., 9.), Vec2::new(0.3, 0.4), Vec2::new(13., -2.)];
            m.parent_id = Some(space);
            owned.meshes.push(m);
        }
        let doc = DocumentState::from_owned(owned).unwrap();
        let mut frame = DrawableFrame::default();
        assert!(FrameEvaluator::default()
            .evaluate(&doc, &Default::default(), &mut frame)
            .is_ok());
        for (p, q) in draw(&frame, 30)
            .positions
            .iter()
            .zip(&draw(&frame, 31).positions)
        {
            assert!((p.x - q.x).hypot(p.y - q.y) < 2e-6, "{p:?} != {q:?}");
        }
        let request = zipzi_core::document::DeletionRequest {
            roots: vec![doc
                .deletion_target(zipzi_contract::authoring::ObjectKind::Bone, &id(5))
                .unwrap()],
            ..Default::default()
        };
        let report = doc
            .analyze_deletion(&request, Default::default(), &Default::default())
            .unwrap();
        assert!(report
            .structural_blockers
            .iter()
            .any(|blocker| blocker.object_id == id(30)));
    }
}

#[test]
fn rigid_sequence_positions_and_deform_offsets_follow_the_slot_basis_once() {
    use zipzi_core::skeleton::{AttachmentSequence, RigPoseChannels, SequenceFrame};
    let mut owned = setup();
    let rig = &mut owned.skeletal;
    rig.bones[0].bone.setup.rotation = 90.;
    let sequence = SequenceFrame {
        asset: id(3),
        uvs: vec![Vec2::default(); 3],
        positions: Some(vec![Vec2::new(3., 4.); 3]),
    };
    owned
        .meshes
        .iter_mut()
        .find(|m| m.id == id(20))
        .unwrap()
        .sequence = Some(AttachmentSequence {
        setup: 0,
        frames: vec![sequence],
    });
    let mut uv_only = setup();
    uv_only.skeletal = owned.skeletal.clone();
    uv_only.meshes = owned.meshes.clone();
    let state = DocumentState::from_owned(owned).unwrap();
    let mut channels = RigPoseChannels::default();
    channels
        .source_deforms
        .insert(id(20), vec![1., 2., 0., 0., -1., -2.]);
    channels
        .deforms
        .insert(id(20), vec![2., -1., 0., 0., 0., 0.]);
    let mut frame = DrawableFrame::default();
    let pose = RigPoseInput {
        channels: Some(&channels),
        ..Default::default()
    };
    assert!(FrameEvaluator::default()
        .evaluate_rig(&state, &Default::default(), pose, &mut frame)
        .is_ok());
    let world = &state.prepared_rig().unwrap().unwrap().setup_worlds()[0];
    for (p, local) in draw(&frame, 20)
        .positions
        .iter()
        .zip([[6., 5.], [3., 4.], [2., 2.]])
    {
        let [x, y] = world.point(local);
        assert!((p.x as f64 - x).hypot(p.y as f64 - y) < 1e-5);
    }
    assert_eq!(
        bind_preserving(&state, &[20], 5).unwrap_err().code,
        "ATTACHMENT_OWNS_GEOMETRY"
    );
    let seq = uv_only
        .meshes
        .iter_mut()
        .find(|m| m.id == id(20))
        .unwrap()
        .sequence
        .as_mut()
        .unwrap();
    seq.frames[0].positions = None;
    let uv_only = DocumentState::from_owned(uv_only).unwrap();
    assert!(bind_preserving(&uv_only, &[20], 5).is_ok());
}

#[test]
fn sequence_geometry_follows_vertex_order_and_interpolation_sources() {
    use zipzi_core::document::{NewMeshVertex, SceneContentEdit, VertexSeed, VertexWeight};
    use zipzi_core::skeleton::{AttachmentSequence, RigPoseChannels, SequenceFrame};
    let mut owned = setup();
    let frame = |x| SequenceFrame {
        asset: id(3),
        positions: Some(vec![
            Vec2::new(x, 0.),
            Vec2::new(x + 4., 0.),
            Vec2::new(x, 4.),
        ]),
        uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
    };
    owned
        .meshes
        .iter_mut()
        .find(|m| m.id == id(20))
        .unwrap()
        .sequence = Some(AttachmentSequence {
        setup: 0,
        frames: vec![frame(0.), frame(10.)],
    });
    let state = DocumentState::from_owned(owned).unwrap();
    let edit = |builder: &mut zipzi_core::state::DocumentBuilder, edit| {
        builder.edit_scene_content(edit, Default::default(), &Default::default())
    };
    let more = |seed| SceneContentEdit::InsertMeshVertices {
        mesh_id: id(20),
        before: Some(1),
        vertices: vec![NewMeshVertex {
            vertex_id: 90,
            position: Vec2::new(1.5, 0.),
            uv: Vec2::new(0.5, 0.),
            seed,
        }],
    };
    let mut builder = state.builder();
    assert_eq!(
        edit(&mut builder, more(VertexSeed::Base)).unwrap_err().code,
        "SEQUENCE_VERTEX_SOURCE_REQUIRED"
    );
    assert!(builder.freeze().is_err());

    let mut builder = state.builder();
    edit(
        &mut builder,
        SceneContentEdit::ReorderMeshVertices {
            mesh_id: id(20),
            order: vec![3, 1, 2],
        },
    )
    .unwrap();
    let outcome = edit(
        &mut builder,
        more(VertexSeed::Interpolate {
            weights: vec![
                VertexWeight {
                    vertex_id: 1,
                    weight: 0.5,
                },
                VertexWeight {
                    vertex_id: 2,
                    weight: 0.5,
                },
            ],
        }),
    )
    .unwrap();
    assert!(outcome.affected.contains(&id(20)));
    let frozen = builder.freeze().unwrap();
    assert!(!frozen.writes.root_changed(RootDomain::SkinSettings));
    assert!(frozen.writes.records().contains(&RecordWrite {
        domain: RecordDomain::Mesh,
        id: id(20),
        change: RecordChange::Replaced,
    }));
    assert!(!frozen
        .writes
        .records()
        .iter()
        .any(|r| r.domain == RecordDomain::Slot));
    let updated = frozen.state;
    assert_eq!(updated.mesh(&id(20)).unwrap().vertex_ids, [3, 90, 1, 2]);
    let sequence = updated.mesh_sequence(&id(20)).unwrap();
    assert_eq!(
        sequence.frames[1].positions.as_ref().unwrap(),
        &[
            Vec2::new(10., 4.),
            Vec2::new(12., 0.),
            Vec2::new(10., 0.),
            Vec2::new(14., 0.)
        ]
    );
    assert_eq!(
        sequence.frames[1].uvs,
        [
            Vec2::new(0., 1.),
            Vec2::new(0.5, 0.),
            Vec2::new(0., 0.),
            Vec2::new(1., 0.)
        ]
    );
    let channels = RigPoseChannels {
        sequences: [(id(20), 1)].into(),
        ..Default::default()
    };
    let mut result = DrawableFrame::default();
    let pose = RigPoseInput {
        channels: Some(&channels),
        ..Default::default()
    };
    let status =
        FrameEvaluator::default().evaluate_rig(&updated, &Default::default(), pose, &mut result);
    assert!(status.is_ok(), "{status:?}");
    assert_eq!(draw(&result, 20).positions[1], Vec2::new(17., 0.));

    let mut raw = updated.mesh(&id(20)).unwrap().clone();
    raw.vertex_ids.swap(0, 1);
    raw.base_positions.swap(0, 1);
    raw.uvs.swap(0, 1);
    let mut builder = updated.builder();
    builder.replace_mesh(raw.clone()).unwrap();
    assert_eq!(
        builder.freeze().unwrap_err().code,
        "ATTACHMENT_TOPOLOGY_IN_USE"
    );
    let mut builder = updated.builder();
    builder.replace_mesh(raw).unwrap();
    let result = edit(
        &mut builder,
        SceneContentEdit::ReorderMeshVertices {
            mesh_id: id(20),
            order: vec![90, 1, 2, 3],
        },
    );
    assert_eq!(result.unwrap_err().code, "ATTACHMENT_TOPOLOGY_IN_USE");
}

#[test]
fn invalid_space_parent_kinds_cannot_resolve_as_another_object_kind() {
    let mut owned = setup();
    owned.meshes[0].parent_id = Some(zipzi_core::SpaceParentId::Warp(id(6)));
    assert_eq!(
        DocumentState::from_owned(owned).unwrap_err().code,
        "MISSING_TRANSFORM"
    );
    let mut owned = setup();
    owned.transforms.push(zipzi_core::Transform {
        id: id(40),
        runtime_id: "warp".into(),
        warp: zipzi_core::WarpTransform {
            rows: 1,
            columns: 1,
            quad: false,
            bezier: None,
            points: vec![
                Vec2::new(0., 0.),
                Vec2::new(1., 0.),
                Vec2::new(0., 1.),
                Vec2::new(1., 1.),
            ],
        },
        ..Default::default()
    });
    owned.meshes[0].parent_id = Some(zipzi_core::SpaceParentId::Bone(id(40)));
    assert_eq!(
        DocumentState::from_owned(owned).unwrap_err().code,
        "MISSING_BONE"
    );
}

#[test]
#[ignore = "manual timing of native authoring and next-frame evaluation"]
fn measure_bone_display_and_setup_edits() {
    use std::time::Instant;
    for display_only in [true, false] {
        let mut state = DocumentState::from_owned(setup()).unwrap();
        let id = id(5);
        let mut frame = DrawableFrame::default();
        let mut evaluator = FrameEvaluator::default();
        let values = Default::default();
        assert!(evaluator.evaluate(&state, &values, &mut frame).is_ok());
        let mut samples = Vec::new();
        for n in 0..220 {
            let mut bone = state.bone(&id).unwrap().clone();
            let display = if display_only {
                Some(BoneDisplay {
                    icon: if n % 2 == 0 { "circle" } else { "star" }.into(),
                    ..Default::default()
                })
            } else {
                bone.setup.x += 0.125;
                None
            };
            let start = Instant::now();
            let mut edit = state.builder();
            edit.replace_bone(bone, display).unwrap();
            let result = edit.freeze().unwrap();
            let edit_time = start.elapsed();
            assert!(evaluator
                .evaluate(&result.state, &values, &mut frame)
                .is_ok());
            let total_time = start.elapsed();
            assert_eq!(result.writes.records().len(), 1);
            assert_eq!(result.writes.records()[0].domain, RecordDomain::Bone);
            assert_eq!(result.writes.records()[0].id, id);
            assert!(!result.writes.root_changed(RootDomain::SkinSettings));
            assert_eq!(
                result.state.evaluation_layout_id() == state.evaluation_layout_id(),
                display_only
            );
            if n >= 20 {
                samples.push((edit_time.as_nanos(), total_time.as_nanos()));
            }
            state = result.state;
        }
        let mut edits: Vec<_> = samples.iter().map(|v| v.0).collect();
        let mut totals: Vec<_> = samples.iter().map(|v| v.1).collect();
        edits.sort_unstable();
        totals.sort_unstable();
        println!(
            "{} (200 edits, ns): freeze p50={} p95={}, through frame p50={} p95={}",
            if display_only { "icon" } else { "setup" },
            edits[99],
            edits[189],
            totals[99],
            totals[189]
        );
    }
}

#[test]
fn slot_drawing_ownership_is_independent_of_cross_part_geometry_drivers() {
    use zipzi_core::skeleton::{BoneInfluence, MeshSkinning, WeightedVertex};
    let mut input = setup();
    input.parts.push(Part {
        id: id(40),
        runtime_id: "other_part".into(),
        ..Default::default()
    });
    input.meshes.push(Mesh {
        part_id: id(40),
        ..mesh(30)
    });
    let doc = DocumentState::from_owned(input).unwrap();
    let mut draft = doc.builder();
    draft
        .create_bone(Some(id(40).into()), bone(41, Some(5), 2.))
        .unwrap();
    for n in 42..=44 {
        let mut empty = slot(n, None);
        empty.bone_id = id(41);
        draft.create_slot(empty).unwrap();
    }
    let doc = draft.freeze().unwrap().state;

    let mut rigid = doc.mesh(&id(30)).unwrap().clone();
    rigid.parent_id = Some(zipzi_core::SpaceParentId::Bone(id(5)));
    let mut draft = doc.builder();
    draft.replace_mesh(rigid).unwrap();
    let cross_part = draft.freeze().unwrap().state;
    let mut draft = cross_part.builder();
    draft.add_mesh_member(&id(42), &id(30)).unwrap();
    let attached = draft.freeze().unwrap().state;
    assert_eq!(attached.mesh(&id(30)).unwrap().parent(), id(5));
    assert_eq!(attached.slot_for_mesh(&id(30)).unwrap().bone_id, id(41));
    assert_eq!(attached.bone_record(&id(41)).unwrap().part(), id(40));

    let mut weighted = doc.mesh(&id(30)).unwrap().clone();
    weighted.skinning = Some(std::sync::Arc::new(MeshSkinning::from(
        weighted
            .vertex_ids
            .iter()
            .map(|&vertex_id| WeightedVertex {
                vertex_id,
                influences: vec![BoneInfluence {
                    bone_id: id(5),
                    local: Vec2::default(),
                    weight: 1.,
                }],
            })
            .collect::<Vec<_>>(),
    )));
    let mut bound = doc.builder();
    bound.replace_mesh(weighted.clone()).unwrap();
    bound.add_mesh_member(&id(42), &id(30)).unwrap();
    let bound = bound.freeze().unwrap().state;
    assert_eq!(bound.mesh(&id(30)), Some(&weighted));
    assert_eq!(bound.slot_for_mesh(&id(30)).unwrap().id, id(42));
    assert!(doc.mesh(&id(30)).unwrap().skinning.is_none());

    let mut broken = weighted.clone();
    std::sync::Arc::make_mut(broken.skinning.as_mut().unwrap()).vertices[0].influences[0]
        .bind
        .bone_id = id(999);
    let mut wrong = doc.builder();
    wrong.replace_mesh(broken).unwrap();
    assert!(wrong.freeze().is_err());

    let mut wrong = doc.builder();
    wrong.add_mesh_member(&id(10), &id(30)).unwrap();
    assert_eq!(wrong.freeze().unwrap_err().code, "INVALID_RIG");
    assert!(doc.slot_member(&id(30)).is_none());

    let mut right = doc.builder();
    weighted.part_id = id(2);
    right.replace_mesh(weighted).unwrap();
    right.add_mesh_member(&id(10), &id(30)).unwrap();
    let valid = right.freeze().unwrap().state;
    assert_eq!(valid.slot_for_mesh(&id(30)).unwrap().id, id(10));

    let groups = vec![
        zipzi_core::draw_order::DrawOrderGroup {
            owner: String::new(),
            items: vec![id(2), id(40)],
            min_order: 0,
            max_order: 0,
        },
        zipzi_core::draw_order::DrawOrderGroup {
            owner: id(2),
            items: vec![id(20), id(21), id(22), id(30)],
            min_order: 0,
            max_order: 0,
        },
        zipzi_core::draw_order::DrawOrderGroup {
            owner: id(40),
            items: vec![],
            min_order: 0,
            max_order: 0,
        },
    ];
    let mut draft = valid.builder();
    draft.set_draw_order_groups(Some(groups.clone())).unwrap();
    let valid = draft.freeze().unwrap().state;
    let channels = zipzi_core::skeleton::RigPoseChannels {
        draw_order: [12, 42, 43, 44, 10, 13]
            .into_iter()
            .enumerate()
            .map(|(rank, n)| (id(n), rank as i32))
            .collect(),
        ..Default::default()
    };
    let mut frame = DrawableFrame::default();
    assert!(FrameEvaluator::default()
        .evaluate_rig(
            &valid,
            &Default::default(),
            RigPoseInput {
                channels: Some(&channels),
                ..Default::default()
            },
            &mut frame
        )
        .is_ok());
    assert!(draw(&frame, 20).render_order < draw(&frame, 22).render_order);
    let mut wrong_groups = groups;
    wrong_groups[1].items.pop();
    wrong_groups[2].items.push(id(30));
    let mut wrong = valid.builder();
    let result = wrong
        .set_draw_order_groups(Some(wrong_groups))
        .and_then(|()| wrong.freeze().map(|_| ()));
    assert!(result.is_err());
    assert!(valid.draw_order_groups().as_ref().unwrap()[1]
        .items
        .contains(&id(30)));
    assert!(valid.mesh(&id(30)).unwrap().skinning.is_some());
}

#[test]
fn deleting_the_last_bone_keeps_an_independent_mesh_and_empty_skin() {
    use zipzi_contract::authoring::ObjectKind;
    use zipzi_core::document::DeletionRequest;
    let fixture = setup();
    let input = OwnedDocument {
        id: fixture.id,
        parts: fixture.parts,
        assets: fixture.assets,
        meshes: vec![mesh(30)],
        ..Default::default()
    };
    let base = DocumentState::from_owned(input).unwrap();
    let mut draft = base.builder();
    draft
        .create_skin(Skin {
            id: id(18),
            name: "Empty".into(),
            entries: vec![],
        })
        .unwrap();
    let with_skin = draft.freeze().unwrap().state;
    let mut draft = with_skin.builder();
    draft
        .create_bone(Some(id(2).into()), bone(5, None, 0.))
        .unwrap();
    let with_bone = draft.freeze().unwrap().state;
    let mut draft = with_bone.builder();
    draft
        .edit_deletion(
            &DeletionRequest {
                roots: vec![with_bone.deletion_target(ObjectKind::Bone, &id(5)).unwrap()],
                ..Default::default()
            },
            Default::default(),
            &Default::default(),
        )
        .unwrap();
    let removed = draft.freeze().unwrap();
    assert_eq!(
        removed.writes.records(),
        &[RecordWrite {
            domain: RecordDomain::Bone,
            id: id(5),
            change: RecordChange::Deleted,
        }]
    );
    assert!(removed.state.bone_order().is_empty());
    assert_eq!(removed.state.skin(&id(18)), with_skin.skin(&id(18)));
    assert_eq!(removed.state.mesh(&id(30)), with_skin.mesh(&id(30)));
    let mut frame = DrawableFrame::default();
    assert!(FrameEvaluator::default()
        .evaluate(&removed.state, &Default::default(), &mut frame)
        .is_ok());
    assert!(draw(&frame, 30).visible);
}

#[test]
fn drawing_members_share_slot_priority_across_skins_empty_slots_and_stepped_poses() {
    use zipzi_core::evaluation::{DrawingMember, EvaluationModel};
    use zipzi_core::skeleton::RigPoseChannels;
    for legacy in [false, true] {
        let mut input = setup();
        let scarf = Mesh {
            draw_order: Some(500.),
            ..mesh(23)
        };
        input.meshes.insert(2, scarf);
        let rig = &mut input.skeletal;
        rig.slots[0].draw_order = 600;
        rig.slots[1].draw_order = 200;
        rig.slots[2].draw_order = 100;
        rig.slots[0].legacy_attachment_ties = legacy;
        let doc = DocumentState::from_owned(input).unwrap();
        let layout = EvaluationModel::prepared_evaluation(&doc).unwrap();
        let mut evaluator = FrameEvaluator::default();
        let mut frame = DrawableFrame::default();
        let skin = id(19);
        for skin_id in [None, Some(skin.as_str())] {
            let displayed_mesh = if skin_id.is_none() { 20 } else { 21 };
            for (value, scarf_order) in [
                (600, 500),
                (500, 500),
                (450, 500),
                (-200, -2000),
                (4000, 5000),
            ] {
                let channels = RigPoseChannels {
                    draw_order: [(id(10), value)].into(),
                    mesh_draw_order: [(id(23), scarf_order)].into(),
                    ..Default::default()
                };
                let pose = RigPoseInput {
                    skin_id,
                    channels: Some(&channels),
                    ..Default::default()
                };
                assert!(evaluator
                    .evaluate_rig(&doc, &Default::default(), pose, &mut frame)
                    .is_ok());
                let hand = draw(&frame, displayed_mesh);
                let scarf = draw(&frame, 23);
                let in_front =
                    value > scarf_order || (legacy && value == scarf_order && displayed_mesh == 20);
                assert_eq!(hand.draw_order, value);
                assert_eq!(scarf.draw_order, scarf_order);
                assert_eq!(hand.render_order > scarf.render_order, in_front);
                let [(DrawingMember::Group { group, .. }, _)] =
                    layout.drawing_members(0, &frame)[..]
                else {
                    panic!("expected Part group")
                };
                let rows = layout.drawing_members(group, &frame);
                assert_eq!(rows.len(), 4);
                assert!(rows.contains(&(DrawingMember::Slot(1), 200)));
                assert_eq!(
                    rows.iter().position(|r| r.0 == DrawingMember::Slot(0))
                        < rows.iter().position(|r| r.0 == DrawingMember::Mesh(2)),
                    in_front
                );
                assert_eq!(frame.slot_members[1], None);
            }
        }
    }
}

#[test]
fn negative_integer_priorities_match_for_mesh_slot_and_group() {
    use zipzi_core::evaluation::{DrawingMember, EvaluationModel};
    let mut input = setup();
    input.parts[0].draw_order = -1.;
    input.meshes.insert(
        2,
        Mesh {
            draw_order: Some(-1.),
            ..mesh(23)
        },
    );
    input.skeletal.slots[0].draw_order = -1;
    let doc = DocumentState::from_owned(input).unwrap();
    let mut frame = DrawableFrame::default();
    assert!(FrameEvaluator::default()
        .evaluate(&doc, &Default::default(), &mut frame)
        .is_ok());
    assert_eq!(draw(&frame, 20).draw_order, -1);
    assert_eq!(draw(&frame, 23).draw_order, -1);
    let layout = EvaluationModel::prepared_evaluation(&doc).unwrap();
    let [(DrawingMember::Group { group, .. }, -1)] = layout.drawing_members(0, &frame)[..] else {
        panic!("expected the Part's negative priority");
    };
    let rows = layout.drawing_members(group, &frame);
    assert!(rows.contains(&(DrawingMember::Mesh(2), -1)));
    assert!(rows.contains(&(DrawingMember::Slot(0), -1)));
}

#[test]
fn cached_spring_offsets_compose_with_an_edited_pose() {
    use zipzi_core::skeleton::{
        ConstraintChannel as C, ConstraintKind, PhysicsConfig, RigConstraint, RigPoseChannels,
        ScaleYMode, SkeletalPhysics,
    };
    let mut input = setup();
    let skeleton = &mut input.skeletal;
    skeleton.skeletal_constraints.push(RigConstraint {
        id: id(80),
        name: "Spring".into(),
        target: id(5),
        bones: vec![id(5)],
        kind: ConstraintKind::Physics(PhysicsConfig {
            translation: [1., 1.],
            rotate: 1.,
            shear: 0.4,
            scale: 1.,
            scale_y: ScaleYMode::Uniform,
            fps: 60.,
            limit: 5000.,
            reference_scale: 100.,
        }),
        setup: [(C::Gravity, 3.), (C::Wind, 2.)].into(),
        skin_required: false,
        legacy_spine_42: false,
        globals: vec![],
    });
    let doc = DocumentState::from_owned(input).unwrap();
    let rig = doc.prepared_rig().unwrap().unwrap();
    let root = doc.bone_order().iter().position(|b| *b == id(5)).unwrap();
    let mut history = SkeletalPhysics::default();
    let mut channels = RigPoseChannels::default();
    for tick in 0..=12 {
        channels.physics = rig
            .advance_physics(Default::default(), f64::from(tick) / 60., &mut history)
            .unwrap();
    }
    let mut pose = RigPoseInput {
        channels: Some(&channels),
        ..Default::default()
    };
    let before = rig.pose_worlds(pose).unwrap()[root];
    let setup = rig.setup_worlds()[root];
    assert_ne!(before.origin, setup.origin);
    assert_ne!(before.x_axis, setup.x_axis);

    let mut locals = rig.bone_tree().setup().to_vec();
    locals[root].x += 12.;
    locals[root].y -= 5.;
    locals[root].rotation = 90.;
    locals[root].scale_x = 2.;
    locals[root].scale_y = -0.5;
    pose.locals = Some(&locals);
    let worlds = rig.pose_worlds(pose).unwrap();
    let after = worlds[root];
    let near = |p: [f64; 2], q: [f64; 2]| assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-6);
    near(
        after.origin,
        [before.origin[0] + 12., before.origin[1] - 5.],
    );
    near(
        after.x_axis,
        [-2. * before.x_axis[1], 2. * before.x_axis[0]],
    );
    near(
        after.y_axis,
        [0.5 * before.y_axis[1], -0.5 * before.y_axis[0]],
    );
    let child = doc.bone_order().iter().position(|b| *b == id(6)).unwrap();
    near(worlds[child].origin, after.point([2., 0.]));

    channels.constraints.insert(id(80), [(C::Mix, 0.)].into());
    let disabled = RigPoseInput {
        channels: Some(&channels),
        locals: Some(&locals),
        ..Default::default()
    };
    let fk = RigPoseInput {
        locals: Some(&locals),
        ..Default::default()
    };
    assert_eq!(
        rig.pose_worlds(disabled).unwrap(),
        rig.pose_worlds(fk).unwrap()
    );
    rig.advance_physics(disabled, 0.25, &mut history).unwrap();
    let mut short_pause = history.clone();
    let resumed = rig.advance_physics(fk, 0.3, &mut short_pause).unwrap();
    assert_ne!(resumed[&id(80)], Default::default());
    let resumed = rig.advance_physics(fk, 2., &mut history).unwrap();
    assert_eq!(resumed[&id(80)], Default::default());
}

#[test]
fn ik_solves_in_the_keyed_angle_space_of_each_link() {
    for inherit in [Inherit::Normal, Inherit::Direction] {
        for sx in [-1., 1.] {
            let mut upper = bone(40, None, 0.);
            upper.inherit = inherit;
            upper.base_angle = 90.;
            upper.setup.scale_x = sx;
            let base = two_bone_ik(upper, bone(41, Some(40), 5.), [10., 0.], 1., true);
            let mut b = base.builder();
            let mut c = base.skeletal_constraint(&id(50)).unwrap().clone();
            c.bones.truncate(1);
            b.replace_skeletal_constraint(c).unwrap();
            let doc = b.freeze().unwrap().state;
            let [x, y] = doc.prepared_rig().unwrap().unwrap().setup_worlds()[0].x_axis;
            assert!((x - 1.).hypot(y) < 1e-5);
        }
    }
    for (a, b) in [(90., 0.), (0., 90.), (90., -30.)] {
        let mut upper = bone(40, None, 0.);
        let mut lower = bone(41, Some(40), 5.);
        upper.base_angle = a;
        lower.base_angle = b;
        let doc = two_bone_ik(upper, lower, [6., 4.], 1., true);
        let [x, y] = doc.prepared_rig().unwrap().unwrap().setup_worlds()[1].point([5., 0.]);
        assert!((x - 6.).hypot(y - 4.) < 1e-5);
    }
}

#[test]
fn direction_children_follow_world_scale_constraints() {
    use zipzi_core::skeleton::{
        ConstraintChannel, ConstraintKind, TransformMapping, TransformProperty,
    };
    for sx in [1., -1.] {
        let mut upper = bone(40, None, 0.);
        upper.inherit = Inherit::Direction;
        upper.setup.scale_x = sx;
        upper.setup.scale_y = sx;
        let mut lower = bone(41, Some(40), 5.);
        lower.inherit = Inherit::Direction;
        let base = two_bone_ik(upper, lower, [0., 0.], 1., true);
        let mut b = base.builder();
        let mut c = base.skeletal_constraint(&id(50)).unwrap().clone();
        c.bones.truncate(1);
        c.kind = ConstraintKind::Transform {
            local_source: false,
            local_target: false,
            additive: false,
            clamp: false,
            offsets: [0.; 6],
            mappings: [TransformProperty::ScaleX, TransformProperty::ScaleY]
                .map(|axis| TransformMapping {
                    from: axis,
                    to: axis,
                    origin: 0.,
                    offset: 0.,
                    scale: 2.,
                    max: 10.,
                })
                .into(),
        };
        c.setup = [
            (ConstraintChannel::MixScaleX, 1.),
            (ConstraintChannel::MixScaleY, 1.),
        ]
        .into();
        b.replace_skeletal_constraint(c).unwrap();
        let doc = b.freeze().unwrap().state;
        let w = doc.prepared_rig().unwrap().unwrap().setup_worlds();
        assert_eq!(w[0].direction_scale, Some(sx * 2.));
        assert_eq!(w[1].origin, [f64::from(sx) * 10., 0.]);
        assert_eq!(w[1].direction_scale, Some(sx * 2.));
        let [x, y] = w[1].x_axis;
        assert!((x.hypot(y) - 2.).abs() < 1e-5);
    }
}
