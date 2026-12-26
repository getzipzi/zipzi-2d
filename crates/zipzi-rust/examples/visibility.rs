//! Compare full-rate playback with hidden intervals under identical inputs.
#[path = "support/allocations.rs"]
mod allocations;
use allocations::{BYTES, CALLS};
use std::{error::Error, path::PathBuf, sync::atomic::Ordering::Relaxed, time::Instant};
use zipzi_rust::{Activation, GameModel, Timeline};

const TICKS: usize = 600;

fn advance(clock: &mut Timeline, tick: usize, visible: bool) -> (u128, usize, usize) {
    let at = tick as f64 / 60.;
    CALLS.store(0, Relaxed);
    BYTES.store(0, Relaxed);
    let start = Instant::now();
    if visible {
        clock.advance_to(at).unwrap();
    } else {
        clock.advance_hidden_to(at).unwrap();
    }
    (
        start.elapsed().as_nanos(),
        CALLS.load(Relaxed),
        BYTES.load(Relaxed),
    )
}

fn main() -> Result<(), Box<dyn Error>> {
    println!("model,mode,ticks,first_ns,p50_ns,p95_ns,max_ns,calls,bytes,events");
    for (index, path) in std::env::args_os().skip(1).map(PathBuf::from).enumerate() {
        let (game, _images) = GameModel::load(&path)?;
        let model = game.model;
        let clips: Vec<_> = model.motions().map(|(h, _)| h).collect();
        assert!(!clips.is_empty());
        let skin = model.skins().find(|(_, s)| s.name == "skin-base");
        let mut full = model.timeline();
        for i in 0..TICKS / 15 {
            let at = (i * 15) as f64 / 60.;
            let mut action = Activation::immediate(clips[i % clips.len()]);
            action.lane = (i % 2) as u32;
            if action.lane == 1 {
                action.weight = 0.35;
            }
            full.schedule(at, action)?;
            if let Some((handle, _)) = skin {
                full.set_skins(
                    at,
                    if i % 2 == 0 {
                        Some(std::slice::from_ref(&handle))
                    } else {
                        None
                    },
                )?;
            }
        }
        let mut culled = full.fork()?;
        let mut events = 0;
        let mut timings = [vec![], vec![], vec![]];
        for tick in 0..TICKS {
            // Show one frame after each 23-tick gap, including the last tick.
            let show = tick % 24 == 23;
            let slot = if show { 2 } else { 1 };
            if tick % 2 == 0 {
                timings[0].push(advance(&mut full, tick, true));
                timings[slot].push(advance(&mut culled, tick, show));
            } else {
                timings[slot].push(advance(&mut culled, tick, show));
                timings[0].push(advance(&mut full, tick, true));
            }
            let delivered = |t: &Timeline| {
                t.events()
                    .map(|e| (e.activation, e.lane, e.cycle, e.motion, e.event.clone()))
                    .collect::<Vec<_>>()
            };
            let expected = delivered(&full);
            assert_eq!(expected, delivered(&culled));
            assert_eq!(full.lifecycle(), culled.lifecycle());
            events += expected.len();
            if show {
                assert_eq!(full.worlds(), culled.worlds());
                assert_eq!(full.frame().positions(), culled.frame().positions());
                assert_eq!(full.frame().draws().len(), culled.frame().draws().len());
                for (a, b) in full.frame().draws().zip(culled.frame().draws()) {
                    assert_eq!(
                        (a.id, a.texture, a.uvs, a.indices, a.appearance),
                        (b.id, b.texture, b.uvs, b.indices, b.appearance)
                    );
                }
            }
        }
        for (name, mut rows) in ["full", "hidden", "return"].into_iter().zip(timings) {
            let first = rows[0].0;
            rows.sort_unstable();
            let n = rows.len();
            let calls: usize = rows.iter().map(|r| r.1).sum();
            let bytes: usize = rows.iter().map(|r| r.2).sum();
            println!(
                "{index},{name},{n},{first},{},{},{},{calls},{bytes},{events}",
                rows[n / 2].0,
                rows[(n * 95).div_ceil(100) - 1].0,
                rows[n - 1].0
            );
        }
    }
    Ok(())
}
