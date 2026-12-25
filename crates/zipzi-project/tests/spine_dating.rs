use std::path::Path;

use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::{DrawableFrame, FrameEvaluator};
use zipzi_project::{ImportedProject, ProjectImporter};

fn import(name: &str, extension: &str) -> Result<ImportedProject, zipzi_core::Status> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating")
        .join(name)
        .with_extension(extension);
    ProjectImporter::default().import_spine(&path)
}

fn import_with_atlas(
    skeleton: &serde_json::Value,
    regions: &[&str],
) -> Result<ImportedProject, zipzi_core::Status> {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("actor.json");
    std::fs::write(&source, skeleton.to_string()).unwrap();
    std::fs::write(
        dir.path().join("tile.png"),
        include_bytes!("../../../fixtures/spine_compat/dating/tile.png"),
    )
    .unwrap();
    let mut atlas = String::from("tile.png\nsize: 2,2\n");
    for region in regions {
        atlas.push_str(&format!("{region}\nbounds: 0,0,2,2\n"));
    }
    std::fs::write(source.with_extension("atlas"), atlas).unwrap();
    ProjectImporter::default().import_spine(&source)
}

fn dark_setup() -> serde_json::Value {
    serde_json::from_str(include_str!(
        "../../../fixtures/spine_compat/dating/setup-dark.json"
    ))
    .unwrap()
}

#[test]
fn light_animation_preserves_setup_dark_without_keying_it() {
    let mut source = dark_setup();
    source["animations"] = serde_json::json!({"fade": {"slots": {"BG2": {"rgba": [
        {"color": "ffffff00"}, {"time": 1, "color": "80ff00ff"}
    ]}}}});
    let actor = import_with_atlas(&source, &["tile"]).unwrap();
    let export = zipzi_spine::export::build(&actor.document).unwrap();
    let json: serde_json::Value = serde_json::from_str(&export.skeleton).unwrap();
    assert_eq!(json["slots"][0]["dark"], "ffffff");
    let slot = &json["animations"]["fade"]["slots"]["BG2"];
    assert_eq!(slot["rgba"][1]["color"], "80ff00ff");
    assert!(slot.get("rgba2").is_none());
}

#[test]
fn atlas_padding_resolves_exact_unique_and_sequence_names() {
    let mut source = dark_setup();
    import_with_atlas(&source, &["tile "]).unwrap();
    let error = import_with_atlas(&source, &["tile ", " tile"])
        .err()
        .unwrap();
    assert!(error.message.contains("ambiguous"), "{error:?}");
    source["skins"][0]["attachments"]["BG2"]["tile"]["path"] = "tile ".into();
    import_with_atlas(&source, &["tile ", " tile"]).unwrap();
    let attachment = &mut source["skins"][0]["attachments"]["BG2"]["tile"];
    attachment["path"] = "tile".into();
    attachment["sequence"] = serde_json::json!({"count": 2});
    import_with_atlas(&source, &[" tile1", "tile2 "]).unwrap();
}

#[test]
fn neutral_tint_signed_length_and_unbound_attachment() {
    for extension in ["json", "skel"] {
        let actor = import("neutral-tint", extension).unwrap();
        let document = &actor.document;
        let rig = document.rig().unwrap();
        assert_eq!(rig.bones[1].length, -122.18);
        assert_eq!(document.asset_order().len(), 1);

        let fade = SkeletalClip::bind(document, "fade").unwrap();
        let swap = SkeletalClip::bind(document, "swap").unwrap();
        let mut evaluator = FrameEvaluator::default();
        let mut frame = DrawableFrame::default();
        for (clip, time, visible, opacity) in [
            (&fade, 0., false, 0.),
            (&fade, 0.083335, true, 0.625),
            (&fade, 0.16667, true, 1.),
            (&swap, 0., true, 1.),
            (&swap, 0.25, false, 0.),
            (&swap, 0.5, true, 1.),
        ] {
            clip.evaluate(time, None, &Default::default(), &mut evaluator, &mut frame)
                .unwrap();
            let [sprite] = frame.drawables.as_slice() else {
                panic!("expected a single drawable in {extension}");
            };
            assert_eq!(sprite.visible, visible, "{extension} @ {time}");
            assert!(
                (sprite.opacity - opacity).abs() < 0.0001,
                "{extension} @ {time}: {}",
                sprite.opacity
            );
            if visible {
                assert_eq!(sprite.indices.len(), 6);
                assert!((sprite.positions[0].x - 81.23).abs() < 0.0001);
            }
        }
    }
}

