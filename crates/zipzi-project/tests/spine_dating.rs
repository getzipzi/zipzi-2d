use std::{fs, path::PathBuf};

use serde::Deserialize;
use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::{DrawableFrame, FrameEvaluator};
use zipzi_project::ProjectImporter;

#[derive(Deserialize)]
struct Sample {
    file: String,
    sha256: String,
    #[serde(flatten)]
    expected: Expected,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Expected {
    Clips(usize),
    Unsupported(String),
}

#[test]
#[ignore = "requires the local Brown Dust 2 spine_dating export"]
fn dating_exports_import_and_evaluate() {
    let root = std::env::var_os("ZIPZI_SPINE_DATING_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::home_dir()
                .unwrap()
                .join("Downloads/browndust2-art/spine_dating")
        });
    let samples: Vec<Sample> = serde_json::from_str(include_str!(
        "../../../fixtures/spine_compat/browndust2_dating.json"
    ))
    .unwrap();
    let mut imported = 0;
    let mut unsupported = 0;
    let mut clips = 0;
    for sample in samples {
        let path = root.join(&sample.file);
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        assert_eq!(
            zipzi_project::content_sha256(&bytes),
            sample.sha256,
            "{}",
            sample.file
        );
        let result = ProjectImporter::default().import_spine(&path);
        let expected_clips = match sample.expected {
            Expected::Clips(count) => count,
            Expected::Unsupported(reason) => {
                let error = result.expect_err(&sample.file);
                assert_eq!(error.code, "UNSUPPORTED_SPINE_FEATURE", "{}", sample.file);
                assert_eq!(error.message, reason, "{}", sample.file);
                unsupported += 1;
                continue;
            }
        };
        let document = result.expect(&sample.file).document;
        let rig = document.rig().unwrap();
        assert_eq!(rig.clips.len(), expected_clips, "{}", sample.file);
        let mut has_geometry = false;
        let mut evaluator = FrameEvaluator::default();
        let mut frame = DrawableFrame::default();
        for name in rig.clips.keys() {
            let clip = SkeletalClip::bind(&document, name).unwrap();
            for time in [0., clip.duration() * 0.5] {
                clip.evaluate(time, None, &Default::default(), &mut evaluator, &mut frame)
                    .unwrap_or_else(|e| panic!("{} {name} @ {time}: {e:?}", sample.file));
                has_geometry |= frame
                    .drawables
                    .iter()
                    .any(|d| d.visible && !d.indices.is_empty());
                assert!(
                    frame
                        .drawables
                        .iter()
                        .flat_map(|d| &d.positions)
                        .all(|p| p.x.is_finite() && p.y.is_finite()),
                    "{} {name} @ {time}",
                    sample.file
                );
            }
            clips += 1;
        }
        assert!(
            has_geometry,
            "{}: no visible geometry in any sampled frame",
            sample.file
        );
        imported += 1;
        eprintln!("{}: {} clips", sample.file, rig.clips.len());
    }
    eprintln!("{imported} imported, {unsupported} unsupported, {clips} clips evaluated");
}
