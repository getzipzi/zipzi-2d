use zipzi_core::skeleton::{
    Attachment, Bone, BoneLocal, Inherit, Placeholder, Rig, RigPoseInput, Skin, SkinEntry, Slot,
    SlotSelection,
};
use zipzi_core::state::{
    AssetContent, AssetRecord, DocumentState, OwnedDocument, ResourceKey, RootDomain,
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
    ];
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
        meshes: vec![mesh(22), mesh(21), mesh(20)],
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
    assert!(changed.writes.root_changed(RootDomain::Rig));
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
    edit.set_rig(None).unwrap();
    let clear = edit.freeze().unwrap().state;
    assert!(clear.prepared_rig().unwrap().is_none());
    assert!(doc.rig().is_some());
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
