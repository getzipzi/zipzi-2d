use zipzi_core::skeleton::{
    Attachment, Bone, BoneDisplay, BoneLocal, Inherit, Placeholder, Rig, RigPoseInput, Skin,
    SkinEntry, Slot, SlotSelection,
};
use zipzi_core::state::{
    AssetContent, AssetRecord, DocumentState, OwnedDocument, RecordChange, RecordDomain,
    RecordWrite, ResourceKey, RootDomain,
};
use zipzi_core::{DrawableFrame, FrameEvaluator, Mesh, Part, SceneReference, Vec2};

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn bone(n: u32, parent: Option<u32>, x: f32) -> Bone {
    Bone {
        id: id(n),
        name: format!("bone{n}"),
        parent_id: parent.map(id),
        length: 5.,
        inherit: Inherit::Normal,
        setup: BoneLocal {
            x,
            ..Default::default()
        },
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
    }
}
fn attachment(n: u32, slot: u32, mesh: u32) -> Attachment {
    Attachment {
        id: id(n),
        name: format!("attachment{n}"),
        slot_id: id(slot),
        mesh_id: id(mesh),
        weights: None,
    }
}
fn entry(slot: u32, key: u32, attachment: u32) -> SkinEntry {
    SkinEntry {
        slot_id: id(slot),
        placeholder_id: id(key),
        attachment_id: id(attachment),
    }
}
fn setup() -> OwnedDocument {
    let mut rig = Rig::new(
        id(4),
        id(2).into(),
        vec![bone(6, Some(5), 2.), bone(5, None, 3.)],
    );
    rig.slots = vec![slot(10, Some(11)), slot(12, None), slot(13, Some(14))];
    rig.attachments = vec![
        attachment(15, 10, 20),
        attachment(16, 10, 21),
        attachment(17, 13, 22),
    ]
    .into();
    rig.default_skin_id = Some(id(18));
    rig.skins = vec![
        Skin {
            id: id(18),
            name: "default".into(),
            entries: vec![entry(10, 11, 15), entry(13, 14, 17)],
        },
        Skin {
            id: id(19),
            name: "alternate".into(),
            entries: vec![entry(10, 11, 16)],
        },
    ];
    OwnedDocument {
        id: id(1),
        rig: Some(rig),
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
                deformer_id: id(6),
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
    assert_eq!(draw(&setup_frame, 22).draw_order, 2);
    assert!(draw(&setup_frame, 21).indices.is_empty());
    let rig = doc.prepared_rig().unwrap().unwrap();
    assert_eq!(
        rig.slot_attachments(None, &[]).unwrap(),
        [Some(0), None, Some(2)]
    );
    let tree = rig.bone_tree();
    let mut locals = tree.setup().to_vec();
    locals[1].rotation = 90.;
    let skin = id(19);
    assert_eq!(
        rig.slot_attachments(Some(&skin), &[]).unwrap(),
        [Some(1), None, Some(2)]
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
fn replacing_and_removing_the_single_rig_invalidate_only_the_new_snapshot() {
    let doc = DocumentState::from_owned(setup()).unwrap();
    let original = doc.rig().unwrap().clone();
    let mut builder = doc.builder();
    builder.set_rig(Some(original.clone())).unwrap();
    let same = builder.freeze().unwrap();
    assert!(same.writes.is_empty());
    let old = doc.prepared_rig().unwrap().unwrap();
    let mut rig = original;
    rig.bones[0].setup.x = 7.;
    let mut edit = doc.builder();
    edit.set_rig(Some(rig)).unwrap();
    let changed = edit.freeze().unwrap();
    assert!(!changed.writes.root_changed(RootDomain::Rig));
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
    let mut edit = changed.state.builder();
    for id in changed.state.mesh_order() {
        let mut mesh = changed.state.mesh(id).unwrap().clone();
        mesh.deformer_id.clear();
        edit.replace_mesh(mesh).unwrap();
    }
    edit.set_rig(None).unwrap();
    let clear = edit.freeze().unwrap().state;
    assert!(clear.prepared_rig().unwrap().is_none());
    assert!(doc.rig().is_some());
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
    assert!(!changed.writes.root_changed(RootDomain::Rig));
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
        doc.rig().unwrap().attachments.as_ptr(),
        changed.state.rig().unwrap().attachments.as_ptr(),
    ));
    assert!(std::ptr::eq(
        doc.bone(&id(6)).unwrap(),
        changed.state.bone(&id(6)).unwrap()
    ));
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
    edit.create_bone(id(2).into(), bone(7, Some(6), 0.))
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
fn invalid_graph_edits_fail_before_publication() {
    let doc = DocumentState::from_owned(setup()).unwrap();
    let mut edit = doc.builder();
    edit.remove_part(&id(2)).unwrap();
    assert!(edit.freeze().is_err());
    let mut input = setup();
    input.rig.as_mut().unwrap().skins[1].entries[0].placeholder_id = id(14);
    assert_eq!(
        DocumentState::from_owned(input).unwrap_err().code,
        "INVALID_RIG"
    );
    let mut input = setup();
    input.rig.as_mut().unwrap().attachments[0].id = id(20);
    assert_eq!(
        DocumentState::from_owned(input).unwrap_err().code,
        "DUPLICATE_ID"
    );
    let mut input = setup();
    input.rig.as_mut().unwrap().bones[0].parent_id = Some(id(6));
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
    use zipzi_core::{Transform, TransformData, WarpTransform};
    let mut owned = setup();
    let rig = owned.rig.as_mut().unwrap();
    rig.bones[0].setup = BoneLocal {
        x: 7.,
        y: -2.,
        rotation: 31.,
        scale_x: -1.5,
        scale_y: 0.8,
        shear_y: 19.,
        ..Default::default()
    };
    rig.bones.push(bone(7, Some(5), 12.));
    rig.constraints.push(zipzi_core::skeleton::RigConstraint {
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
        data: TransformData::Warp(WarpTransform {
            rows: 1,
            columns: 1,
            quad: false,
            points: grid.clone(),
            bezier: None,
        }),
        ..Default::default()
    });
    owned.meshes.push(mesh(30));
    let mut nested = mesh(31);
    nested.deformer_id = id(40);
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
        locals[2].y = angle * 0.1;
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
    assert_eq!(reparented.mesh(&id(20)).unwrap().deformer_id, id(5));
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
    let mut singular = bound.rig().unwrap().clone();
    singular.bones[1].setup.scale_x = 0.;
    let mut builder = base.builder();
    builder.set_rig(Some(singular)).unwrap();
    let singular = builder.freeze().unwrap().state;
    assert_eq!(
        bind_preserving(&singular, &[30], 5).unwrap_err().code,
        "SINGULAR_PARENT"
    );
    assert_eq!(singular.scene_deformer_parent(&id(30)), Some(""));
}

#[test]
fn ordinary_mesh_matches_a_single_rotation_deformer_with_reflection_and_small_scale() {
    use zipzi_core::{RotationPose, RotationTransform, Transform, TransformData};
    for (scale, mirror_x, mirror_y) in [
        (1.75, false, false),
        (0.8, true, false),
        (0.8, false, true),
        (1e-6, true, true),
    ] {
        let mut owned = setup();
        let parent = owned.rig.as_mut().unwrap().bone(&id(5)).unwrap().setup;
        let rotation = -56.;
        let root = &mut owned.rig.as_mut().unwrap().bones[1];
        root.setup = BoneLocal {
            rotation,
            scale_x: if mirror_x { -scale } else { scale },
            scale_y: if mirror_y { -scale } else { scale },
            ..parent
        };
        owned.transforms.push(Transform {
            id: id(40),
            runtime_id: "joint".into(),
            part_id: Some(id(2).into()),
            data: TransformData::Rotation(RotationTransform {
                base_angle: 0.,
                pose: RotationPose {
                    angle: rotation,
                    origin: zipzi_core::PreciseVec2::new(parent.x.into(), parent.y.into()),
                    scale,
                    reflect_x: mirror_x,
                    reflect_y: mirror_y,
                },
            }),
            ..Default::default()
        });
        for (n, space) in [(30, 5), (31, 40)] {
            let mut m = mesh(n);
            m.base_positions = vec![Vec2::new(-3., 9.), Vec2::new(0.3, 0.4), Vec2::new(13., -2.)];
            m.deformer_id = id(space);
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
        let mut builder = doc.builder();
        builder.set_rig(None).unwrap();
        assert!(
            builder.freeze().is_err(),
            "Deleting a referenced bone would orphan local positions"
        );
    }
}

#[test]
fn rigid_sequence_positions_and_deform_offsets_follow_the_slot_basis_once() {
    use zipzi_core::skeleton::{AttachmentSequence, RigPoseChannels, SequenceFrame};
    let mut owned = setup();
    let rig = owned.rig.as_mut().unwrap();
    rig.bones[0].setup.rotation = 90.;
    let sequence = SequenceFrame {
        asset: id(3),
        uvs: vec![Vec2::default(); 3],
        positions: Some(vec![Vec2::new(3., 4.); 3]),
    };
    std::sync::Arc::make_mut(&mut rig.sequences).insert(
        id(15),
        AttachmentSequence {
            setup: 0,
            frames: vec![sequence],
        },
    );
    let state = DocumentState::from_owned(owned).unwrap();
    let mut channels = RigPoseChannels::default();
    channels
        .deforms
        .insert(id(15), vec![1., 2., 0., 0., -1., -2.]);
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
        .zip([[4., 6.], [3., 4.], [2., 2.]])
    {
        let [x, y] = world.point(local);
        assert!((p.x as f64 - x).hypot(p.y as f64 - y) < 1e-5);
    }
    assert_eq!(
        bind_preserving(&state, &[20], 5).unwrap_err().code,
        "ATTACHMENT_OWNS_GEOMETRY"
    );
    let mut rig = state.rig().unwrap().clone();
    std::sync::Arc::make_mut(&mut rig.sequences)
        .get_mut(&id(15))
        .unwrap()
        .frames[0]
        .positions = None;
    let mut builder = state.builder();
    builder.set_rig(Some(rig)).unwrap();
    let uv_only = builder.freeze().unwrap().state;
    assert!(bind_preserving(&uv_only, &[20], 5).is_ok());
}
