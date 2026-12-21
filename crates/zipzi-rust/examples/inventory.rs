//! Offline per-model audit. Keep private input reports under target/.
mod support;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
#[path = "support/allocations.rs"]
mod allocations;
use allocations::*;
use std::{path::Path, sync::atomic::Ordering::Relaxed};
use zipzi_animation::skeletal::SkeletalClip;
use zipzi_eval::model::CompiledModel;
use zipzi_rust::{Model, Status};

fn check(
    model: &Model,
    id: &str,
    compiled: &CompiledModel,
    handle: zipzi_rust::MotionHandle,
    source_textures: &[usize],
    reference_slots: &[usize],
) -> Result<Value, (&'static str, Status)> {
    let doc = model.document();
    let clip = compiled.plan(handle).unwrap();
    let times: [f32; 61] = std::array::from_fn(|i| clip.duration() * (i as f32 / 60.));
    let start = RESIDENT.load(Relaxed);
    let mut actor = compiled.instance();
    actor.select(handle).unwrap();
    for t in times {
        actor.sample(t).map_err(|e| ("sample", e))?;
    }
    let private = RESIDENT.load(Relaxed) - start;
    CALLS.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    for t in times {
        actor.sample(t).map_err(|e| ("sample", e))?;
    }
    let allocations = CALLS.load(Relaxed);
    let allocated = BYTES.load(Relaxed);
    let mixed = doc.rig().is_none()
        || !doc.binding_order().is_empty()
        || !doc.motion(id).unwrap().tracks.is_empty();
    let reference = (!mixed)
        .then(|| SkeletalClip::bind_motion(doc, id))
        .transpose()
        .map_err(|e| ("bind", e))?;
    let rig = doc.prepared_rig().unwrap();
    let mut preview = zipzi_rust::MotionPreview::new(doc);
    let mut timeline = compiled.timeline();
    let error =
        |e: zipzi_rust::AnimationError| ("preview", Status::error("PREVIEW", e.to_string()));
    if mixed {
        timeline
            .schedule(0., zipzi_rust::Activation::immediate(handle))
            .map_err(|e| ("schedule", e))?;
        preview.set_physics_enabled(true);
        preview.set_motion_fades_enabled(false);
        preview.schedule_motion(id, 0.).map_err(error)?;
    }
    let mut evaluator = zipzi_core::FrameEvaluator::default();
    let mut frame = zipzi_core::DrawableFrame::default();
    let mut draws = 0;
    let mut hashes = vec![];
    // Keep the 61 historical digests comparable. Visit discontinuities in
    // reverse order after the forward pass, including both adjacent floats.
    let motion = doc.motion(id).unwrap();
    let mut edges = vec![0., clip.duration(), clip.duration() * 0.37123];
    edges.extend(motion.events.iter().map(|key| key.time));
    if let Some(skeletal) = &motion.skeletal {
        let c = &skeletal.channels;
        edges.extend(
            c.attachments
                .iter()
                .flat_map(|t| t.keys.iter().map(|k| k.time)),
        );
        edges.extend(
            c.sequences
                .values()
                .flat_map(|t| t.keys.iter().map(|k| k.time)),
        );
        edges.extend(
            c.physics_resets
                .values()
                .flat_map(|t| t.keys.iter().map(|k| k.time)),
        );
        edges.extend(c.draw_order.keys.iter().map(|k| k.time));
    }
    let mut extra: Vec<_> = edges
        .into_iter()
        .flat_map(|t| [t.next_down(), t, t.next_up()])
        .filter(|&t| t >= 0. && t <= clip.duration())
        .collect();
    extra.sort_by(|a, b| b.total_cmp(a));
    extra.dedup();
    for (index, t) in times.into_iter().chain(extra.iter().copied()).enumerate() {
        let worlds = if let Some(reference) = &reference {
            let sample = reference.sample(t).map_err(|e| ("reference", e))?;
            let pose = sample.pose(None);
            evaluator
                .evaluate_rig(doc, &Default::default(), pose, &mut frame)
                .into_result()
                .map_err(|e| ("reference", e))?;
            rig.as_ref()
                .unwrap()
                .pose_worlds(pose)
                .map_err(|e| ("reference", e))?
        } else {
            preview.seek(t).map_err(error)?;
            preview.evaluate_drawables_into(&mut frame).map_err(error)?;
            vec![]
        };
        let frame =
            zipzi_eval::polygon_clip::clip_render_geometry(std::sync::Arc::new(frame.clone()))
                .map_err(|e| ("clip", e))?;
        let view = if mixed {
            timeline.seek(zipzi_animation::playback::editor_time(t))
        } else {
            actor.sample_editing(t)
        }
        .map_err(|e| ("sample", e))?;
        if index < times.len() {
            draws += view.draws().len();
            let mut hash = Sha256::new();
            // Freeze the original probe's field order. Added runtime fields must
            // not silently invalidate all reference frames.
            for d in view.draws() {
                hash.update(format!("Draw {{ mesh: {}, texture: {}, positions: {:?}, uvs: {:?}, indices: {:?}, appearance: {:?}, dark_color: {:?}, blend_mode: {:?}, raw_blend_mode: {:?}, double_sided: {:?}, texture_repeat: {:?} }}",
                d.mesh,reference_slots[source_textures[d.texture]],d.positions,d.uvs,d.indices,d.appearance,d.dark_color,d.blend_mode,d.raw_blend_mode,d.double_sided,d.texture_repeat));
            }
            hash.update(format!("{worlds:?}"));
            hashes.push(hex(&hash.finalize()));
        }
        if let Err(detail) = support::compare(view, &frame, source_textures) {
            let parameters = if mixed {
                doc.parameter_order()
                    .iter()
                    .map(|id| {
                        (
                            id,
                            timeline.parameter(id),
                            preview.snapshot().parameters.get(id),
                        )
                    })
                    .collect::<Vec<_>>()
            } else {
                vec![]
            };
            return Ok(
                json!({"stage":"difference","time":t,"detail":detail,"parameters":parameters}),
            );
        }
        if !mixed && actor.worlds() != worlds {
            let (i, (actual, expected)) = actor
                .worlds()
                .iter()
                .zip(&worlds)
                .enumerate()
                .find(|(_, (a, b))| a != b)
                .ok_or_else(|| {
                    (
                        "difference",
                        Status::error("BONE_COUNT", "Different number of world transforms"),
                    )
                })?;
            return Ok(
                json!({"stage":"difference","time":t,"detail":format!("bone {i}: {actual:?} vs {expected:?}")}),
            );
        }
    }
    let mut events = doc.motion(id).unwrap().events.to_vec();
    events.sort_by(|a, b| a.time.total_cmp(&b.time));
    for (e, actual) in events
        .iter_mut()
        .zip(clip.events_between(None, f32::INFINITY))
    {
        e.id.clone_from(&actual.id);
    }
    if clip.events_between(None, f32::INFINITY) != events {
        return Ok(json!({"stage":"difference","detail":"events"}));
    }
    Ok(
        json!({"stage":if draws==0 {"empty"}else{"ok"},"draws":draws,"extra":extra.len(),"frames":hashes,"private":private,"allocations":allocations,"allocated":allocated}),
    )
}

