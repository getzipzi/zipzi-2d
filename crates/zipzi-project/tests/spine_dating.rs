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
fn non_black_tint_reports_the_authored_slot_or_track() {
    for extension in ["json", "skel"] {
        for (name, message) in [
            ("setup-dark", "slots[0]: non-black dark tint on slot BG2"),
            (
                "animated-dark",
                "animations.tint.slots.sprite.rgba2: non-black dark tint",
            ),
        ] {
            let err = import(name, extension).unwrap_err();
            assert_eq!(err.code, "UNSUPPORTED_SPINE_FEATURE", "{name}.{extension}");
            assert_eq!(err.message, message, "{name}.{extension}");
        }
    }
}
