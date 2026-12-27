use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use zipzi_core::{
    skeleton::{BoneLocal, RigPoseInput, SlotSelection},
    state::{
        AssetContent, AssetRecord, DocumentBuilder, DocumentState, OwnedDocument, ResourceKey,
    },
    DrawableFrame, FrameEvaluator, Part, Vec2,
};
use zipzi_spine::{import_mesh_setup, ResolvedRegion};

const PART: &str = "00000000-0000-4000-8000-000000000002";
const ASSET: &str = "00000000-0000-4000-8000-000000000003";

fn builder() -> DocumentBuilder {
    let mut edit = DocumentState::from_owned(OwnedDocument {
        id: "00000000-0000-4000-8000-000000000001".into(),
        parts: vec![Part {
            id: PART.into(),
            runtime_id: "actor".into(),
            ..Default::default()
        }],
        ..Default::default()
    })
    .unwrap()
    .builder();
    edit.create_asset(AssetRecord {
        id: ASSET.into(),
        name: "page".into(),
        content: AssetContent::Image {
            resource: ResourceKey::new(),
            width: 128,
            height: 128,
        },
    })
    .unwrap();
    edit
}

fn micro(vertices: Value) -> Value {
    json!({
        "skeleton":{"spine":"4.3.26"},
        "bones":[{"name":"slot","x":10},{"name":"a","parent":"slot","x":3},{"name":"b","parent":"slot","y":2},
                 {"name":"c","parent":"slot","x":-4},{"name":"d","parent":"slot","x":8}],
        "slots":[{"name":"test","bone":"slot","attachment":"test"}],
        "skins":[{"name":"default","attachments":{"test":{"test":{"type":"mesh","vertices":vertices,
            "triangles":[2,0,1],"uvs":[0.25,0.25,0.75,0.75,0.5,0.5]}}}}]
    })
}
#[test]
fn five_binds_keep_their_points_original_mass_and_vertex_ids() {
    let source = micro(json!([
        5, 0, 1, 0, 0.1, 1, 2, 0, 0.2, 2, 0, 3, 0.3, 3, 0, 0, 0.1, 4, 1, 0, 0.2, 1, 0, 0, 1, 1, 1,
        1, 1, 1, 1
    ]));
    let region = ResolvedRegion {
        repeat: false,
        asset_id: ASSET.into(),
        trim_bounds: [0.25, 0.25, 0.75, 0.75],
        uvs: [
            Vec2::new(0.8, 0.8),
            Vec2::new(0.8, 0.4),
            Vec2::new(0.4, 0.4),
            Vec2::new(0.4, 0.8),
        ],
    };
    let regions = HashMap::from([("test".into(), region)]);
    let mut edit = builder();
    import_mesh_setup(&mut edit, PART.into(), &source.to_string(), &regions).unwrap();
    // Bindings keep their vertex IDs when their authoring order changes.
    let mut mesh = edit
        .mesh(
            edit.rig()
                .unwrap()
                .members()
                .next()
                .unwrap()
                .mesh_id()
                .unwrap(),
        )
        .unwrap()
        .clone();
    std::sync::Arc::make_mut(mesh.skinning.as_mut().unwrap())
        .vertices
        .reverse();
    edit.replace_mesh(mesh).unwrap();
    let doc = edit.freeze().unwrap().state;
    let mut frame = DrawableFrame::default();
    let mut evaluator = FrameEvaluator::default();
    assert!(evaluator
        .evaluate(&doc, &Default::default(), &mut frame)
        .is_ok());
    let d = &frame.drawables[0];
    assert_eq!(&*d.indices, &[2, 0, 1]);
    assert!((d.uvs[0].x - 0.4).abs() < 1e-6 && (d.uvs[0].y - 0.8).abs() < 1e-6);
    assert!((d.positions[0].x - 11.5).abs() < 1e-5 && (d.positions[0].y - 1.5).abs() < 1e-5);
    assert_eq!(d.positions, doc.mesh(&d.id).unwrap().base_positions);
    let mut locals = doc
        .prepared_rig()
        .unwrap()
        .unwrap()
        .bone_tree()
        .setup()
        .to_vec();
    locals[4].x += 10.;
    assert!(evaluator
        .evaluate_rig(
            &doc,
            &Default::default(),
            RigPoseInput {
                locals: Some(&locals),
                ..Default::default()
            },
            &mut frame
        )
        .is_ok());
    assert!((frame.drawables[0].positions[0].x - 13.5).abs() < 1e-5);
    let mut mesh = doc.mesh(&frame.drawables[0].id).unwrap().clone();
    std::sync::Arc::make_mut(mesh.skinning.as_mut().unwrap()).vertices[0].vertex_id = 999;
    let mut edit = doc.builder();
    edit.replace_mesh(mesh).unwrap();
    assert_eq!(edit.freeze().unwrap_err().code, "INVALID_SKINNING");
}