fn audit(path: &Path, catalog: Option<&Value>) -> Result<Value, Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let model = if path.extension().is_some_and(|x| x == "zipzi") {
        Model::open(path, temp.path())?
    } else {
        Model::import_spine(path)?
    };
    let doc = model.document();
    let mut resources = Vec::new();
    let mut bytes = 0;
    for id in doc.asset_order() {
        let image = model.resources().read_asset(doc.asset(id).unwrap())?;
        bytes += image.bytes.len();
        resources.push(hex(&Sha256::digest(&image.bytes)));
    }
    let reference_slots: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(slot, id)| {
            catalog
                .and_then(|v| v.as_array())
                .and_then(|table| {
                    let occurrence = resources[..slot].iter().filter(|v| *v == id).count();
                    table
                        .iter()
                        .enumerate()
                        .filter(|(_, v)| v.as_str() == Some(id.as_str()))
                        .nth(occurrence)
                        .map(|(i, _)| i)
                })
                .unwrap_or(slot)
        })
        .collect();
    let package = model.bake(&Default::default());
    let source_textures: Vec<_> = package
        .as_ref()
        .map(|c| {
            c.source_textures
                .iter()
                .map(|t| doc.asset_order().iter().position(|r| r == t).unwrap())
                .collect()
        })
        .unwrap_or_default();
    let directory_bytes = package
        .as_ref()
        .map(|p| p.bytes.len() + p.payloads.iter().map(Vec::len).sum::<usize>())
        .ok();
    let start = RESIDENT.load(Relaxed);
    PEAK.store(start, Relaxed);
    let compiled = package
        .as_ref()
        .map_err(|s| ("compile", s.clone()))
        .and_then(|p| zipzi_rust::GameModel::from_bytes(&p.bytes).map_err(|s| ("load", s)));
    let peak = PEAK.load(Relaxed) - start;
    if let Ok(c) = &compiled {
        for (t, &i) in c.textures().iter().zip(&source_textures) {
            assert_eq!(t.sha256, resources[i]);
        }
    }
    #[cfg(feature = "sdk")]
    let direct =
        zipzi_sdk::Snapshot::new(doc.clone(), model.resources().clone())?.compile_playback();
    #[cfg(feature = "sdk")]
    let direct_textures: Vec<_> = direct
        .iter()
        .flat_map(|c| c.texture_ids())
        .map(|id| doc.asset_order().iter().position(|r| r == id).unwrap())
        .collect();
    let mut motions = vec![];
    let mut passed = 0;
    for id in doc.motion_order() {
        let motion = doc.motion(id).unwrap();
        let report = compiled
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|c| {
                let handle = c
                    .model
                    .motion_by_name(&motion.name)
                    .map_err(|e| ("lookup", e))?;
                let game = check(
                    &model,
                    id,
                    &c.model,
                    handle,
                    &source_textures,
                    &reference_slots,
                )?;
                #[cfg(feature = "sdk")]
                if matches!(game["stage"].as_str(), Some("ok" | "empty")) {
                    let sdk = direct.as_ref().map_err(|e| ("sdk_compile", e.clone()))?;
                    let h = sdk.motion(id).map_err(|e| ("sdk_lookup", e))?;
                    let result = check(&model, id, sdk, h, &direct_textures, &reference_slots)?;
                    if game["frames"] != result["frames"] {
                        return Ok(
                            json!({"stage":"difference","detail":"SDK vs package", "sdk":result}),
                        );
                    }
                }
                Ok(game)
            })
            .unwrap_or_else(|(stage, e)| json!({"stage":stage,"reason":e.message,"code":e.code}));
        if matches!(report["stage"].as_str(), Some("ok" | "empty")) {
            passed += 1;
        }
        let channels = motion.skeletal.as_ref().map(|s| &s.channels);
        motions.push(
            json!({"name":motion.name,"duration":motion.duration,"report":report,
            "source_deforms":channels.map(|s|s.source_deforms.keys().collect::<Vec<_>>()),
            "deforms":channels.map(|s|s.deforms.keys().collect::<Vec<_>>()),
            "warps":channels.map(|s|s.warps.keys().collect::<Vec<_>>()),
            "resets":channels.map(|s|s.physics_resets.keys().collect::<Vec<_>>())}),
        );
    }
    let class = if compiled.is_err() {
        "blocked"
    } else if motions.is_empty() {
        "zero"
    } else if passed == motions.len() {
        "all"
    } else if passed == 0 {
        "blocked"
    } else {
        "partial"
    };
    Ok(
        json!({"class":class,"directory_bytes":directory_bytes,"load_peak":peak,"motions":motions,"resources":resources,"resource_bytes":bytes,
        "skins":doc.rig().map(|r|&r.skins),"setup":doc.rig().map(|r|&r.setup_skins)}),
    )
}
fn main() {
    let catalogs: Vec<Value> = std::env::var_os("ZIPZI_BENCH_CATALOGS")
        .map(|file| serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap())
        .unwrap_or_default();
    for (index, path) in std::env::args_os().skip(1).enumerate() {
        let path = Path::new(&path);
        let report = path
            .canonicalize()
            .map_err(|e| e.to_string())
            .and_then(|p| audit(&p, catalogs.get(index)).map_err(|e| e.to_string()))
            .unwrap_or_else(|error| json!({"class":"import","error":error}));
        println!("{}", report);
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn audit_rejects_attachment_swaps_deleted_events_and_empty_vertices() {
    use std::fs;
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/spine_compat");
    let file = root.join("reach.json");
    fs::copy(data.join("dating/dating.atlas"), root.join("reach.atlas")).unwrap();
    fs::copy(data.join("dating/tile.png"), root.join("tile.png")).unwrap();
    fs::copy(data.join("reach-4.2.json"), &file).unwrap();
    let reference = Model::import_spine(&file).unwrap();
    let id = &reference.document().motion_order()[0];
    let probe = |source: &Value| {
        fs::write(&file, serde_json::to_vec(source).unwrap()).unwrap();
        let package = Model::import_spine(&file)
            .unwrap()
            .bake(&Default::default())
            .unwrap();
        let loaded = zipzi_rust::GameModel::from_bytes(&package.bytes).unwrap();
        check(
            &reference,
            id,
            &loaded.model,
            loaded.model.motion_by_name("reach").unwrap(),
            &[0],
            &[0],
        )
        .unwrap()
    };
    let original: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(probe(&original)["stage"], "ok");
    let mut changed = original.clone();
    changed["animations"]["reach"]["events"] = json!([]);
    assert_eq!(probe(&changed)["detail"], "events");
    // Removing the attachment at .999 still matches every uniform sample.
    // The immediately preceding float at the original key must catch it.
    let mut early = original.clone();
    early["animations"]["reach"]["slots"]["hand"]["attachment"][1]["time"] = json!(0.999);
    let mismatch = probe(&early);
    assert_eq!(mismatch["stage"], "difference");
    assert_eq!(mismatch["time"], json!(1.0_f32.next_down()));
    let mut changed = original;
    changed["animations"]["reach"]["slots"]["hand"]["attachment"] =
        json!([{},{"time":1,"name":"tile"}]);
    assert_eq!(probe(&changed)["stage"], "difference");
    let model = reference.compile(&Default::default()).unwrap();
    let mut actor = model.instance();
    actor
        .select(model.motion_by_name("reach").unwrap())
        .unwrap();
    let frame = actor.sample(0.).unwrap();
    let mut preview = zipzi_rust::MotionPreview::new(reference.document());
    preview.set_motion_fades_enabled(false);
    preview.schedule_motion(id, 0.).unwrap();
    preview.seek(0.).unwrap();
    let mut expected = preview.evaluate_drawables().unwrap();
    support::compare(frame, &expected, &[0]).unwrap();
    expected.drawables[0].positions.clear();
    assert!(support::compare(frame, &expected, &[0])
        .unwrap_err()
        .contains("positions.len"));
}
