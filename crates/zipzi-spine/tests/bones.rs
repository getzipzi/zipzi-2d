use zipzi_core::{
    skeleton::BoneWorld,
    state::{DocumentState, OwnedDocument},
    Part,
};
use zipzi_spine::import_setup_bones;

const PART: &str = "00000000-0000-4000-8000-000000000002";
fn document() -> DocumentState {
    DocumentState::from_owned(OwnedDocument {
        id: "00000000-0000-4000-8000-000000000001".into(),
        parts: vec![Part {
            id: PART.into(),
            runtime_id: "actor".into(),
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap()
}
fn with_rig(source: &str) -> DocumentState {
    let mut builder = document().builder();
    import_setup_bones(&mut builder, PART.into(), source).unwrap();
    builder.freeze().unwrap().state
}
fn assert_pose(p: &BoneWorld, expected: [f64; 6], tolerance: f64) {
    let actual = [
        p.x_axis[0],
        p.y_axis[0],
        p.x_axis[1],
        p.y_axis[1],
        p.origin[0],
        p.origin[1],
    ];
    for (a, e) in actual.into_iter().zip(expected) {
        assert!((a - e).abs() < tolerance, "{actual:?} vs {expected:?}");
    }
}

#[test]
fn all_five_inheritance_modes_match_reference_through_import() {
    use serde_json::json;
    let mut bones:Vec<_>=["normal","onlyTranslation","noRotationOrReflection","noScale","noScaleOrReflection"].into_iter()
        .map(|m|json!({"name":m,"parent":"root","inherit":m,"x":3,"y":-2,"rotation":19,"scaleX":1.2,"scaleY":0.6,"shearX":8,"shearY":-11})).collect();
    bones.push(json!({"name":"root","x":6,"y":-2,"rotation":31,"scaleX":-1.75,"scaleY":0.8,"shearX":12,"shearY":-14}));
    // Captured with the independent Spine 4.3.13 FK evaluator.
    let expected = [
        [-1.49587054, -0.03209865, -0.85930934, 0.55422070],
        [1.06920783, -0.08350388, 0.54478861, 0.59416084],
        [1.63854756, 0.19944371, 1.20277671, 0.66919714],
        [-1.07523271, -0.42691636, -0.53279885, 0.42159509],
        [-0.88672075, 0.23789768, -0.80853343, -0.55082184],
    ];
    let build =
        |bones: &[_]| with_rig(&json!({"skeleton":{"spine":"4.3.26"},"bones":bones}).to_string());
    let doc = build(&bones);
    let prepared = doc.prepared_rig().unwrap().unwrap();
    for (pose, [a, b, c, d]) in prepared.setup_worlds().iter().zip(expected) {
        assert_pose(pose, [a, b, c, d, 2.62818788, -7.11057903], 2e-6);
    }
    for (scale, expected) in [
        (
            0.,
            [
                0.19497453, 0.12718981, 0.6377329, 0.41601909, 6.46779477, -3.5300876,
            ],
        ),
        (
            0.001,
            [
                0.16304437, -0.2407662, -0.1731523, 0.25869475, 6.46998883, -3.5280416,
            ],
        ),
    ] {
        bones[5]["scaleX"] = json!(scale);
        let doc = build(&bones);
        assert_pose(
            &doc.prepared_rig().unwrap().unwrap().setup_worlds()[2],
            expected,
            2e-6,
        );
    }
}

#[test]
#[ignore = "requires the local char000202 Spine evaluation sample"]
fn local_character_setup_bones() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../models/local/spine-evaluation/character/char000202.4.3.json");
    let doc = with_rig(&std::fs::read_to_string(path).unwrap());
    let bones = &doc.rig().unwrap().bones;
    let matrices = doc.prepared_rig().unwrap().unwrap().setup_worlds();
    assert_eq!((bones.len(), matrices.len()), (349, 349));
    // Setup FK reference from the same source bone definitions, with constraints omitted.
    for (name, expected) in [
        (
            "leg_L_2",
            [0.015533, 0.999879, -0.999879, 0.015533, 35.979986, -539.8],
        ),
        (
            "Cloak_shoulder_(R)_center4",
            [
                -0.997403, 0.07202, -0.07202, -0.997403, -86.26712, 203.287244,
            ],
        ),
        (
            "Lighting_3",
            [
                -0.662489, -0.749071, 0.749071, -0.662489, -76.030075, 541.71,
            ],
        ),
    ] {
        let i = bones.iter().position(|b| b.name == name).unwrap();
        assert_pose(&matrices[i], expected, 0.001);
    }
}

#[test]
fn region_import_resolves_trim_uv_skin_keys_and_preserves_draft_on_failure() {
    use std::collections::HashMap;
    use zipzi_core::draw_order::DrawOrderGroup;
    use zipzi_core::skeleton::RigPoseInput;
    use zipzi_core::state::{AssetContent, AssetRecord, ResourceKey};
    use zipzi_core::{DrawableFrame, FrameEvaluator, Vec2};
    use zipzi_spine::{import_region_setup, ResolvedRegion};
    let source = r#"{
      "skeleton":{"spine":"4.3.26"},
      "bones":[{"name":"root","x":10}],
      "slots":[{"name":"mouth","bone":"root","attachment":"open","color":"80ffffff"}],
      "skins":[
        {"name":"default","attachments":{"mouth":{"open":{"name":"smile","path":"base","width":8,"height":4,"rotation":90,"x":2,"color":"ff8040ff"}}}},
        {"name":"armor","attachments":{"mouth":{"open":{"path":"metal","width":4,"height":4}}}}
      ]}"#;
    let mut edit = document().builder();
    let asset = "00000000-0000-4000-8000-000000000003";
    edit.create_asset(AssetRecord {
        id: asset.into(),
        name: "atlas".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 128,
            height: 128,
        },
    })
    .unwrap();
    edit.set_draw_order_groups(Some(vec![DrawOrderGroup {
        owner: String::new(),
        items: vec![],
        min_order: 0,
        max_order: 0,
    }]))
    .unwrap();
    let region = ResolvedRegion {
        asset_id: asset.into(),
        trim_bounds: [0.25, 0.5, 1., 1.],
        uvs: [
            Vec2::new(0.5, 0.1),
            Vec2::new(0.5, 0.4),
            Vec2::new(0.2, 0.4),
            Vec2::new(0.2, 0.1),
        ],
    };
    let mut images = HashMap::from([("base".into(), region.clone())]);
    assert!(import_region_setup(&mut edit, PART.into(), source, &images).is_err());
    assert!(edit.mesh_order().is_empty() && edit.rig().is_none());
    images.insert("metal".into(), ResolvedRegion::whole_image(asset.into()));
    import_region_setup(&mut edit, PART.into(), source, &images).unwrap();
    let doc = edit.freeze().unwrap().state;
    let rig = doc.rig().unwrap();
    assert_eq!(rig.slots[0].placeholders.len(), 1);
    assert_eq!(
        rig.skins[0].entries[0].placeholder_id,
        rig.skins[1].entries[0].placeholder_id
    );
    let mut frame = DrawableFrame::default();
    let mut evaluator = FrameEvaluator::default();
    assert!(evaluator
        .evaluate(&doc, &Default::default(), &mut frame)
        .is_ok());
    let mouth = frame.drawables.iter().find(|d| d.visible).unwrap();
    assert_eq!(&*mouth.uvs, &region.uvs);
    assert_eq!((mouth.positions[0].x, mouth.positions[0].y), (12., -2.));
    assert!(
        (mouth.multiply_color[0] - 128. / 255.).abs() < 1e-5
            && (mouth.multiply_color[1] - 128. / 255.).abs() < 1e-5
    );
    let group = doc
        .draw_order_groups()
        .as_ref()
        .unwrap()
        .iter()
        .find(|g| g.owner == PART)
        .unwrap();
    assert_eq!(group.items.len(), 2);
    assert!(evaluator
        .evaluate_rig(
            &doc,
            &Default::default(),
            RigPoseInput {
                skin_id: Some(&rig.skins[1].id),
                ..Default::default()
            },
            &mut frame
        )
        .is_ok());
    let mouth = frame.drawables.iter().find(|d| d.visible).unwrap();
    assert_eq!(mouth.positions[0], Vec2::new(8., -2.));
}

#[test]
fn legacy_constraint_names_are_scoped_by_type_in_skins_and_animation() {
    use serde_json::json;
    use zipzi_core::skeleton::{ConstraintChannel, ConstraintKind};
    let data = json!({"skeleton":{"spine":"4.2.0"},"bones":[{"name":"root"},{"name":"arm","parent":"root"},{"name":"target","parent":"root","x":3}],
        "ik":[{"name":"follow","bones":["arm"],"target":"target"}],
        "transform":[{"name":"follow","order":1,"bones":["arm"],"target":"target","skin":true}],
        "skins":[{"name":"coat","transform":["follow"]}],
        "animations":{"move":{"transform":{"follow":[{"mixRotate":0.5}]}}}});
    let mut edit = document().builder();
    let clips = zipzi_spine::import_animation(
        &mut edit,
        PART.into(),
        data.to_string(),
        &Default::default(),
    )
    .unwrap();
    let doc = edit.preview().unwrap();
    let rig = doc.rig().unwrap();
    let transform = &rig.constraints[1];
    let ConstraintKind::Transform { mappings, .. } = &transform.kind else {
        panic!("expected transform")
    };
    assert_eq!(mappings.len(), 6);
    assert_eq!(
        rig.skin_constraints[&rig.skins[0].id],
        vec![transform.id.clone()]
    );
    let sample = clips["move"].sample(0.).unwrap();
    assert_eq!(
        sample.channels.constraints[&transform.id][&ConstraintChannel::MixRotate],
        0.5
    );
}

#[test]
fn black_dark_tint_preserves_light_curve_and_rejects_colored_handles() {
    use serde_json::json;
    use zipzi_spine::import_animation;

    let mut source = json!({
        "skeleton":{"spine":"4.2.43"}, "bones":[{"name":"root"}],
        "slots":[{"bone":"root","name":"s","dark":"000000"}],
        "animations":{"fade":{"slots":{"s":{}}}}
    });
    let mut handles = [0.25, 0., 0.75, 1.].repeat(4);
    handles.extend([0.25, 0., 0.75, 0.].repeat(3));
    let keys = json!([
        {"light":"00000000","dark":"000000","curve":handles},
        {"time":1,"light":"ffffffff","dark":"000000"}
    ]);
    let import = |source: &serde_json::Value| {
        import_animation(
            &mut document().builder(),
            PART.into(),
            source.to_string(),
            &Default::default(),
        )
    };
    source["animations"]["fade"]["slots"]["s"]["rgba2"] = keys.clone();
    let clip = &import(&source).unwrap()["fade"];
    let color = |clip: &zipzi_animation::skeletal::SkeletalClip, time| {
        clip.sample(time).unwrap().channels.colors[&clip.document().rig().unwrap().slots[0].id]
    };
    assert_eq!(color(clip, 0.5), [0.5; 4]);

    source["animations"]["fade"]["slots"]["s"]["rgba2"][0]["curve"][17] = json!(0.5);
    let error = import(&source).unwrap_err();
    assert_eq!(error.code, "UNSUPPORTED_SPINE_FEATURE");
    assert!(error.message.ends_with("non-black dark tint between keys"));

    source["skeleton"]["spine"] = json!("3.8.99");
    source["animations"]["fade"]["slots"]["s"] = json!({"twoColor":keys});
    source["animations"]["fade"]["slots"]["s"]["twoColor"][0]["curve"] =
        json!([0.25, 0., 0.75, 1.]);
    let legacy = &import(&source).unwrap()["fade"];
    for time in [0., 0.25, 0.5, 0.875, 1.] {
        assert_eq!(color(legacy, time), color(clip, time));
    }
}

#[test]
fn bone_display_is_keyed_by_identity_and_does_not_change_setup_fk() {
    let doc = with_rig(
        r#"{"skeleton":{"spine":"4.3"},"bones":[{"name":"root"},{"name":"Face","parent":"root","x":4,"color":"ff4466ff","icon":"arrowLeftRight","iconSize":2.5,"iconRotation":-35,"visible":false}]}"#,
    );
    let rig = doc.rig().unwrap();
    assert_eq!(rig.bone_display.len(), 1);
    let face = &rig.bones[1];
    let style = &rig.bone_display[&face.id];
    assert_eq!(style.color, Some(0xff4466ff));
    assert_eq!(style.icon, "arrowLeftRight");
    assert_eq!((style.icon_size, style.icon_rotation), (2.5, -35.));
    assert!(style.hidden);
    assert_eq!(
        doc.prepared_rig().unwrap().unwrap().setup_worlds()[1].origin,
        [4., 0.]
    );
}
