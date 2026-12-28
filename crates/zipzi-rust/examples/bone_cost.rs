//! Cold preview and hot FK, Spine and weighted Warp costs on fixed inputs.
//! cargo run --locked --release -p zipzi-rust --features authoring --example bone_cost
//! Timings exclude file I/O and scene construction. For synthetic scenes, add
//! synthetic_document_bytes, input_pose_bytes and warm_bytes for the total live
//! heap after warm-up. hot_requested_bytes_600 measures allocation traffic.
#[path = "support/allocations.rs"]
mod allocations;
use allocations::{BYTES, CALLS, PEAK, RESIDENT};
use std::{fs, path::Path, sync::atomic::Ordering::Relaxed, time::Instant};
use zipzi_core::{
    skeleton::*,
    state::{DocumentState, OwnedDocument},
    DrawableFrame, FrameEvaluator, Part, Transform, Vec2, WarpSkinning, WarpTransform,
};

fn id(i: usize) -> String {
    format!("00000000-0000-4000-8000-{i:012x}")
}

fn chain(weighted: bool) -> DocumentState {
    let mut doc = OwnedDocument {
        id: id(1),
        parts: vec![Part {
            id: id(2),
            runtime_id: "rig".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    for i in 0..128 {
        doc.skeletal.bones.push(BoneRecord {
            part_id: Some(id(2).into()),
            bone: Bone {
                id: id(10 + i),
                name: format!("b{i}"),
                parent_id: ((i != 0).then(|| id(9 + i))).map(zipzi_core::SpaceParentId::Bone),
                length: 1.,
                inherit: Inherit::Normal,
                surface_anchor: None,
                motion_space: None,
                setup: BoneLocal {
                    x: 1.,
                    ..Default::default()
                },
                ..Default::default()
            },
            display: None,
            skin_required: false,
        });
    }
    if weighted {
        let points: Vec<_> = (0..33 * 33)
            .map(|i| Vec2::new((i % 33) as f32, (i / 33) as f32))
            .collect();
        let vertices = points
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let bone = i % 128;
                MeshSkinVertex {
                    vertex_id: (i + 1) as _,
                    influences: vec![MeshSkinInfluence {
                        id: 1,
                        bind: BoneInfluence {
                            bone_id: id(10 + bone),
                            local: Vec2::new(p.x - (bone + 1) as f32, p.y),
                            weight: 1.,
                        },
                    }],
                }
            })
            .collect::<Vec<_>>();
        doc.transforms.push(Transform {
            id: id(3),
            runtime_id: "lattice".into(),
            part_id: Some(id(2).into()),
            warp: WarpTransform {
                rows: 32,
                columns: 32,
                quad: true,
                points: points.clone(),
                bezier: None,
            },
            warp_skinning: Some(
                WarpSkinning {
                    columns: 32,
                    rows: 32,
                    setup: points,
                    binding: MeshSkinning {
                        reference: None,
                        vertices: vertices.into(),
                    },
                }
                .into(),
            ),
            ..Default::default()
        });
    }
    DocumentState::from_owned(doc).unwrap()
}

fn report_chain(name: &str, weighted: bool) {
    let before = RESIDENT.load(Relaxed);
    let doc = chain(weighted);
    let doc_bytes = RESIDENT.load(Relaxed) - before;
    report(name, &doc, Some(doc_bytes));
}

fn report(name: &str, d: &DocumentState, doc_bytes: Option<usize>) {
    let mut locals = d
        .bone_order()
        .iter()
        .map(|id| d.bone(id).unwrap().setup)
        .collect::<Vec<_>>();
    let input_bytes = locals.capacity() * std::mem::size_of::<BoneLocal>();
    let mut evaluator = FrameEvaluator::default();
    let mut frame = DrawableFrame::default();
    let mut capture = zipzi_core::evaluation::EvaluatedRigPose::default();
    let mut run = |i: usize| {
        locals[0].rotation = (i % 90) as f32;
        evaluator
            .evaluate_rig_with_pose(
                d,
                &Default::default(),
                RigPoseInput {
                    locals: Some(&locals),
                    ..Default::default()
                },
                &mut frame,
                &mut capture,
            )
            .into_result()
            .unwrap();
        std::hint::black_box((&frame, &capture));
    };
    let start = RESIDENT.load(Relaxed);
    PEAK.store(start, Relaxed);
    let clock = Instant::now();
    run(0);
    let cold = clock.elapsed().as_micros();
    let peak = PEAK.load(Relaxed) - start;
    let resident = RESIDENT.load(Relaxed) - start;
    for i in 1..=30 {
        run(i);
    }
    let mut times = [0; 600];
    // Both frame buffers have now been populated. Count the bytes requested by
    // subsequent captures separately from the memory still held after a frame.
    let warm = RESIDENT.load(Relaxed) - start;
    let before = BYTES.load(Relaxed);
    CALLS.store(0, Relaxed);
    for (i, t) in times.iter_mut().enumerate() {
        let clock = Instant::now();
        run(i + 31);
        *t = clock.elapsed().as_nanos();
    }
    let allocations = CALLS.load(Relaxed);
    let requested = BYTES.load(Relaxed) - before;
    let final_bytes = RESIDENT.load(Relaxed) - start;
    times.sort_unstable();
    // The imported model owns other resources. Only the synthetic chains
    // have an isolated document allocation boundary.
    let doc_bytes = doc_bytes.map(|n| n.to_string()).unwrap_or_default();
    println!(
        "{name},{cold},{peak},{resident},{},{},{allocations},{warm},{final_bytes},{requested},{doc_bytes},{input_bytes}",
        times[300], times[569]
    );
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let scratch = tempfile::tempdir()?;
    let path = scratch.path().join("model.json");
    fs::copy(root.join("playback/weighted.json"), &path)?;
    fs::copy(
        root.join("spine_compat/dating/dating.atlas"),
        path.with_extension("atlas"),
    )?;
    fs::copy(
        root.join("spine_compat/dating/tile.png"),
        scratch.path().join("tile.png"),
    )?;
    let spine = zipzi_rust::Model::import_spine(&path)?;
    println!("scene,cold_us,peak_bytes,retained_bytes,p50_ns,p95_ns,hot_allocations_600,warm_bytes,final_bytes,hot_requested_bytes_600,synthetic_document_bytes,input_pose_bytes");
    report_chain("fk128", false);
    report("weighted_spine", spine.document(), None);
    report_chain("warp33x33", true);
    Ok(())
}