#[test]
fn non_black_dark_tint_imports_evaluates_and_roundtrips() {
    for extension in ["json", "skel"] {
        let setup = import("setup-dark", extension).unwrap();
        let rig = setup.document.rig().unwrap();
        assert_eq!(rig.slots[0].dark_color, Some([1., 1., 1.]));
        let mut frame = DrawableFrame::default();
        let status = zipzi_core::evaluation::evaluate_frame_including_hidden(
            &setup.document,
            &Default::default(),
            &mut frame,
        );
        assert!(status.is_ok(), "{extension}: {status:?}");
        assert_eq!(frame.drawables[0].dark_color, [1., 1., 1.]);

        let animated = import("animated-dark", extension).unwrap();
        let clip = SkeletalClip::bind(&animated.document, "tint").unwrap();
        let mut evaluator = FrameEvaluator::default();
        for (time, expected) in [
            (0.0, [0x6a as f32 / 255., 0x49 as f32 / 255., 0x49 as f32 / 255.]),
            (0.5, [0x6a as f32 / 255., 0x49 as f32 / 255., 0x49 as f32 / 255.]),
            (1.0, [0., 0., 0.]),
        ] {
            clip.evaluate(time, None, &Default::default(), &mut evaluator, &mut frame)
                .unwrap();
            for (actual, want) in frame.drawables[0].dark_color.iter().zip(expected) {
                assert!(
                    (actual - want).abs() < 1e-4,
                    "{extension} @ {time}: actual={actual} want={want}"
                );
            }
        }

        // Verify Spine export preserves both setup and animated dark tint and re-imports identically.
        let exported_setup = zipzi_spine::export::build(&setup.document).unwrap();
        let parsed_setup: serde_json::Value = serde_json::from_str(&exported_setup.skeleton).unwrap();
        assert_eq!(parsed_setup["slots"][0]["dark"], "ffffff");

        let exported = zipzi_spine::export::build(&animated.document).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&exported.skeleton).unwrap();
        assert_eq!(parsed["slots"][0]["dark"], "000000");
        assert_eq!(
            parsed["animations"]["tint"]["slots"]["sprite"]["rgba2"][0]["dark"],
            "6a4949"
        );
        assert_eq!(
            parsed["animations"]["tint"]["slots"]["sprite"]["rgba2"][1]["dark"],
            "000000"
        );

        let reimported_dir = tempfile::tempdir().unwrap();
        let out = reimported_dir.path().join("exported");
        zipzi_project::TransferSnapshot::new(
            animated.document,
            animated.resources,
            animated.protected_paths,
        )
        .unwrap()
        .publish(zipzi_project::TransferFormat::Spine, &out)
        .unwrap();
        let roundtripped = ProjectImporter::default()
            .import_spine(&out.join("skeleton.json"))
            .unwrap();
        let rt_clip = SkeletalClip::bind(&roundtripped.document, "tint").unwrap();
        rt_clip
            .evaluate(0.0, None, &Default::default(), &mut evaluator, &mut frame)
            .unwrap();
        for (actual, want) in frame.drawables[0]
            .dark_color
            .iter()
            .zip([0x6a as f32 / 255., 0x49 as f32 / 255., 0x49 as f32 / 255.])
        {
            assert!((actual - want).abs() < 1e-4, "roundtrip {extension}: {actual} vs {want}");
        }
    }
}

mod support;

#[test]
fn native_roundtrip_preserves_bone_display_and_region_identity() {
    let actor = import("neutral-tint", "json").unwrap();
    let mut rig = actor.document.rig().unwrap().clone();
    let bone = rig.bones[1].id.clone();
    rig.bone_display.insert(
        bone.clone(),
        zipzi_core::skeleton::BoneDisplay {
            color: Some(0x123456ff),
            icon: "star".into(),
            icon_size: 2.5,
            icon_rotation: -35.,
            hidden: true,
        },
    );
    assert!(matches!(
        rig.slots[0].members[0],
        zipzi_core::skeleton::SlotMember::Mesh { region: true, .. }
    ));
    let state = support::prepare(&actor.document, |builder| {
        builder.replace_bone(
            rig.bone(&bone).unwrap().clone(),
            rig.bone_display.get(&bone).cloned(),
        )
    });
    let bytes = support::native_bytes_with_resources(&state, &actor.resources);
    let reopened = support::load_native(&bytes).unwrap();
    assert_eq!(reopened.rig().unwrap().bone_display, rig.bone_display);
    assert_eq!(reopened.rig().unwrap().slots, rig.slots);
    let mut old = support::project_json(&bytes);
    let record = old["document"]["scene"]["skeletal"]["bones"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|record| record["bone"]["id"] == bone)
        .unwrap();
    let display = record["display"].as_object_mut().unwrap();
    display.remove("icon_size").unwrap();
    display.remove("icon_rotation").unwrap();
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("old.zipzi");
    std::fs::write(&path, support::replace_project_json(&bytes, &old)).unwrap();
    let io = zipzi_project::ProjectIo::new(temp.path(), Default::default());
    let loaded = io.load(&path, || true).unwrap();
    let restored = support::native_bytes_with_resources(&loaded.document, &loaded.resources);
    let reopened = support::load_native(&restored).unwrap();
    let display = &reopened.rig().unwrap().bone_display[&bone];
    assert_eq!((display.icon_size, display.icon_rotation), (1., 0.));
}