#[test]
fn malformed_packed_vertices_and_triangles_leave_draft_untouched() {
    let regions = HashMap::from([("test".into(), ResolvedRegion::whole_image(ASSET.into()))]);
    let single = [1., 0., 1., 2., 1.];
    let valid = single.repeat(3);
    let mut cases = Vec::new();
    for (i, x) in [
        (0, 1.5),
        (0, 0.),
        (0, 1000000.),
        (1, 0.5),
        (1, 5.),
        (4, -0.3),
    ] {
        let mut raw = valid.clone();
        raw[i] = x;
        cases.push(micro(json!(raw)));
    }
    cases.push(micro(json!(&valid[..14])));
    let mut trailing = valid.clone();
    trailing.push(1.);
    cases.push(micro(json!(trailing)));
    let mut triangles = micro(json!(valid));
    triangles["skins"][0]["attachments"]["test"]["test"]["triangles"] = json!([0, 1, 3]);
    cases.push(triangles);
    let mut edit = builder();
    for source in cases {
        assert!(import_mesh_setup(&mut edit, PART.into(), &source.to_string(), &regions).is_err());
        assert!(edit.rig().is_none() && edit.mesh_order().is_empty());
    }
}

#[derive(Deserialize)]
struct Reference {
    regions: HashMap<String, Region>,
    frames: Vec<Frame>,
}
#[derive(Deserialize)]
struct Region {
    trim: [f32; 4],
    uv: [[f32; 2]; 4],
}
#[derive(Deserialize)]
struct Frame {
    label: String,
    locals: Vec<[f32; 7]>,
    batches: Vec<Vec<ReferenceMesh>>,
}
#[derive(Deserialize)]
struct ReferenceMesh {
    slot: String,
    placeholder: String,
    weighted: bool,
    xy: Vec<f64>,
    uv: Vec<f64>,
    indices: Vec<u32>,
}

