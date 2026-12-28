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

#[test]
#[ignore = "requires the official Spine 4.3 C# runtime and .NET SDK 10"]
fn export_loads_in_spine_csharp() {
    let doc = with_rig(
        r#"{"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"},{"name":"arm","parent":"root"}]}"#,
    );
    let export = zipzi_spine::export::build(&doc).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("skeleton.json");
    std::fs::write(&path, export.skeleton).unwrap();
    let status = std::process::Command::new("dotnet")
        .args(["run", "--file", "tests/support/SpineLoad.cs", "--"])
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}

#[test]
fn export_skeleton_hash_tracks_content() {
    let rig = |x| {
        with_rig(
            &serde_json::json!({
                "skeleton": {"spine": "4.3.26"},
                "bones": [{"name":"root"}, {"name":"arm", "parent":"root", "x":x}]
            })
            .to_string(),
        )
    };
    let hash = |doc: &DocumentState| {
        let export = zipzi_spine::export::build(doc).unwrap();
        let json: serde_json::Value = serde_json::from_str(&export.skeleton).unwrap();
        json["skeleton"]["hash"].as_str().unwrap().to_owned()
    };
    let doc = rig(1);
    let first = hash(&doc);
    assert!(!first.is_empty());
    assert_eq!(first, hash(&doc));
    assert_ne!(first, hash(&rig(2)));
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
        repeat: false,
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
fn two_color_tint_preserves_light_and_dark_curves() {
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
    let dark = |clip: &zipzi_animation::skeletal::SkeletalClip, time| {
        clip.sample(time)
            .unwrap()
            .channels
            .dark_colors
            .get(&clip.document().rig().unwrap().slots[0].id)
            .copied()
            .unwrap_or([0.; 3])
    };
    assert_eq!(color(clip, 0.5), [0.5; 4]);
    assert_eq!(dark(clip, 0.5), [0.; 3]);

    // A Bézier handle can lift dark tint above black between two black keys.
    source["animations"]["fade"]["slots"]["s"]["rgba2"][0]["curve"][17] = json!(0.5);
    let curved = &import(&source).unwrap()["fade"];
    assert!(dark(curved, 0.5)[0] > 0.15);
    assert_eq!(dark(curved, 0.5)[1], 0.);
    assert_eq!(dark(curved, 0.5)[2], 0.);

    source["skeleton"]["spine"] = json!("3.8.99");
    source["animations"]["fade"]["slots"]["s"] = json!({"twoColor":keys});
    source["animations"]["fade"]["slots"]["s"]["twoColor"][0]["curve"] =
        json!([0.25, 0., 0.75, 1.]);
    let legacy = &import(&source).unwrap()["fade"];
    for time in [0., 0.25, 0.5, 0.875, 1.] {
        assert_eq!(color(legacy, time), color(clip, time));
        assert_eq!(dark(legacy, time), dark(clip, time));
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

#[test]
fn merge_single_mesh_slots_preserves_skin_selection_and_animated_drawing() {
    use std::collections::HashMap;
    use zipzi_core::state::{AssetContent, AssetRecord, ResourceKey};
    use zipzi_core::{DrawableFrame, FrameEvaluator};
    use zipzi_spine::{import_animation_with_options, ResolvedRegion};
    let source = r#"{
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root","x":3},{"name":"coat","parent":"root","skin":true}],
        "slots":[
            {"name":"back","bone":"root","attachment":"a"},
            {"name":"eye","bone":"root","attachment":"b"},
            {"name":"fixed","bone":"root","attachment":"c","color":"80ff40aa","blend":"additive"},
            {"name":"color","bone":"root","attachment":"d"},
            {"name":"optional","bone":"root","attachment":"e"},
            {"name":"variants","bone":"root","attachment":"f"},
            {"name":"requires-bone","bone":"coat","attachment":"g"},
            {"name":"empty","bone":"root"},
            {"name":"hidden","bone":"root"},
            {"name":"weighted","bone":"root","attachment":"w"},
            {"name":"rigid-bind","bone":"root","attachment":"r"},
            {"name":"source","bone":"root","attachment":"s"},
            {"name":"linked","bone":"root","attachment":"l"},
            {"name":"sequence","bone":"root","attachment":"seq"}
        ],
        "skins":[
            {"name":"default","attachments":{
                "back":{"a":{"path":"tile","width":2,"height":2}},
                "eye":{"b":{"path":"tile","width":2,"height":2}},
                "fixed":{"c":{"type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[0,0,1,0,0,1],"color":"40ff8080"}},
                "color":{"d":{"path":"tile","width":2,"height":2}},
                "variants":{"f":{"path":"tile","width":2,"height":2},"f2":{"path":"tile","width":4,"height":4}},
                "requires-bone":{"g":{"path":"tile","width":2,"height":2}},
                "hidden":{"h":{"path":"tile","width":2,"height":2}},
                "weighted":{"w":{"type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[2,0,0,0,0.5,1,1,0,0.5,1,0,1,0,1,1,0,0,1,1]}},
                "rigid-bind":{"r":{"type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[1,0,0,0,1,1,0,1,0,1,1,0,0,1,1]}},
                "source":{"s":{"type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[0,0,1,0,0,1]}},
                "linked":{"l":{"type":"linkedmesh","path":"tile","slot":"source","source":"s"}},
                "sequence":{"seq":{"width":2,"height":2,"path":"tile","sequence":{"count":1}}}
            }},
            {"name":"coat","bones":["coat"],"attachments":{"optional":{"e":{"path":"tile","width":2,"height":2}}}}
        ],
        "animations":{"move":{
            "bones":{"root":{"translate":[{"x":1},{"time":1,"x":4}]}},
            "slots":{"color":{"alpha":[{"value":1},{"time":1,"value":0}]},
                     "eye":{"attachment":[{"time":1,"name":null}]}},
            "drawOrder":[{"time":0.5,"offsets":[{"slot":"back","offset":1}]},{"time":1}],
            "attachments":{"default":{"source":{"s":{"deform":[{},{"time":1,"vertices":[2,3]}]}}}}
        }}
    }"#;
    let asset = "00000000-0000-4000-8000-000000000003";
    let mut input = document().builder();
    input
        .create_asset(AssetRecord {
            id: asset.into(),
            name: "tile".into(),
            content: AssetContent::Image {
                resource: ResourceKey::new(),
                width: 16,
                height: 16,
            },
        })
        .unwrap();
    let image = ResolvedRegion::whole_image(asset.into());
    let regions = HashMap::from([("tile".into(), image.clone()), ("tile1".into(), image)]);
    let import = |merge| {
        let mut draft = input.clone();
        let mut clips =
            import_animation_with_options(&mut draft, PART.into(), source, &regions, merge)
                .unwrap();
        (draft.freeze().unwrap().state, clips.remove("move").unwrap())
    };
    let (original, original_clip) = import(false);
    let (merged, merged_clip) = import(true);
    let source_without_sequence = source.replace(r#","sequence":{"count":1}"#, "");
    let mut export_draft = input.clone();
    import_animation_with_options(
        &mut export_draft,
        PART.into(),
        &source_without_sequence,
        &regions,
        false,
    )
    .unwrap();
    let exported = zipzi_spine::export::build(&export_draft.freeze().unwrap().state).unwrap();
    let json: serde_json::Value = serde_json::from_str(&exported.skeleton).unwrap();
    let tracks = &json["animations"]["move"]["attachments"]["default"];
    let donor = &tracks["source"]["s"]["deform"];
    assert_eq!(donor[1]["vertices"], serde_json::json!([2., 3.]));
    assert_eq!(&tracks["linked"]["l"]["deform"], donor);
    let rig = merged.rig().unwrap();
    assert_eq!(original.rig().unwrap().slots.len(), 14);
    assert_eq!(
        rig.slots
            .iter()
            .map(|s| s.name.as_str())
            .collect::<Vec<_>>(),
        original
            .rig()
            .unwrap()
            .slots
            .iter()
            .map(|s| s.name.as_str())
            .filter(|name| !matches!(*name, "back" | "fixed" | "rigid-bind" | "weighted"))
            .collect::<Vec<_>>()
    );
    fn named_mesh<'a>(doc: &'a DocumentState, name: &str) -> &'a zipzi_core::Mesh {
        doc.mesh_order()
            .iter()
            .map(|id| doc.mesh(id).unwrap())
            .find(|mesh| mesh.name == name)
            .unwrap()
    }
    let sequence = named_mesh(&original, "seq").sequence.as_ref().unwrap();
    assert_eq!(sequence.frames.len(), 1);
    let seq = named_mesh(&merged, "seq");
    // Setup-only sequences retain their slot even without a sequence timeline.
    assert_eq!(merged.slot_for_mesh(&seq.id).unwrap().name, "sequence");
    assert_eq!(seq.sequence.as_ref(), Some(sequence));

    let fixed = named_mesh(&merged, "c");
    assert!(merged.slot_for_mesh(&fixed.id).is_none());
    assert_eq!(fixed.parent(), rig.bones[0].id);
    assert_eq!(fixed.draw_order, Some(2.));
    let compiled = [&original, &merged].map(|doc| {
        let input = zipzi_animation::playback::model_input(doc).unwrap();
        zipzi_animation::playback::prepare_model(doc, input, None).unwrap()
    });
    let mut actors = compiled.each_ref().map(|model| {
        let mut actor = model.instance();
        actor.select(model.motion_by_name("move").unwrap()).unwrap();
        actor
    });
    for time in [0., 0.5, 1., 0.25] {
        for coat in [false, true] {
            let frame = |doc: &DocumentState, clip: &zipzi_animation::skeletal::SkeletalClip| {
                let mut frame = DrawableFrame::default();
                let skin = coat.then(|| doc.rig().unwrap().skins[1].id.as_str());
                let sample = clip.sample(time).unwrap();
                let status = FrameEvaluator::default().evaluate_rig(
                    doc,
                    &Default::default(),
                    sample.pose(skin),
                    &mut frame,
                );
                assert!(status.is_ok(), "{status:?}");
                frame
            };
            let before = frame(&original, &original_clip);
            let after = frame(&merged, &merged_clip);
            for (i, expected) in [&before, &after].into_iter().enumerate() {
                let skin = compiled[i]
                    .skins()
                    .find(|(_, s)| s.name == "coat")
                    .unwrap()
                    .0;
                actors[i]
                    .set_skins(if coat {
                        std::slice::from_ref(&skin)
                    } else {
                        &[]
                    })
                    .unwrap();
                let compact = actors[i].sample(time).unwrap();
                let mut full: Vec<_> = expected.drawables.iter().filter(|d| d.visible).collect();
                full.sort_by_key(|d| d.render_order);
                assert_eq!(
                    compact.draws().len(),
                    full.len(),
                    "time {time} coat {coat} merged {i}"
                );
                for (draw, reference) in compact.draws().zip(full) {
                    assert_eq!(draw.id, reference.id);
                    assert_eq!(draw.positions, reference.positions.as_slice());
                    assert_eq!(draw.texture_id, reference.texture_asset_id);
                    assert_eq!(draw.appearance.opacity, reference.opacity);
                }
            }
            assert_eq!(before.drawables.len(), after.drawables.len());
            for (a, b) in before.drawables.iter().zip(&after.drawables) {
                assert_eq!(
                    original.mesh(&a.id).unwrap().name,
                    merged.mesh(&b.id).unwrap().name
                );
                assert_eq!(
                    (
                        &a.positions,
                        a.visible,
                        a.opacity,
                        a.multiply_color,
                        a.blend_mode,
                        a.draw_order,
                        a.render_order
                    ),
                    (
                        &b.positions,
                        b.visible,
                        b.opacity,
                        b.multiply_color,
                        b.blend_mode,
                        b.draw_order,
                        b.render_order
                    )
                );
            }
        }
    }
}

fn weighted_elbow(merge: bool) -> (zipzi_core::state::DocumentBuilder, DocumentState) {
    use serde_json::json;
    use zipzi_core::state::{AssetContent, AssetRecord, ResourceKey};
    use zipzi_spine::{import_animation_with_options, ResolvedRegion};
    let asset = "00000000-0000-4000-8000-000000000003";
    let source = json!({
        "skeleton":{"spine":"4.3.0"},"bones":[{"name":"root"},{"name":"arm","parent":"root","x":8}],
        "slots":[{"name":"sleeve","bone":"arm","attachment":"cloth"}],
        "skins":[{"name":"default","attachments":{"sleeve":{"cloth":{"type":"mesh","path":"tile",
            "uvs":[0,0,1,0,0,1],"triangles":[0,1,2],
            "vertices":[2,0,14,4,0.25,1,2,4,0.75,1,0,15,4,1,1,0,14,5,1]}}}}],
        "animations":{"bend":{"bones":{"arm":{"rotate":[{"value":0},{"time":1,"value":90}]}}}}
    });
    let mut base = document().builder();
    base.create_asset(AssetRecord {
        id: asset.into(),
        name: "tile".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 8,
            height: 8,
        },
    })
    .unwrap();
    let regions = [("tile".into(), ResolvedRegion::whole_image(asset.into()))].into();
    let mut b = base.clone();
    import_animation_with_options(&mut b, PART.into(), source.to_string(), &regions, merge)
        .unwrap();
    (base, b.freeze().unwrap().state)
}

#[test]
fn export_preserves_weighted_elbow_with_retained_or_generated_slot() {
    use serde_json::{json, Value};
    use zipzi_spine::{import_animation_with_options, ResolvedRegion};
    for merge in [false, true] {
        let (base, doc) = weighted_elbow(merge);
        let asset = doc.asset_order()[0].as_str();
        let export = zipzi_spine::export::build(&doc).unwrap();
        let v: Value = serde_json::from_str(&export.skeleton).unwrap();
        assert_eq!(v["bones"][1]["name"], "arm");
        let slot = v["slots"][0]["name"].as_str().unwrap();
        let a = &v["skins"][0]["attachments"][slot]["cloth"];
        assert_eq!(a["hull"], 3);
        assert_eq!(
            &a["vertices"].as_array().unwrap()[..9],
            json!([2, 0, 14.0, 4.0, 0.25, 1, 2.0, 4.0, 0.75])
                .as_array()
                .unwrap()
        );
        let regions = [(
            a["path"].as_str().unwrap().to_owned(),
            ResolvedRegion::whole_image(asset.into()),
        )]
        .into();
        let mut b = base.clone();
        let clips = import_animation_with_options(
            &mut b,
            PART.into(),
            export.skeleton.as_bytes(),
            &regions,
            false,
        )
        .unwrap();
        let read = b.freeze().unwrap().state;
        let clip = &clips["bend"];
        for (time, x, y) in [(0., 11., 4.), (1., 6.5, 2.5)] {
            let sample = clip.sample(time).unwrap();
            let mut frame = zipzi_core::DrawableFrame::default();
            let s = zipzi_core::FrameEvaluator::default().evaluate_rig(
                &read,
                &Default::default(),
                sample.pose(None),
                &mut frame,
            );
            assert!(s.is_ok(), "{s:?}");
            let p = frame.drawables[0].positions[0];
            assert!((p.x - x).abs() < 1e-5 && (p.y - y).abs() < 1e-5, "{p:?}");
        }
        assert_eq!(
            export.skeleton,
            zipzi_spine::export::build(&doc).unwrap().skeleton
        );

        if merge {
            let id = &doc.mesh_order()[0];
            let mut mesh = doc.mesh(id).unwrap().clone();
            assert!(doc.hierarchy_order().mesh_bone_owners.contains_key(id));
            mesh.skinning = None;
            let mut edit = doc.builder();
            edit.replace_mesh(mesh).unwrap();
            let unbound = edit.freeze().unwrap().state;
            let export = zipzi_spine::export::build(&unbound).unwrap();
            let json: Value = serde_json::from_str(&export.skeleton).unwrap();
            assert_eq!(json["slots"][0]["bone"], json["bones"][0]["name"]);
            assert!(json["bones"][0].get("parent").is_none());
            let mut mesh = unbound.mesh(id).unwrap().clone();
            mesh.double_sided = false;
            let mut edit = unbound.builder();
            edit.replace_mesh(mesh).unwrap();
            let blockers = zipzi_spine::export::plan(&edit.freeze().unwrap().state).unwrap_err();
            assert!(blockers
                .iter()
                .any(|b| b.code == "SPINE_BACKFACE_CULLING" && b.object_id == *id));
        }
    }
}

struct NativeElbow {
    base: zipzi_core::state::DocumentBuilder,
    document: DocumentState,
    asset: String,
    motion: String,
}

fn native_elbow() -> NativeElbow {
    use std::collections::BTreeMap;
    use zipzi_core::{
        document::{MotionClipView, MotionPoint},
        skeleton::*,
        state::{AssetContent, AssetRecord, ResourceKey},
        Mesh, SpaceParentId, Vec2,
    };
    let id = || uuid::Uuid::new_v4().to_string();
    let mut base = document().builder();
    let asset = id();
    base.create_asset(AssetRecord {
        id: asset.clone(),
        name: "tile".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 2,
            height: 2,
        },
    })
    .unwrap();
    let mut edit = base.clone();
    let (upper, forearm) = (id(), id());
    for (bone, name, parent, x) in [
        (&upper, "upper", None, 0.),
        (&forearm, "forearm", Some(upper.clone()), 8.),
    ] {
        edit.create_bone(
            Some(PART.into()),
            Bone {
                id: bone.clone(),
                name: name.into(),
                parent_id: (Option::<String>::from(parent)).map(zipzi_core::SpaceParentId::Bone),
                length: 8.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: BoneLocal {
                    x,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    }
    let mut channels = SkeletalChannels::default();
    for (target, channel, value) in [
        (&upper, BoneChannel::X, 5.),
        (&forearm, BoneChannel::Rotation, 90.),
    ] {
        let track = id();
        channels.scalars.push(BoundChannel {
            before_first: zipzi_contract::function::BeforeFirst::Inactive,
            id: track,
            initial_key_id: id(),
            target: target.clone(),
            channel: Channel::Bone(channel),
            curve: NumericCurve {
                initial: MotionPoint {
                    time: 0.,
                    value: 0.,
                },
                segments: vec![LegacyInterval {
                    key_id: id(),
                    end: MotionPoint { time: 1., value },
                    interior: vec![],
                    stepped: false,
                    continuous: false,
                    spine_bezier: None,
                }
                .try_into()
                .unwrap()]
                .into(),
            },
        });
    }
    let (bg, cloth, hand) = (id(), id(), id());
    let uv = vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)];
    for (rank, (object, name)) in [(&bg, "background"), (&cloth, "cuff"), (&hand, "palm")]
        .into_iter()
        .enumerate()
    {
        let vertex_ids = vec![91, 5, 52];
        let positions = vec![Vec2::new(11., 4.), Vec2::new(12., 4.), Vec2::new(11., 5.)];
        let skinning = (object == &cloth).then(|| {
            MeshSkinning::from(
                vertex_ids
                    .iter()
                    .zip(&positions)
                    .map(|(&vertex_id, p)| {
                        let mut influences = vec![
                            BoneInfluence {
                                bone_id: upper.clone(),
                                local: Vec2::new(p.x + 3., p.y),
                                weight: 0.25,
                            },
                            BoneInfluence {
                                bone_id: forearm.clone(),
                                local: Vec2::new(p.x - 9., p.y),
                                weight: 0.75,
                            },
                        ];
                        if vertex_id == 52 {
                            influences[1].weight = 0.5;
                            for (offset, weight) in [(1., 0.125), (-1., 0.125), (4., 0.)] {
                                influences.push(BoneInfluence {
                                    bone_id: forearm.clone(),
                                    local: Vec2::new(p.x - 9. + offset, p.y),
                                    weight,
                                });
                            }
                        }
                        WeightedVertex {
                            vertex_id,
                            influences,
                        }
                    })
                    .collect::<Vec<_>>(),
            )
            .into()
        });
        edit.create_mesh(Mesh {
            id: object.clone(),
            name: name.into(),
            runtime_id: name.into(),
            part_id: PART.into(),
            texture_asset_id: asset.clone().into(),
            vertex_ids,
            base_positions: positions,
            uvs: uv.clone(),
            triangles: vec![[91, 5, 52]],
            skinning,
            parent_id: (object == &hand).then(|| SpaceParentId::Bone(forearm.clone())),
            draw_order: Some(rank as f32),
            ..Default::default()
        })
        .unwrap();
        if object != &bg {
            let track = id();
            let keys = [0., 1.].map(|time| {
                let offset = Vec2::new(2. * time, 3. * time);
                DeformKey {
                    id: id(),
                    time,
                    offset: 0,
                    values: Default::default(),
                    interpolation: None,
                    vertex_offsets: (object == &hand).then(|| {
                        vec![MeshVertexOffset {
                            vertex_id: 5,
                            offset,
                        }]
                        .into()
                    }),
                    influence_offsets: (object == &cloth).then(|| {
                        vec![MeshInfluenceOffset {
                            vertex_id: 91,
                            influence_id: 1,
                            offset,
                        }]
                        .into()
                    }),
                }
            });
            channels.deforms.insert(
                object.clone(),
                SkeletalKeyTrack {
                    id: track,
                    keys: keys.to_vec().into(),
                },
            );
        }
    }
    let order = id();
    channels.draw_order = SkeletalKeyTrack {
        id: order,
        keys: vec![
            DrawOrderKey {
                id: id(),
                time: 0.25,
                values: BTreeMap::new(),
                mesh_values: BTreeMap::from([(bg.clone(), 4)]),
            },
            DrawOrderKey {
                id: id(),
                time: 0.75,
                values: BTreeMap::new(),
                mesh_values: BTreeMap::new(),
            },
        ]
        .into(),
    };
    let motion = id();
    edit.create_motion(MotionClipView {
        id: motion.clone(),
        name: "bend".into(),
        duration: 1.,
        fps: 30.,
        looping: false,
        restricted_beziers: true,
        fade_in: None,
        fade_out: None,
        execution_order: Vec::new(),
        track_order: Vec::new(),
        tracks: Default::default(),
        events: Default::default(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: Some(SkeletalMotion {
            binding_name: "bend".into(),
            channels: channels.into(),
        }),
    })
    .unwrap();
    NativeElbow {
        base,
        document: edit.freeze().unwrap().state,
        asset,
        motion,
    }
}

#[test]
fn spine_workspace_accounts_for_expanding_sparse_weighted_deform_keys() {
    let elbow = native_elbow();
    let doc = elbow.document;
    let before = zipzi_spine::export::preflight_workspace(&doc).unwrap();
    let mut clip = doc.motion(&elbow.motion).unwrap().clone();
    let channels = std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
    let (target, track) = channels
        .deforms
        .iter_mut()
        .find(|(id, _)| doc.mesh(id).unwrap().skinning.is_some())
        .unwrap();
    let influences = doc
        .mesh(target)
        .unwrap()
        .skinning
        .as_ref()
        .unwrap()
        .influence_count();
    let template = &track.keys[1];
    track.keys = (0..102)
        .map(|i| {
            let mut key = template.clone();
            key.id = uuid::Uuid::new_v4().to_string();
            key.time = i as f32 / 101.;
            key
        })
        .collect::<Vec<_>>()
        .into();
    let mut edit = doc.builder();
    edit.replace_motion(clip).unwrap();
    let after = zipzi_spine::export::preflight_workspace(&edit.freeze().unwrap().state).unwrap();
    assert!(after - before >= 100 * influences * 2 * std::mem::size_of::<serde_json::Value>());
}

const ELBOW_TIMES: [f32; 9] = [0., 0.249, 0.25, 0.251, 0.5, 0.749, 0.75, 0.751, 1.];

fn elbow_frame(
    doc: &DocumentState,
    clip: &zipzi_animation::skeletal::SkeletalClip,
    time: Option<f32>,
) -> zipzi_core::DrawableFrame {
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let mut frame = zipzi_core::DrawableFrame::default();
    let values = Default::default();
    let status = match time {
        None => evaluator.evaluate(doc, &values, &mut frame),
        Some(time) => {
            let sample = clip.sample(time).unwrap();
            evaluator.evaluate_rig(doc, &values, sample.pose(None), &mut frame)
        }
    };
    assert!(status.is_ok(), "{status:?}");
    frame
}

#[test]
fn native_elbow_with_static_background_sparse_deforms_and_order_roundtrips() {
    use std::collections::BTreeMap;
    use zipzi_animation::skeletal::SkeletalClip;
    use zipzi_core::Vec2;

    let NativeElbow {
        mut base,
        document: original,
        asset,
        motion,
    } = native_elbow();
    let package = zipzi_spine::export::build(&original).unwrap();
    let result: serde_json::Value = serde_json::from_str(&package.skeleton).unwrap();
    assert_eq!(result["bones"].as_array().unwrap().len(), 3);
    let pages = package
        .images
        .keys()
        .map(|path| {
            (
                std::path::Path::new(path)
                    .file_stem()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
                zipzi_spine::ResolvedRegion::whole_image(asset.clone()),
            )
        })
        .collect();
    let imported = zipzi_spine::import_animation_with_options(
        &mut base,
        PART.into(),
        package.skeleton.as_bytes(),
        &pages,
        false,
    )
    .unwrap();
    let read = base.freeze().unwrap().state;
    let roundtrip_cuff = read
        .mesh_order()
        .iter()
        .map(|id| read.mesh(id).unwrap())
        .find(|m| m.name == "cuff")
        .unwrap();
    // Native vertex 52 carries four duplicate forearm influences (including a zero-weight
    // entry); Spine export consolidates duplicate bones per vertex so Spine Editor accepts it.
    let exported_verts = result["skins"][0]["attachments"]["cuff"]["cuff"]["vertices"]
        .as_array()
        .unwrap();
    assert_unique_spine_vertex_bones(exported_verts, 3);
    for vertex in &roundtrip_cuff.skinning.as_ref().unwrap().vertices {
        assert_eq!(vertex.influences.len(), 2);
        let unique: std::collections::HashSet<_> = vertex
            .influences
            .iter()
            .map(|i| i.bind.bone_id.as_str())
            .collect();
        assert_eq!(unique.len(), 2);
        assert!((vertex.influences[0].bind.weight - 0.25).abs() < 1e-6);
        assert!((vertex.influences[1].bind.weight - 0.75).abs() < 1e-6);
    }
    let native = SkeletalClip::bind_motion(&original, &motion).unwrap();
    let capture = |doc: &DocumentState, clip: &SkeletalClip, t| {
        elbow_frame(doc, clip, Some(t))
            .drawables
            .iter()
            .map(|d| {
                let mut points: Vec<_> = d
                    .uvs
                    .iter()
                    .zip(&d.positions)
                    .map(|(uv, p)| ((uv.x.to_bits(), uv.y.to_bits()), *p))
                    .collect();
                points.sort_by_key(|p| p.0);
                (
                    doc.mesh(&d.id).unwrap().name.clone(),
                    (d.render_order, d.visible, points),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    for t in ELBOW_TIMES {
        let src = capture(&original, &native, t);
        let dst = capture(&read, &imported["bend"], t);
        assert!(
            src.keys().eq(dst.keys()),
            "{:?} vs {:?}",
            src.keys(),
            dst.keys()
        );
        assert_eq!(src["background"].2[0].1, Vec2::new(11., 4.));
        for (name, (rank, visible, points)) in src {
            let (got_rank, got_visible, got_points) = &dst[&name];
            assert_eq!((rank, visible), (*got_rank, *got_visible), "{name} at {t}");
            assert_eq!(points.len(), got_points.len());
            for ((uv, a), (got_uv, b)) in points.iter().zip(got_points) {
                assert_eq!(uv, got_uv);
                assert!(
                    (a.x - b.x).hypot(a.y - b.y) < 1e-5,
                    "{name} at {t}: {a:?} vs {b:?}"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires the official Spine 4.3 runtime and Node 24+"]
fn native_elbow_frames_match_official_export_playback() {
    use serde_json::json;
    use std::{fs, path::Path, process::Command};
    use zipzi_animation::skeletal::SkeletalClip;

    let mut elbow = native_elbow();
    let mut motion = elbow.document.motion(&elbow.motion).unwrap().clone();
    motion.looping = true;
    let period = motion.duration + 1. / motion.fps;
    let mut edit = elbow.document.builder();
    edit.replace_motion(motion).unwrap();
    elbow.document = edit.freeze().unwrap().state;
    let clip = SkeletalClip::bind_motion(&elbow.document, &elbow.motion).unwrap();
    let package = zipzi_spine::export::build(&elbow.document).unwrap();
    let scratch = tempfile::tempdir().unwrap();
    let stem = scratch.path().join("skeleton");
    fs::write(stem.with_extension("json"), package.skeleton).unwrap();
    fs::write(stem.with_extension("atlas"), package.atlas).unwrap();

    let mut frames = Vec::new();
    let times = ELBOW_TIMES
        .into_iter()
        .chain([1.015, period + 0.002, period + 0.25]);
    for time in std::iter::once(None).chain(times.map(Some)) {
        let mut frame = elbow_frame(&elbow.document, &clip, time.map(|t| t % period));
        frame.drawables.sort_by_key(|d| d.render_order);
        let slots: Vec<_> = frame.drawables.iter().filter(|d| d.visible).map(|d| {
            let mut vertices: Vec<_> = d.uvs.iter().zip(&d.positions)
                .map(|(uv, p)| [uv.x, uv.y, p.x, p.y]).collect();
            vertices.sort_by(|a, b| a[0].total_cmp(&b[0]).then_with(|| a[1].total_cmp(&b[1])));
            json!({"attachment": elbow.document.mesh(&d.id).unwrap().name, "vertices": vertices})
        }).collect();
        frames.push(json!({"time": time, "slots": slots}));
    }
    let reference = scratch.path().join("native.json");
    fs::write(
        &reference,
        json!({"clip": "bend", "duration": period, "loop": true, "frames": frames}).to_string(),
    )
    .unwrap();
    let output = Command::new("node")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .arg("crates/zipzi-spine/tests/support/spine_export_oracle.mjs")
        .arg(reference)
        .arg(stem)
        .arg(scratch.path())
        .arg("--native-frames")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn spine_42_preserves_recovered_no_scale_rotation_for_later_constraints() {
    use serde_json::json;
    let source = json!({
        "skeleton":{"spine":"4.2.43"},
        "bones":[{"name":"root"},{"name":"holder","parent":"root","rotation":30},
                 {"name":"blade","parent":"holder","rotation":60,"inherit":"noScale"},
                 {"name":"target","parent":"root","rotation":110},
                 {"name":"follower","parent":"root"}],
        "transform":[
            {"name":"tip","order":0,"bones":["blade"],"target":"target","mixRotate":0.5,
             "mixX":0,"mixY":0,"mixScaleX":0,"mixScaleY":0,"mixShearY":0},
            {"name":"parent","order":1,"bones":["holder"],"target":"target",
             "mixX":0,"mixY":0,"mixScaleX":0,"mixScaleY":0,"mixShearY":0}
        ]
    });
    let check_pose = |doc: &DocumentState, bone: &str, expected: f64| {
        let rig = doc.rig().unwrap();
        assert!(rig.constraints[0].legacy_spine_42);
        assert!(!rig.constraints[1].legacy_spine_42);
        let index = rig.bones.iter().position(|b| b.name == bone).unwrap();
        let prepared = doc.prepared_rig().unwrap().unwrap();
        let pose = &prepared.setup_worlds()[index];
        let angle = pose.x_axis[1].atan2(pose.x_axis[0]).to_degrees();
        assert!((angle - expected).abs() < 1e-5, "{angle}");
    };
    let import = |text: &str| {
        let mut builder = document().builder();
        zipzi_spine::import_mesh_setup(&mut builder, PART.into(), text, &Default::default())
            .unwrap();
        builder.freeze().unwrap().state
    };
    let mut local = source.clone();
    local["transform"][1]["local"] = json!(true);
    local["transform"][1]["target"] = json!("blade");
    local["transform"][1]["bones"] = json!(["follower"]);
    for (source, bone, expected) in [(source, "blade", 120.), (local, "follower", 10.)] {
        let mut doc = import(&source.to_string());
        for _ in 0..3 {
            check_pose(&doc, bone, expected);
            let exported = zipzi_spine::export::build(&doc).unwrap();
            let json: serde_json::Value = serde_json::from_str(&exported.skeleton).unwrap();
            assert_eq!(exported.format, "spine-4.2");
            assert_eq!(json["skeleton"]["spine"], "4.2.43");
            assert!(json["skeleton"]["hash"]
                .as_str()
                .is_some_and(|s| !s.is_empty()));
            assert_eq!(json["transform"][0]["target"], "target");
            doc = import(&exported.skeleton);
        }
    }
}

fn assert_unique_spine_vertex_bones(vertices: &[serde_json::Value], vertex_count: usize) {
    let mut cursor = 0usize;
    for vertex in 0..vertex_count {
        let count = vertices[cursor].as_u64().expect("influence count") as usize;
        cursor += 1;
        let mut seen = std::collections::HashSet::with_capacity(count);
        for _ in 0..count {
            let bone = vertices[cursor].as_u64().expect("bone index");
            assert!(
                seen.insert(bone),
                "vertex {vertex} repeats bone index {bone} in {vertices:?}"
            );
            cursor += 4;
        }
    }
    assert_eq!(cursor, vertices.len());
}

#[test]
fn export_preserves_five_distinct_bone_influences_including_zero_weight() {
    use zipzi_core::{
        skeleton::*,
        state::{AssetContent, AssetRecord, ResourceKey},
        Mesh, Vec2,
    };
    let id = || uuid::Uuid::new_v4().to_string();
    let mut base = document().builder();
    let asset = id();
    base.create_asset(AssetRecord {
        id: asset.clone(),
        name: "tile".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 2,
            height: 2,
        },
    })
    .unwrap();
    let mut edit = base.clone();
    let bones: Vec<_> = (0..5).map(|_| id()).collect();
    for (i, bone) in bones.iter().enumerate() {
        edit.create_bone(
            Some(PART.into()),
            Bone {
                id: bone.clone(),
                name: format!("b{i}"),
                parent_id: ((i > 0).then(|| bones[0].clone())).map(zipzi_core::SpaceParentId::Bone),
                length: 4.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup: BoneLocal {
                    x: i as f64 * 2.,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .unwrap();
    }
    let vertex_ids = vec![1, 2, 3];
    let positions = vec![Vec2::new(0., 0.), Vec2::new(4., 0.), Vec2::new(0., 4.)];
    let skinning = MeshSkinning::from(vec![
        WeightedVertex {
            vertex_id: 1,
            influences: vec![
                BoneInfluence {
                    bone_id: bones[0].clone(),
                    local: Vec2::new(0., 0.),
                    weight: 0.25,
                },
                BoneInfluence {
                    bone_id: bones[1].clone(),
                    local: Vec2::new(-2., 0.),
                    weight: 0.25,
                },
                BoneInfluence {
                    bone_id: bones[2].clone(),
                    local: Vec2::new(-4., 0.),
                    weight: 0.25,
                },
                BoneInfluence {
                    bone_id: bones[3].clone(),
                    local: Vec2::new(-6., 0.),
                    weight: 0.25,
                },
                BoneInfluence {
                    bone_id: bones[4].clone(),
                    local: Vec2::new(-8., 0.),
                    weight: 0.,
                },
            ],
        },
        WeightedVertex {
            vertex_id: 2,
            influences: vec![BoneInfluence {
                bone_id: bones[0].clone(),
                local: Vec2::new(4., 0.),
                weight: 1.,
            }],
        },
        WeightedVertex {
            vertex_id: 3,
            influences: vec![BoneInfluence {
                bone_id: bones[0].clone(),
                local: Vec2::new(0., 4.),
                weight: 1.,
            }],
        },
    ]);
    edit.create_mesh(Mesh {
        id: id(),
        name: "five".into(),
        runtime_id: "five".into(),
        part_id: PART.into(),
        texture_asset_id: asset.clone().into(),
        vertex_ids,
        base_positions: positions,
        uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
        triangles: vec![[1, 2, 3]],
        skinning: Some(skinning.into()),
        ..Default::default()
    })
    .unwrap();
    let doc = edit.freeze().unwrap().state;
    let package = zipzi_spine::export::build(&doc).unwrap();
    let result: serde_json::Value = serde_json::from_str(&package.skeleton).unwrap();
    let verts = result["skins"][0]["attachments"]["five"]["five"]["vertices"]
        .as_array()
        .unwrap();
    assert_unique_spine_vertex_bones(verts, 3);
    let pages = package
        .images
        .keys()
        .map(|path| {
            (
                std::path::Path::new(path)
                    .file_stem()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
                zipzi_spine::ResolvedRegion::whole_image(asset.clone()),
            )
        })
        .collect();
    zipzi_spine::import_mesh_setup(&mut base, PART.into(), &package.skeleton, &pages).unwrap();
    let roundtrip = base.freeze().unwrap().state;
    let mesh = roundtrip.mesh(&roundtrip.mesh_order()[0]).unwrap();
    let five = mesh
        .skinning
        .as_ref()
        .unwrap()
        .vertices
        .iter()
        .find(|v| v.influences.len() == 5)
        .unwrap();
    assert_eq!(five.influences[4].bind.weight, 0.);
}

#[test]
fn export_consolidates_duplicate_bone_influences_with_deforms_and_control_shapes() {
    use std::collections::BTreeMap;
    use zipzi_animation::skeletal::SkeletalClip;
    use zipzi_core::{
        document::{MotionClipView, MotionPoint},
        skeleton::*,
        state::{AssetContent, AssetRecord, ResourceKey},
        Mesh, Vec2,
    };
    let id = || uuid::Uuid::new_v4().to_string();
    let mut base = document().builder();
    let asset = id();
    base.create_asset(AssetRecord {
        id: asset.clone(),
        name: "tile".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 2,
            height: 2,
        },
    })
    .unwrap();
    let mut edit = base.clone();
    let (root, child, zero) = (id(), id(), id());
    for (bone, name, parent, setup) in [
        (&root, "root", None, BoneLocal::default()),
        (
            &child,
            "child",
            Some(root.clone()),
            BoneLocal {
                x: 6.,
                y: 2.,
                scale_x: 1.5,
                scale_y: 0.75,
                ..Default::default()
            },
        ),
        (
            &zero,
            "zero",
            Some(root.clone()),
            BoneLocal {
                x: -3.,
                ..Default::default()
            },
        ),
    ] {
        edit.create_bone(
            Some(PART.into()),
            Bone {
                id: bone.clone(),
                name: name.into(),
                parent_id: (Option::<String>::from(parent)).map(zipzi_core::SpaceParentId::Bone),
                length: 5.,
                surface_anchor: None,
                motion_space: None,
                inherit: Default::default(),
                setup,
                ..Default::default()
            },
        )
        .unwrap();
    }
    let mesh_id = id();
    let slot_id = id();
    let ph_mesh = id();
    let ph_box = id();
    let box_id = id();
    let skin_id = id();
    // Vertex 10 carries duplicate influences for both `child` (positive weights 0.25 + 0.50)
    // and `zero` (two zero-weight entries); vertex 20 carries duplicate `root` influences.
    let mesh_skinning = MeshSkinning {
        reference: None,
        vertices: vec![
            MeshSkinVertex {
                vertex_id: 10,
                influences: vec![
                    MeshSkinInfluence {
                        id: 0,
                        bind: BoneInfluence {
                            bone_id: root.clone(),
                            local: Vec2::new(1., 2.),
                            weight: 0.25,
                        },
                    },
                    MeshSkinInfluence {
                        id: 1,
                        bind: BoneInfluence {
                            bone_id: child.clone(),
                            local: Vec2::new(-2., 1.),
                            weight: 0.25,
                        },
                    },
                    MeshSkinInfluence {
                        id: 2,
                        bind: BoneInfluence {
                            bone_id: child.clone(),
                            local: Vec2::new(4., -5.),
                            weight: 0.5,
                        },
                    },
                    MeshSkinInfluence {
                        id: 3,
                        bind: BoneInfluence {
                            bone_id: zero.clone(),
                            local: Vec2::new(1., 0.),
                            weight: 0.,
                        },
                    },
                    MeshSkinInfluence {
                        id: 4,
                        bind: BoneInfluence {
                            bone_id: zero.clone(),
                            local: Vec2::new(5., 2.),
                            weight: 0.,
                        },
                    },
                ],
            },
            MeshSkinVertex {
                vertex_id: 20,
                influences: vec![
                    MeshSkinInfluence {
                        id: 0,
                        bind: BoneInfluence {
                            bone_id: root.clone(),
                            local: Vec2::new(8., 0.),
                            weight: 0.4,
                        },
                    },
                    MeshSkinInfluence {
                        id: 1,
                        bind: BoneInfluence {
                            bone_id: root.clone(),
                            local: Vec2::new(12., 2.),
                            weight: 0.6,
                        },
                    },
                ],
            },
            MeshSkinVertex {
                vertex_id: 30,
                influences: vec![MeshSkinInfluence {
                    id: 0,
                    bind: BoneInfluence {
                        bone_id: child.clone(),
                        local: Vec2::new(0., 4.),
                        weight: 1.,
                    },
                }],
            },
        ]
        .into(),
    };
    edit.create_mesh(Mesh {
        id: mesh_id.clone(),
        name: "dup".into(),
        runtime_id: "dup".into(),
        part_id: PART.into(),
        texture_asset_id: asset.clone().into(),
        vertex_ids: vec![10, 20, 30],
        base_positions: vec![Vec2::new(0., 0.), Vec2::new(10., 0.), Vec2::new(0., 10.)],
        uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
        triangles: vec![[10, 20, 30]],
        skinning: Some(mesh_skinning.into()),
        ..Default::default()
    })
    .unwrap();
    let control_weights = vec![
        WeightedVertex {
            vertex_id: 1,
            influences: vec![
                BoneInfluence {
                    bone_id: child.clone(),
                    local: Vec2::new(0., 0.),
                    weight: 0.25,
                },
                BoneInfluence {
                    bone_id: child.clone(),
                    local: Vec2::new(4., 8.),
                    weight: 0.75,
                },
            ],
        },
        WeightedVertex {
            vertex_id: 2,
            influences: vec![BoneInfluence {
                bone_id: root.clone(),
                local: Vec2::new(2., 0.),
                weight: 1.,
            }],
        },
        WeightedVertex {
            vertex_id: 3,
            influences: vec![BoneInfluence {
                bone_id: root.clone(),
                local: Vec2::new(0., 2.),
                weight: 1.,
            }],
        },
    ];
    edit.create_slot(Slot {
        id: slot_id.clone(),
        name: "s".into(),
        bone_id: root.clone(),
        color: [1.; 4],
        dark_color: None,
        placeholders: vec![
            Placeholder {
                id: ph_mesh.clone(),
                name: "dup".into(),
            },
            Placeholder {
                id: ph_box.clone(),
                name: "bbox".into(),
            },
        ],
        setup_placeholder_id: Some(ph_mesh.clone()),
        members: Default::default(),
        draw_order: 0,
        legacy_attachment_ties: false,
    })
    .unwrap();
    edit.add_mesh_member(&slot_id, &mesh_id).unwrap();
    edit.create_control_shape(
        &slot_id,
        box_id.clone(),
        "bbox".into(),
        ControlShape {
            kind: ControlKind::BoundingBox,
            vertex_ids: vec![1, 2, 3],
            vertices: vec![Vec2::new(0., 0.), Vec2::new(2., 0.), Vec2::new(0., 2.)],
            skinning: None,
        },
        Some(control_weights),
    )
    .unwrap();
    edit.create_skin(Skin {
        id: skin_id.clone(),
        name: "default".into(),
        entries: vec![
            SkinEntry {
                slot_id: slot_id.clone(),
                placeholder_id: ph_mesh.clone(),
                target_id: mesh_id.clone(),
            },
            SkinEntry {
                slot_id: slot_id.clone(),
                placeholder_id: ph_box.clone(),
                target_id: box_id.clone(),
            },
        ],
    })
    .unwrap();
    let mut channels = SkeletalChannels::default();
    channels.scalars.push(BoundChannel {
        before_first: zipzi_contract::function::BeforeFirst::Inactive,
        id: id(),
        initial_key_id: id(),
        target: child.clone(),
        channel: Channel::Bone(BoneChannel::Rotation),
        curve: NumericCurve {
            initial: MotionPoint {
                time: 0.,
                value: 0.,
            },
            segments: vec![LegacyInterval {
                key_id: id(),
                end: MotionPoint {
                    time: 1.,
                    value: 75.,
                },
                interior: vec![],
                stepped: false,
                continuous: false,
                spine_bezier: None,
            }
            .try_into()
            .unwrap()]
            .into(),
        },
    });
    // Packed source_deforms: 8 unmerged influence slots for mesh_id (5 + 2 + 1)
    channels.source_deforms.insert(
        mesh_id.clone(),
        SkeletalKeyTrack {
            id: id(),
            keys: vec![
                DeformKey {
                    id: id(),
                    time: 0.,
                    offset: 0,
                    values: vec![
                        // v10: root, child#1, child#2, zero#1, zero#2
                        1., 0., 2., -1., -4., 5., 9., 9., -3., 1., 0.5, 1., -1.5,
                        2., // v20: root#1, root#2
                        0., 0., // v30: child
                    ]
                    .into(),
                    interpolation: None,
                    vertex_offsets: None,
                    influence_offsets: None,
                },
                DeformKey {
                    id: id(),
                    time: 1.,
                    offset: 0,
                    values: vec![
                        0., 2., 6., 3., 0., -3., 1., 1., 1., 1., 2., -2., 4., 1., 1., -1.,
                    ]
                    .into(),
                    interpolation: None,
                    vertex_offsets: None,
                    influence_offsets: None,
                },
            ]
            .into(),
        },
    );
    // Authored per-influence deform offsets on duplicate child influences of v10
    channels.deforms.insert(
        mesh_id.clone(),
        SkeletalKeyTrack {
            id: id(),
            keys: vec![
                DeformKey {
                    id: id(),
                    time: 0.,
                    offset: 0,
                    values: Default::default(),
                    interpolation: None,
                    vertex_offsets: None,
                    influence_offsets: Some(
                        vec![
                            MeshInfluenceOffset {
                                vertex_id: 10,
                                influence_id: 1,
                                offset: Vec2::new(-1., 2.),
                            },
                            MeshInfluenceOffset {
                                vertex_id: 10,
                                influence_id: 2,
                                offset: Vec2::new(2., -1.),
                            },
                        ]
                        .into(),
                    ),
                },
                DeformKey {
                    id: id(),
                    time: 0.5,
                    offset: 0,
                    values: Default::default(),
                    interpolation: None,
                    vertex_offsets: None,
                    influence_offsets: Some(
                        vec![
                            MeshInfluenceOffset {
                                vertex_id: 10,
                                influence_id: 1,
                                offset: Vec2::new(3., 0.),
                            },
                            MeshInfluenceOffset {
                                vertex_id: 10,
                                influence_id: 2,
                                offset: Vec2::new(0., 6.),
                            },
                        ]
                        .into(),
                    ),
                },
            ]
            .into(),
        },
    );
    // Packed source_deforms on weighted ControlShape (4 unmerged slots: 2 + 1 + 1)
    channels.source_deforms.insert(
        box_id.clone(),
        SkeletalKeyTrack {
            id: id(),
            keys: vec![DeformKey {
                id: id(),
                time: 0.,
                offset: 0,
                values: vec![4., 0., 0., 4., 1., 1., 0., 0.].into(),
                interpolation: None,
                vertex_offsets: None,
                influence_offsets: None,
            }]
            .into(),
        },
    );
    let motion_id = id();
    edit.create_motion(MotionClipView {
        id: motion_id.clone(),
        name: "anim".into(),
        duration: 1.,
        fps: 30.,
        looping: false,
        restricted_beziers: true,
        fade_in: None,
        fade_out: None,
        execution_order: Vec::new(),
        track_order: Vec::new(),
        tracks: Default::default(),
        events: Default::default(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: Some(SkeletalMotion {
            binding_name: "anim".into(),
            channels: channels.into(),
        }),
    })
    .unwrap();
    let original = edit.freeze().unwrap().state;
    let package = zipzi_spine::export::build(&original).unwrap();
    let json: serde_json::Value = serde_json::from_str(&package.skeleton).unwrap();

    // Both mesh and control shape must have zero duplicate bones per vertex in Spine JSON.
    let mesh_verts = json["skins"][0]["attachments"]["s"]["dup"]["vertices"]
        .as_array()
        .unwrap();
    assert_unique_spine_vertex_bones(mesh_verts, 3);
    let box_verts = json["skins"][0]["attachments"]["s"]["bbox"]["vertices"]
        .as_array()
        .unwrap();
    assert_unique_spine_vertex_bones(box_verts, 3);
    // Control shape vertex 1 merged child(0.25, (0,0)) + child(0.75, (4,8)) -> child(1.0, (3,6))
    // and deform (0.25*(4,0) + 0.75*(0,4)) = (1, 3).
    assert_eq!(box_verts[0], 1);
    assert!((box_verts[2].as_f64().unwrap() - 3.).abs() < 1e-5);
    assert!((box_verts[3].as_f64().unwrap() - 6.).abs() < 1e-5);
    let box_deform = json["animations"]["anim"]["attachments"]["default"]["s"]["bbox"]["deform"][0]
        ["vertices"]
        .as_array()
        .unwrap();
    assert!((box_deform[0].as_f64().unwrap() - 1.).abs() < 1e-5);
    assert!((box_deform[1].as_f64().unwrap() - 3.).abs() < 1e-5);

    // Re-import exported Spine JSON and check exact animated vertex parity across poses.
    let pages = package
        .images
        .keys()
        .map(|path| {
            (
                std::path::Path::new(path)
                    .file_stem()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_owned(),
                zipzi_spine::ResolvedRegion::whole_image(asset.clone()),
            )
        })
        .collect();
    let imported = zipzi_spine::import_animation_with_options(
        &mut base,
        PART.into(),
        package.skeleton.as_bytes(),
        &pages,
        false,
    )
    .unwrap();
    let roundtrip = base.freeze().unwrap().state;
    let native_clip = SkeletalClip::bind_motion(&original, &motion_id).unwrap();
    let capture = |doc: &DocumentState, clip: &SkeletalClip, t| {
        let mut pts: BTreeMap<(u32, u32), Vec2> = BTreeMap::new();
        let frame = elbow_frame(doc, clip, Some(t));
        let d = &frame.drawables[0];
        for (uv, p) in d.uvs.iter().zip(&d.positions) {
            pts.insert((uv.x.to_bits(), uv.y.to_bits()), *p);
        }
        pts
    };
    for t in [0., 0.25, 0.5, 0.75, 1.] {
        let src = capture(&original, &native_clip, t);
        let dst = capture(&roundtrip, &imported["anim"], t);
        assert_eq!(src.len(), dst.len());
        for (uv, a) in src {
            let b = dst[&uv];
            assert!(
                (a.x - b.x).hypot(a.y - b.y) < 1e-4,
                "mismatch at t={t}: {a:?} vs {b:?}"
            );
        }
    }
}

#[test]
fn export_uses_readable_deduplicated_texture_names_and_roundtrips_idempotently() {
    use zipzi_core::{
        state::{AssetContent, AssetRecord, ResourceKey},
        Mesh, Vec2,
    };
    let mut base = document().builder();
    let mut edit = base.clone();
    let leg_a = "11111111-0000-4000-8000-000000000001".to_owned();
    let leg_b = "22222222-0000-4000-8000-000000000002".to_owned();
    let unnamed = "33333333-0000-4000-8000-000000000003".to_owned();
    let shared = "44444444-0000-4000-8000-000000000004".to_owned();
    for (id, name) in [
        (&leg_a, "leg_L.png"),
        (&leg_b, "LEG_L"),
        (&unnamed, ""),
        (&shared, "tile.png"),
    ] {
        let record = AssetRecord {
            id: id.clone(),
            name: name.into(),
            content: AssetContent::Image {
                resource: ResourceKey::new(),
                width: 4,
                height: 4,
            },
        };
        edit.create_asset(record.clone()).unwrap();
        if id == &leg_a {
            base.create_asset(AssetRecord {
                name: "images/leg_L.png".into(),
                ..record
            })
            .unwrap();
        }
    }
    let add_mesh = |edit: &mut zipzi_core::state::DocumentBuilder,
                    id: &str,
                    name: &str,
                    asset: &str,
                    repeat: Option<bool>| {
        edit.create_mesh(Mesh {
            id: id.into(),
            name: name.into(),
            runtime_id: name.into(),
            part_id: PART.into(),
            texture_asset_id: asset.to_owned().into(),
            texture_repeat: repeat,
            vertex_ids: vec![1, 2, 3],
            base_positions: vec![Vec2::new(0., 0.), Vec2::new(2., 0.), Vec2::new(0., 2.)],
            uvs: vec![Vec2::new(0., 0.), Vec2::new(1., 0.), Vec2::new(0., 1.)],
            triangles: vec![[1, 2, 3]],
            ..Default::default()
        })
        .unwrap();
    };
    add_mesh(
        &mut edit,
        "10000000-0000-4000-8000-000000000001",
        "leg_L",
        &leg_a,
        Some(false),
    );
    add_mesh(
        &mut edit,
        "10000000-0000-4000-8000-000000000002",
        "leg_alt",
        &leg_b,
        Some(false),
    );
    add_mesh(
        &mut edit,
        "10000000-0000-4000-8000-000000000003",
        "arm_R",
        &unnamed,
        Some(false),
    );
    add_mesh(
        &mut edit,
        "10000000-0000-4000-8000-000000000004",
        "tile_rep",
        &shared,
        Some(true),
    );
    add_mesh(
        &mut edit,
        "10000000-0000-4000-8000-000000000005",
        "tile_clp",
        &shared,
        Some(false),
    );
    let doc = edit.freeze().unwrap().state;
    let package = zipzi_spine::export::build(&doc).unwrap();
    assert_eq!(
        package.images.keys().cloned().collect::<Vec<_>>(),
        vec![
            "images/LEG_L-22222222.png",
            "images/arm_R.png",
            "images/leg_L.png",
            "images/tile-clamp.png",
            "images/tile-repeat.png",
        ]
    );
    let skeleton: serde_json::Value = serde_json::from_str(&package.skeleton).unwrap();
    let attachments = &skeleton["skins"][0]["attachments"];
    assert_eq!(attachments["leg_L"]["leg_L"]["path"], "leg_L");
    assert_eq!(attachments["leg_alt"]["leg_alt"]["path"], "LEG_L-22222222");
    assert_eq!(attachments["arm_R"]["arm_R"]["path"], "arm_R");
    assert_eq!(attachments["tile_rep"]["tile_rep"]["path"], "tile-repeat");
    assert_eq!(attachments["tile_clp"]["tile_clp"]["path"], "tile-clamp");
    assert!(package.atlas.contains("images/leg_L.png\n"));
    assert!(package.atlas.contains("\nleg_L\nbounds: 0,0,4,4\n"));

    // Exporting a single mesh whose asset was imported with path "images/leg_L.png"
    // keeps "images/leg_L.png" without accumulating prefixes.
    add_mesh(
        &mut base,
        "10000000-0000-4000-8000-000000000010",
        "leg_L",
        &leg_a,
        Some(false),
    );
    let reexported = zipzi_spine::export::build(&base.freeze().unwrap().state).unwrap();
    assert_eq!(
        reexported.images.keys().cloned().collect::<Vec<_>>(),
        vec!["images/leg_L.png"]
    );
}

#[test]
fn export_splits_vertex_touching_islands_and_skips_unreferenced_slot_members() {
    use zipzi_core::{
        skeleton::*,
        state::{AssetContent, AssetRecord, ResourceKey},
        Mesh, SpaceParentId, Vec2,
    };

    let mut edit = document().builder();
    let asset = "11111111-1111-4111-8111-111111111111".to_owned();
    edit.create_asset(AssetRecord {
        id: asset.clone(),
        name: "atlas.png".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 4,
            height: 4,
        },
    })
    .unwrap();
    let p = |x, y| Vec2::new(x, y);
    let bowtie_id = "22222222-2222-4222-8222-222222222222".to_owned();
    edit.create_mesh(Mesh {
        id: bowtie_id.clone(),
        runtime_id: "bowtie".into(),
        name: "bowtie".into(),
        part_id: PART.into(),
        texture_asset_id: asset.clone().into(),
        double_sided: true,
        vertex_ids: vec![0, 1, 2, 3, 4],
        base_positions: vec![p(0., 0.), p(1., 0.), p(0., 1.), p(-1., 0.), p(0., -1.)],
        uvs: vec![p(0.5, 0.5), p(1., 0.5), p(0.5, 1.), p(0., 0.5), p(0.5, 0.)],
        triangles: vec![[0, 1, 2], [0, 3, 4]],
        ..Default::default()
    })
    .unwrap();

    // Put a 1-island mesh in the slot's skin and an unreferenced 2-island mesh in slot.members.
    let bone_id = "33333333-3333-4333-8333-333333333333".to_owned();
    let slot_id = "44444444-4444-4444-8444-444444444444".to_owned();
    let ph_id = "55555555-5555-4555-8555-555555555555".to_owned();
    let skin_id = "66666666-6666-4666-8666-666666666666".to_owned();
    let used_mesh = "77777777-7777-4777-8777-777777777777".to_owned();
    let unused_mesh = "88888888-8888-4888-8888-888888888888".to_owned();
    edit.create_bone(
        Some(PART.into()),
        Bone {
            id: bone_id.clone(),
            name: "root".into(),
            parent_id: None,
            length: 0.,
            surface_anchor: None,
            motion_space: None,
            inherit: Default::default(),
            setup: Default::default(),
            ..Default::default()
        },
    )
    .unwrap();
    edit.create_mesh(Mesh {
        id: used_mesh.clone(),
        runtime_id: "used".into(),
        name: "used".into(),
        part_id: PART.into(),
        parent_id: Some(SpaceParentId::Bone(bone_id.clone())),
        texture_asset_id: asset.clone().into(),
        double_sided: true,
        vertex_ids: vec![0, 1, 2],
        base_positions: vec![p(0., 0.), p(1., 0.), p(0., 1.)],
        uvs: vec![p(0., 0.), p(1., 0.), p(0., 1.)],
        triangles: vec![[0, 1, 2]],
        ..Default::default()
    })
    .unwrap();
    edit.create_mesh(Mesh {
        id: unused_mesh.clone(),
        runtime_id: "unused".into(),
        name: "unused".into(),
        part_id: PART.into(),
        parent_id: Some(SpaceParentId::Bone(bone_id.clone())),
        texture_asset_id: asset.into(),
        double_sided: true,
        vertex_ids: vec![0, 1, 2, 3, 4, 5],
        base_positions: vec![
            p(0., 0.),
            p(1., 0.),
            p(0., 1.),
            p(2., 0.),
            p(3., 0.),
            p(2., 1.),
        ],
        uvs: vec![
            p(0., 0.),
            p(0.25, 0.),
            p(0., 0.5),
            p(0.5, 0.),
            p(0.75, 0.),
            p(0.5, 0.5),
        ],
        triangles: vec![[0, 1, 2], [3, 4, 5]],
        ..Default::default()
    })
    .unwrap();
    edit.create_slot(Slot {
        id: slot_id.clone(),
        draw_order: 0,
        legacy_attachment_ties: false,
        name: "badge".into(),
        bone_id,
        setup_placeholder_id: Some(ph_id.clone()),
        color: [1., 1., 1., 1.],
        dark_color: None,
        placeholders: vec![Placeholder {
            id: ph_id.clone(),
            name: "badge".into(),
        }],
        members: Default::default(),
    })
    .unwrap();
    edit.add_mesh_member(&slot_id, &used_mesh).unwrap();
    edit.add_mesh_member(&slot_id, &unused_mesh).unwrap();
    edit.create_skin(Skin {
        id: skin_id.clone(),
        name: "default".into(),
        entries: vec![SkinEntry {
            slot_id,
            placeholder_id: ph_id,
            target_id: used_mesh,
        }],
    })
    .unwrap();
    edit.set_default_skin(Some(skin_id)).unwrap();
    let doc = edit.freeze().unwrap().state;
    let package = zipzi_spine::export::build(&doc).unwrap();
    let data: serde_json::Value = serde_json::from_str(&package.skeleton).unwrap();
    let slot_names: Vec<_> = data["slots"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert!(slot_names.contains(&"bowtie"));
    assert!(slot_names.contains(&"bowtie-island-2"));
    assert!(slot_names.contains(&"badge"));
    assert!(!slot_names.contains(&"badge-island-2"));
    for name in ["bowtie", "bowtie-island-2"] {
        let mesh = &data["skins"][0]["attachments"][name][name];
        assert_eq!(mesh["hull"], 3);
        assert_eq!(mesh["triangles"].as_array().unwrap().len(), 3);
    }
}

#[test]
fn preflight_report_orders_stages_and_resolves_event_and_document_metadata() {
    use zipzi_contract::kernel::{QuerySource, SessionKey, Version};
    use zipzi_core::{
        document::{MotionClipView, MotionEvent},
        skeleton::*,
        Mesh, Vec2,
    };

    let base_ws = zipzi_spine::export::inspection_workspace(&document());
    let mut edit = document().builder();
    let p = |x, y| Vec2::new(x, y);
    let pts = vec![
        p(0., 0.),
        p(1., 0.),
        p(1., 1.),
        p(0., 1.),
        p(0.25, 0.25),
        p(0.75, 0.25),
        p(0.75, 0.75),
        p(0.25, 0.75),
    ];
    let faces = (0..4u32)
        .flat_map(|i| {
            let j = (i + 1) % 4;
            [[i, j, j + 4], [i, j + 4, i + 4]]
        })
        .collect();
    edit.create_mesh(Mesh {
        id: "11111111-1111-4111-8111-111111111111".into(),
        runtime_id: "ring".into(),
        name: "ring".into(),
        part_id: PART.into(),
        double_sided: false,
        vertex_ids: (0..8).collect(),
        base_positions: pts.clone(),
        uvs: pts,
        triangles: faces,
        ..Default::default()
    })
    .unwrap();
    let skin_id = "22222222-2222-4222-8222-222222222222".to_owned();
    let bone_id = "33333333-3333-4333-8333-333333333333".to_owned();
    edit.create_bone(
        Some(PART.into()),
        Bone {
            id: bone_id,
            name: "root".into(),
            parent_id: None,
            length: 0.,
            surface_anchor: None,
            motion_space: None,
            inherit: Default::default(),
            setup: Default::default(),
            ..Default::default()
        },
    )
    .unwrap();
    edit.create_skin(Skin {
        id: skin_id.clone(),
        name: "alt".into(),
        entries: vec![],
    })
    .unwrap();
    edit.set_default_skin(None).unwrap();
    edit.set_setup_skins(vec![skin_id]).unwrap();
    let clip_id = "44444444-4444-4444-8444-444444444444".to_owned();
    let event_id = "55555555-5555-4555-8555-555555555555".to_owned();
    edit.create_motion(MotionClipView {
        id: clip_id.clone(),
        name: "idle".into(),
        duration: 1.,
        fps: 30.,
        looping: false,
        restricted_beziers: true,
        fade_in: None,
        fade_out: None,
        execution_order: Vec::new(),
        track_order: Vec::new(),
        tracks: Default::default(),
        events: vec![MotionEvent {
            id: event_id.clone(),
            time: 0.25,
            value: "ping".into(),
            extensions: Default::default(),
            skeletal: Some(SkeletalEventPayload {
                int: 0,
                float: 0.,
                string: String::new(),
                audio: None,
                volume: None,
                balance: None,
                legacy_direct_only: true,
                legacy_order: None,
            }),
        }]
        .into(),
        extensions: Default::default(),
        meta_extensions: Default::default(),
        opaque_source_ids: None,
        opaque_source_content_hash: None,
        skeletal: None,
    })
    .unwrap();
    let doc = edit.freeze().unwrap().state;
    assert!(zipzi_spine::export::inspection_workspace(&doc) > base_ws);
    let issues = zipzi_spine::export::plan(&doc).unwrap_err();
    let source = QuerySource::Published(Version {
        session: SessionKey::new(),
        generation: 1,
        revision: 1,
    });
    let report = zipzi_spine::export::report(&doc, source, &issues);
    let stages: Vec<_> = report.issues.iter().map(|i| i.stage.as_str()).collect();
    let rank = |s: &str| match s {
        "scene" => 0,
        "resources" => 1,
        "mesh_layout" => 2,
        "slot_skin" => 3,
        "animation" => 4,
        _ => 5,
    };
    assert!(
        stages.windows(2).all(|w| rank(w[0]) <= rank(w[1])),
        "{stages:?}"
    );
    let legacy_event = report
        .issues
        .iter()
        .find(|i| i.code == "SPINE_LEGACY_EVENT")
        .unwrap();
    assert_eq!(legacy_event.object_kind.as_deref(), Some("motion_event"));
    assert_eq!(legacy_event.object_name.as_deref(), Some("ping"));
    assert_eq!(legacy_event.clip_id.as_deref(), Some(clip_id.as_str()));
    let setup_skins = report
        .issues
        .iter()
        .find(|i| i.code == "SPINE_SETUP_SKINS")
        .unwrap();
    assert_eq!(setup_skins.object_kind.as_deref(), Some("document"));
}

#[test]
fn post_skin_bone_requires_explicit_bake_and_preserves_the_second_transform() {
    use zipzi_spine::{import_animation_with_options, ResolvedRegion};
    let (mut base, doc) = weighted_elbow(true);
    let mut preview = zipzi_animation::MotionPreview::new(&doc);
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(&doc.motion_order()[0], 0.).unwrap();
    let mesh_id = &doc.mesh_order()[0];
    let parent = doc.rig().unwrap().bones[1].id.clone();
    let mut mesh = doc.mesh(mesh_id).unwrap().clone();
    mesh.parent_id = Some(zipzi_core::SpaceParentId::Bone(parent.clone()));
    std::sync::Arc::make_mut(mesh.skinning.as_mut().unwrap()).reference =
        Some([8., 0., 1., 0., 0., 1.]);
    let mut edit = doc.builder();
    let mut order = doc.hierarchy_order().clone();
    order.mesh_bone_owners.remove(mesh_id);
    edit.set_hierarchy_order(order).unwrap();
    edit.replace_mesh(mesh).unwrap();
    let doc = edit.freeze().unwrap().state;
    let issues = zipzi_spine::export::plan(&doc).unwrap_err();
    assert!(
        issues.iter().any(|i| i.code == "SPINE_POST_SKIN_BONE"
            && i.object_id == *mesh_id
            && i.message.contains(&parent)),
        "{issues:?}"
    );
    let export = zipzi_spine::export::plan_with_baking(&doc, true, || true, || Ok(()))
        .unwrap()
        .unwrap();
    let data: serde_json::Value = serde_json::from_str(&export.skeleton).unwrap();
    let slot = &data["slots"][0];
    let image = &data["skins"][0]["attachments"][slot["name"].as_str().unwrap()]
        [slot["attachment"].as_str().unwrap()]["path"];
    let regions = [(
        image.as_str().unwrap().to_owned(),
        ResolvedRegion::whole_image(doc.asset_order()[0].clone()),
    )]
    .into();
    let clips = import_animation_with_options(
        &mut base,
        PART.into(),
        export.skeleton.as_bytes(),
        &regions,
        false,
    )
    .unwrap();
    let read = base.freeze().unwrap().state;
    // Final-pose baking samples native playback (activation at the first update).
    // Independently pose the unparented weighted mesh, then apply the arm's
    // transform from its neutral bind plane to every already-skinned vertex.
    let mut pose = zipzi_core::evaluation::EvaluatedRigPose::default();
    for tick in 0..=30 {
        let time = tick as f32 / 30.;
        preview.advance_to_with_progress(time, |_, _| true).unwrap();
        let source = preview.evaluate_observation(Some(&mut pose), None).unwrap();
        let frame = elbow_frame(&read, &clips["bend"], Some(time));
        let positions = &frame.drawables[0].positions;
        assert_eq!(positions.len(), 3);
        for (p, q) in positions.iter().zip(&source.drawables[0].positions) {
            let [x, y] = pose.worlds[1].point([f64::from(q.x) - 8., f64::from(q.y)]);
            assert!(
                (f64::from(p.x) - x).abs() < 1e-5 && (f64::from(p.y) - y).abs() < 1e-5,
                "{time}: {p:?} vs {x} {y}"
            );
        }
    }
}

#[test]
fn preflight_identifies_each_non_spine_bone_track_before_encoding() {
    use zipzi_core::skeleton::{BoneChannel, Channel};
    let (_, doc) = weighted_elbow(true);
    let mut clip = doc.motion(&doc.motion_order()[0]).unwrap().clone();
    let id = clip.id.clone();
    let tracks =
        &mut std::sync::Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels).scalars;
    let mut expected = Vec::new();
    for channel in [BoneChannel::MultiplyRed, BoneChannel::Opacity] {
        let mut t = tracks[0].clone();
        t.id = uuid::Uuid::new_v4().to_string();
        t.initial_key_id = uuid::Uuid::new_v4().to_string();
        t.channel = Channel::Bone(channel);
        t.curve.initial.value = 1.;
        t.curve.segments = Default::default();
        expected.push((t.id.clone(), t.target.clone(), channel.port()));
        tracks.push(t);
    }
    let mut edit = doc.builder();
    edit.replace_motion(clip).unwrap();
    let doc = edit.freeze().unwrap().state;
    let issues = zipzi_spine::export::plan(&doc).unwrap_err();
    assert_eq!(issues.len(), expected.len(), "{issues:?}");
    for (track, target, field) in expected {
        assert!(
            issues.iter().any(|i| i.code == "SPINE_BONE_CHANNEL"
                && i.object_id == track
                && i.stage == "animation"
                && i.clip_id.as_ref() == Some(&id)
                && i.message.contains(&target)
                && i.message.contains(field)),
            "{issues:?}"
        );
    }
}

#[test]
fn motion_space_blocks_strict_export_and_preserves_skin_on_reparent() {
    let (_, doc) = weighted_elbow(false);
    let mut edit = doc.builder();
    let mut arm = doc.rig().unwrap().bones[1].clone();
    let id = arm.id.clone();
    arm.motion_space = Some(
        zipzi_core::skeleton::MotionSpace {
            neutral: [10., 0., 1., 0., 0., 1.],
        }
        .into(),
    );
    edit.replace_bone(arm, None).unwrap();
    let mut other = doc.rig().unwrap().bones[0].clone();
    other.id = "00000000-0000-4000-8000-000000000099".into();
    other.name = "other".into();
    other.setup.x = 20.;
    edit.create_bone(Some(PART.into()), other.clone()).unwrap();
    let doc = edit.freeze().unwrap().state;
    let issues = zipzi_spine::export::plan(&doc).unwrap_err();
    assert!(issues
        .iter()
        .any(|i| i.code == "SPINE_MOTION_SPACE" && i.object_id == id));
    let sample = |d: &DocumentState| {
        let mut frame = zipzi_core::DrawableFrame::default();
        zipzi_core::evaluation::evaluate_frame(d, &Default::default(), &mut frame)
            .into_result()
            .unwrap();
        frame.drawables[0].positions.clone()
    };
    let before = sample(&doc);
    assert_eq!(before[0].x, 18.5);
    let mut edit = doc.builder();
    edit.reparent_bone(
        &id,
        zipzi_core::SpaceParentId::bone(other.id),
        Default::default(),
    )
    .unwrap();
    let after = edit.freeze().unwrap().state;
    assert_eq!(sample(&after), before);
    let neutral_x =
        |d: &DocumentState| d.bone(&id).unwrap().motion_space.as_ref().unwrap().neutral[0];
    assert_eq!(neutral_x(&after), 30.);
    assert_eq!(neutral_x(&doc), 10.);
    assert_eq!(sample(&doc), before);
}

#[test]
fn preflight_follows_animated_warp_parents_and_surface_anchors_without_meshes() {
    use zipzi_core::{
        BindingAxis, BindingAxisEditing, Parameter, SceneBinding, SceneTrack, ShapeSamples,
        WarpShape,
    };
    let param = uuid::Uuid::new_v4().to_string();
    let binding = uuid::Uuid::new_v4().to_string();
    let doc = with_rig(r#"{"skeleton":{"spine":"4.3.26"},"bones":[{"name":"root"}]}"#);
    let mut edit = doc.builder();
    let mut root = doc.rig().unwrap().bones[0].clone();
    let id = root.id.clone();
    let surface = "00000000-0000-4000-8000-000000000098";
    edit.create_transform(zipzi_core::Transform {
        id: surface.into(),
        runtime_id: "surface".into(),
        warp: zipzi_core::WarpTransform {
            rows: 1,
            columns: 1,
            quad: true,
            points: [[0., 0.], [1., 0.], [0., 1.], [1., 1.]]
                .map(|[x, y]| zipzi_core::Vec2::new(x, y))
                .to_vec(),
            bezier: None,
        },
        ..Default::default()
    })
    .unwrap();
    edit.create_parameter(Parameter {
        id: param.clone(),
        runtime_id: "Move".into(),
        minimum: 0.,
        maximum: 1.,
        ..Default::default()
    })
    .unwrap();
    let points = |x: f32| WarpShape {
        positions: [[x, 0.], [x + 1., 0.], [x, 1.], [x + 1., 1.]]
            .map(|[x, y]| zipzi_core::Vec2::new(x, y))
            .to_vec(),
        bezier: None,
    };
    edit.create_scene_binding(SceneBinding {
        id: binding.clone(),
        axes: vec![BindingAxis::new(param, vec![0., 1.])],
        track: SceneTrack::Properties(ShapeSamples::warp(
            surface.into(),
            1,
            1,
            [0., 1.].map(|x| (points(x), Default::default())),
        )),
    })
    .unwrap();
    let base = edit.freeze().unwrap().state;
    for anchor in [true, false] {
        let mut edit = base.builder();
        let reason = if anchor {
            root.surface_anchor = Some(
                zipzi_core::skeleton::SurfaceAnchor {
                    source: zipzi_core::SpaceParentId::Warp(surface.into()),
                    point: [0.; 2],
                    orient: false,
                }
                .into(),
            );
            edit.replace_bone(root.clone(), None).unwrap();
            "SPINE_SURFACE_ANCHOR"
        } else {
            edit.reparent_bone(
                &id,
                Some(zipzi_core::SpaceParentId::Warp(surface.into())),
                Default::default(),
            )
            .unwrap();
            "SPINE_BONE_WARP_PARENT"
        };
        let doc = edit.freeze().unwrap().state;
        let issues = zipzi_spine::export::plan(&doc).unwrap_err();
        assert!(issues
            .iter()
            .any(|i| i.code == "SPINE_PARAMETER_BINDING" && i.object_id == binding));
        assert!(issues.iter().any(|i| i.code == reason && i.object_id == id));
        zipzi_spine::export::plan_with_baking(&doc, true, || true, || Ok(()))
            .unwrap()
            .unwrap();
    }
}

#[test]
fn continuous_deform_requires_baking_and_roundtrips_at_frame_and_subframe_times() {
    use std::sync::Arc;
    use zipzi_core::document::{MotionCurve, MotionPoint};
    use zipzi_core::state::{AssetContent, AssetRecord, ResourceKey};
    use zipzi_spine::{export, import_animation, ResolvedRegion};
    let asset = "00000000-0000-4000-8000-000000000003";
    let source = serde_json::json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"root"}],
        "slots":[{"name":"source","bone":"root","attachment":"s"}],
        "skins":[{"name":"default","attachments":{"source":{"s":{
            "type":"mesh","path":"tile","uvs":[0,0,1,0,0,1],"triangles":[0,1,2],"vertices":[0,0,1,0,0,1]
        }}}}],
        "animations":{"move":{"attachments":{"default":{"source":{"s":{
             "deform":[{"curve":[0.3,0,0.7,1]},{"time":1,"vertices":[100,0]}]
        }}}}}}
    });
    let mut base = document().builder();
    base.create_asset(AssetRecord {
        id: asset.into(),
        name: "tile".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 16,
            height: 16,
        },
    })
    .unwrap();
    let mut b = base.clone();
    let regions = std::collections::HashMap::from([(
        "tile".to_string(),
        ResolvedRegion::whole_image(asset.into()),
    )]);
    import_animation(&mut b, PART.into(), source.to_string(), &regions).unwrap();
    let doc = b.freeze().unwrap().state;
    let mut clip = doc.skeletal_motion_by_name("move").unwrap().clone();
    clip.fps = 24.;
    let t = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels)
        .source_deforms
        .values_mut()
        .next()
        .unwrap();
    let id = t.id.clone();
    let progress = t.keys[0].interpolation.as_mut().unwrap();
    Arc::make_mut(&mut progress.segments)[0].curve = MotionCurve::Bezier {
        control1: MotionPoint {
            time: 1. / 3.,
            value: 0.,
        },
        control2: MotionPoint {
            time: 2. / 3.,
            value: 1.,
        },
        preset: None,
    };
    let mut b = doc.builder();
    b.replace_motion(clip).unwrap();
    let doc = b.freeze().unwrap().state;
    let issues = export::plan(&doc).err().unwrap();
    assert!(
        issues
            .iter()
            .any(|e| e.object_id == id && e.message.contains("0..1") && e.message.contains("move")),
        "{issues:?}"
    );
    assert!(export::build(&doc).err().unwrap().message.contains("0..1"));
    let res = export::plan_with_baking(&doc, true, || true, || Ok(()))
        .unwrap()
        .unwrap();
    let pages = res
        .images
        .keys()
        .map(|p| {
            (
                std::path::Path::new(p)
                    .file_stem()
                    .unwrap()
                    .to_str()
                    .unwrap()
                    .to_string(),
                ResolvedRegion::whole_image(asset.into()),
            )
        })
        .collect();
    import_animation(&mut base, PART.into(), res.skeleton.as_bytes(), &pages).unwrap();
    let roundtrip = base.freeze().unwrap().state;
    let ch = &roundtrip
        .skeletal_motion_by_name("move")
        .unwrap()
        .skeletal
        .as_ref()
        .unwrap()
        .channels;
    let keys = &ch.source_deforms.values().next().unwrap().keys;
    for tick in 0..=96 {
        let time = tick as f32 / 96.;
        let actual = zipzi_animation::skeletal::sample_packed_deform(keys, time, 3)
            .unwrap()
            .unwrap()[0];
        let expected = 100. * time * time * (3. - 2. * time);
        let tolerance = if tick % 4 == 0 { 1e-4 } else { 0.011 };
        assert!(
            (actual - expected).abs() < tolerance,
            "{tick}: {actual} vs {expected}"
        );
    }
}

#[test]
fn bone_preroll_ending_at_zero_preserves_playable_keys() {
    use serde_json::json;
    let load = |keys: serde_json::Value| {
        let mut draft = document().builder();
        let source = json!({
            "skeleton":{"spine":"4.1.23"}, "bones":[{"name":"root"}],
            "animations":{"move":{"bones":{"root":{"scale":keys}}}}
        });
        zipzi_spine::import_animation(
            &mut draft,
            PART.into(),
            source.to_string(),
            &Default::default(),
        )
    };
    let keys = json!([{"time":-1.0,"x":0.25},{"x":1.5},{"time":1.0,"x":2.0}]);
    let clips = load(keys).unwrap();
    let reference = load(json!([{"x":1.5},{"time":1.0,"x":2.0}])).unwrap();
    for t in [0., 0.5, 1.] {
        assert_eq!(
            clips["move"].sample(t).unwrap().locals,
            reference["move"].sample(t).unwrap().locals
        );
    }
    assert!(load(json!([{"time":-1.0},{"time":0.5}])).is_err());
    assert!(load(json!([{"time":-1.0},{"time":-2.0},{}])).is_err());
}
