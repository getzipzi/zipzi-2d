//! CPU and requested allocation totals for the same 60 Hz interval as hosts/cost.c.
#[path = "support/allocations.rs"]
mod allocations;
use allocations::{BYTES, CALLS};
use std::{
    error::Error, hint::black_box, path::Path, sync::atomic::Ordering::Relaxed, time::Instant,
};
use zipzi_rust::{Activation, GameModel};

fn main() -> Result<(), Box<dyn Error>> {
    println!("model,mode,actors,p50_ns,p95_ns,calls_per_frame,bytes_per_frame");
    for root in std::env::args().skip(1) {
        let game = GameModel::from_bytes(&std::fs::read(Path::new(&root).join("model.zzr"))?)?;
        let model = &game.model;
        let motion = model.motions().next().expect("requires a motion").0;
        for n in [1, 16] {
            let mut actors = Vec::new();
            let mut clocks = Vec::new();
            for _ in 0..n {
                let mut actor = model.instance();
                actor.select(motion)?;
                actors.push(actor);
                let mut clock = model.timeline();
                clock.schedule(0., Activation::immediate(motion))?;
                clocks.push(clock);
            }
            measure(&root, "instance", n, |t| {
                for actor in &mut actors {
                    black_box(actor.advance_to(t).unwrap().positions());
                }
            });
            measure(&root, "timeline", n, |t| {
                for clock in &mut clocks {
                    black_box(clock.advance_to(t).unwrap().positions());
                }
            });
            measure(&root, "pose_copy", n, |_| {
                for actor in &actors {
                    black_box(actor.pose().unwrap());
                }
            });
        }
    }
    Ok(())
}

fn measure(root: &str, mode: &str, n: usize, mut run: impl FnMut(f64)) {
    let mut times = [0u128; 240];
    let mut calls = 0;
    let mut bytes = 0;
    for pass in 0..=5 {
        for tick in 1..=48 {
            let t = tick as f64 / 60.;
            CALLS.store(0, Relaxed);
            BYTES.store(0, Relaxed);
            let start = Instant::now();
            run(t);
            if pass != 0 {
                times[(pass - 1) * 48 + tick - 1] = start.elapsed().as_nanos();
                calls += CALLS.load(Relaxed);
                bytes += BYTES.load(Relaxed);
            }
        }
    }
    times.sort_unstable();
    println!(
        "{root},{mode},{n},{},{},{:.2},{:.2}",
        times[119],
        times[227],
        calls as f64 / 240.,
        bytes as f64 / 240.
    );
}