fn parity(case: &str, expected_weighted: usize, expected_vertices: usize) {
    use std::{fs, path::Path, process::Command};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let samples = root.join("models/local/spine-evaluation");
    let manifest: Value =
        serde_json::from_slice(&fs::read(samples.join("manifest.json")).unwrap()).unwrap();
    let row = manifest["samples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == case)
        .unwrap();
    let dir = samples.join(case);
    let mut source: Value =
        serde_json::from_slice(&fs::read(dir.join(row["converted"].as_str().unwrap())).unwrap())
            .unwrap();
    if case == "character" {
        // Isolate FK and skinning from the ordered constraints and deform animation.
        source.as_object_mut().unwrap().remove("constraints");
        for animation in source["animations"].as_object_mut().unwrap().values_mut() {
            animation
                .as_object_mut()
                .unwrap()
                .retain(|key, _| key == "bones");
        }
    }
    let temp = tempfile::tempdir().unwrap();
    let input = temp.path().join("skeleton.json");
    let source = source.to_string();
    fs::write(&input, &source).unwrap();
    let status = Command::new("node")
        .current_dir(&root)
        .arg("crates/zipzi-spine/tests/support/spine_skinning_oracle.mjs")
        .arg(&input)
        .arg(dir.join(row["atlas"].as_str().unwrap()))
        .arg(row["clip"].as_str().unwrap())
        .arg(row["times"].to_string())
        .arg(temp.path())
        .status()
        .unwrap();
    assert!(status.success());
    let reference: Reference =
        serde_json::from_slice(&fs::read(temp.path().join("reference.json")).unwrap()).unwrap();
    let regions = reference
        .regions
        .into_iter()
        .map(|(name, r)| {
            (
                name,
                ResolvedRegion {
                    repeat: false,
                    asset_id: ASSET.into(),
                    trim_bounds: r.trim,
                    uvs: r.uv.map(|[x, y]| Vec2::new(x, 1. - y)),
                },
            )
        })
        .collect();
    let mut edit = builder();
    import_mesh_setup(&mut edit, PART.into(), &source, &regions).unwrap();
    let doc = edit.freeze().unwrap().state;
    let rig = doc.rig().unwrap();
    let influence_counts: Vec<_> = rig
        .members()
        .filter_map(|m| doc.mesh(m.mesh_id()?)?.skinning.as_deref())
        .flat_map(|skin| skin.vertices.iter())
        .map(|v| v.influences.len())
        .collect();
    assert_eq!(
        influence_counts.iter().max().copied().unwrap() as u64,
        row["native_features"]["maxInf"].as_u64().unwrap()
    );
    assert_eq!(
        influence_counts.iter().filter(|&&n| n > 4).count() as u64,
        row["native_features"]["over4"].as_u64().unwrap()
    );
    let mut evaluator = FrameEvaluator::default();
    let mut frame = DrawableFrame::default();
    let frame_count = reference.frames.len();
    assert_eq!(frame_count, row["times"].as_array().unwrap().len() + 1);
    let mut max_error = 0.0;
    let mut worst = String::new();
    for pose in reference.frames {
        let locals: Vec<_> = pose
            .locals
            .into_iter()
            .map(
                |[x, y, rotation, scale_x, scale_y, shear_x, shear_y]| BoneLocal {
                    x: x.into(),
                    y: y.into(),
                    rotation,
                    scale_x,
                    scale_y,
                    shear_x,
                    shear_y,
                    ..Default::default()
                },
            )
            .collect();
        let mut weighted_count = 0;
        let mut vertex_count = 0;
        for batch in pose.batches {
            let mut selections = Vec::new();
            let mut targets = Vec::new();
            for m in &batch {
                let slot = rig.slots.iter().find(|s| s.name == m.slot).unwrap();
                let key = slot
                    .placeholders
                    .iter()
                    .find(|p| p.name == m.placeholder)
                    .unwrap();
                let skin = &rig.skins[0];
                let entry = skin
                    .entries
                    .iter()
                    .find(|e| e.slot_id == slot.id && e.placeholder_id == key.id)
                    .unwrap();
                let mesh = doc.mesh(&entry.target_id).unwrap();
                assert!(slot
                    .members
                    .iter()
                    .any(|m| m.mesh_id() == Some(mesh.id.as_str())));
                assert_eq!(mesh.skinning.is_some(), m.weighted);
                selections.push(SlotSelection {
                    slot_id: &slot.id,
                    placeholder_id: Some(&key.id),
                });
                targets.push(&mesh.id);
            }
            let status = evaluator.evaluate_rig(
                &doc,
                &Default::default(),
                RigPoseInput {
                    locals: (pose.label != "setup").then_some(locals.as_slice()),
                    slots: &selections,
                    ..Default::default()
                },
                &mut frame,
            );
            assert!(status.is_ok(), "{status:?}");
            for (m, target) in batch.iter().zip(targets) {
                let d = frame.drawables.iter().find(|d| &d.id == target).unwrap();
                assert_eq!(&*d.indices, m.indices.as_slice());
                assert_eq!(d.positions.len() * 2, m.xy.len());
                assert_eq!(d.uvs.len() * 2, m.uv.len());
                weighted_count += usize::from(m.weighted);
                if m.weighted {
                    vertex_count += d.positions.len();
                }
                for (i, (p, uv)) in d.positions.iter().zip(d.uvs.iter()).enumerate() {
                    let x = m.xy[2 * i];
                    let y = m.xy[2 * i + 1];
                    let dx = (f64::from(p.x) - x).abs();
                    let dy = (f64::from(p.y) - y).abs();
                    let error = dx.hypot(dy);
                    if m.weighted && error > max_error {
                        max_error = error;
                        worst = format!("{} {}/{} vertex {}", pose.label, m.slot, m.placeholder, i);
                    }
                    assert!(
                        dx <= 1e-3 + 1e-6 * x.abs() && dy <= 1e-3 + 1e-6 * y.abs(),
                        "{case} {} {} vertex {i}: {dx}, {dy}",
                        pose.label,
                        m.placeholder
                    );
                    assert!(
                        (f64::from(uv.x) - m.uv[2 * i]).abs() < 2e-6
                            && (1. - f64::from(uv.y) - m.uv[2 * i + 1]).abs() < 2e-6,
                        "UV {} vertex {i}",
                        m.placeholder
                    );
                }
            }
        }
        assert_eq!(
            (weighted_count, vertex_count),
            (expected_weighted, expected_vertices)
        );
    }
    println!("{case}: {frame_count} poses, {expected_weighted} weighted meshes, {expected_vertices} weighted vertices per pose; maximum weighted vertex distance {max_error:.8} at {worst}");
}

#[test]
#[ignore = "requires the screened weights sample, local spine-ts and Node 24+"]
fn local_weights_idle() {
    parity("weights", 1, 15);
}

#[test]
#[ignore = "requires the screened character sample, local spine-ts and Node 24+"]
fn local_character_fk_skinning() {
    parity("character", 133, 3139);
}
