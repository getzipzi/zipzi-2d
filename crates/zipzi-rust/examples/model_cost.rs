//! Hold geometry, texture and the active clip constant while varying catalogue size.
#[path = "support/allocations.rs"]
mod allocations;
use allocations::*;
use serde_json::{json, Value};
use std::{fs, path::Path, sync::atomic::Ordering::Relaxed, time::Instant};
use zipzi_rust::{GameModel, Model};
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let input = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let scratch = tempfile::tempdir()?;
    let path = scratch.path().join("model.json");
    let mut data: Value = serde_json::from_slice(&fs::read(input.join("playback/weighted.json"))?)?;
    let idle = data["animations"]["idle"].clone();
    let dating = input.join("spine_compat/dating");
    fs::copy(dating.join("dating.atlas"), path.with_extension("atlas"))?;
    fs::copy(dating.join("tile.png"), scratch.path().join("tile.png"))?;
    let mut expected = [None; 5];
    for count in [0, 1, 2, 100] {
        data["animations"] = json!({});
        for i in 0..count {
            data["animations"][format!("clip-{i:03}")] = idle.clone();
        }
        fs::write(&path, serde_json::to_vec(&data)?)?;
        let model = Model::import_spine(&path)?;
        let package = model.bake(&Default::default())?;
        let start = RESIDENT.load(Relaxed);
        PEAK.store(start, Relaxed);
        let clock = Instant::now();
        let loaded = GameModel::from_bytes(&package.bytes)?;
        let load_us = clock.elapsed().as_micros();
        let peak = PEAK.load(Relaxed) - start;
        let shared = RESIDENT.load(Relaxed) - start;
        assert_eq!(loaded.model.motions().len(), count);
        assert_eq!(package.payloads.len(), 1);
        let handles: Vec<_> = loaded.model.motions().map(|(h, _)| h).collect();
        for (row, n) in [1, 16, 64, 256, 1024].into_iter().enumerate() {
            let before = RESIDENT.load(Relaxed);
            let mut actors = Vec::with_capacity(n);
            for _ in 0..n {
                let mut a = loaded.model.instance();
                if count > 0 {
                    a.select(handles[0])?;
                }
                for _ in 0..3 {
                    a.sample(0.)?;
                }
                actors.push(a);
            }
            let private = RESIDENT.load(Relaxed) - before;
            if count > 0 {
                assert_eq!(*expected[row].get_or_insert(private), private);
            }
            CALLS.store(0, Relaxed);
            let now = Instant::now();
            for i in 0..60 {
                for a in &mut actors {
                    if count > 0 {
                        a.select(handles[i % count])?;
                    }
                    std::hint::black_box(a.sample(0.)?);
                }
            }
            let ns = now.elapsed().as_nanos() / (60 * n) as u128;
            let allocations = CALLS.load(Relaxed);
            drop(actors);
            assert_eq!(before, RESIDENT.load(Relaxed));
            assert_eq!(allocations, 0);
            println!(
                "{}",
                json!({"motions":count,"instances":n,"model":package.bytes.len(),"png":package.payloads[0].len(),"load_us":load_us,"peak":peak,"shared":shared,"private":private,"switch_sample_ns":ns,"allocations":allocations})
            );
        }
    }
    Ok(())
}
