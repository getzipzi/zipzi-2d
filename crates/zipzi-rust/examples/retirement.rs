//! Measure CPU publication and retirement separately from parallel loading.
//! Arguments are model directories, one per role. Does not allocate GPU resources.
#[path = "support/allocations.rs"]
mod allocations;
use allocations::{PEAK, RESIDENT};
use std::{
    path::PathBuf,
    sync::{atomic::Ordering::Relaxed, Arc},
    time::Instant,
};
use zipzi_rust::{GameModel, RetainedFrame, Status};

type Package = (GameModel, Vec<Arc<[u8]>>);

fn load(dirs: &[PathBuf]) -> Result<Vec<Package>, Status> {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = dirs
            .chunks(dirs.len().div_ceil(4))
            .map(|chunk| {
                scope.spawn(|| {
                    chunk
                        .iter()
                        .map(|dir| GameModel::load(dir))
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .collect();
        let mut loaded = Vec::with_capacity(dirs.len());
        for job in jobs {
            loaded.extend(job.join().unwrap()?);
        }
        Ok(loaded)
    })
}

fn render(models: &[Package]) -> Result<Vec<RetainedFrame>, Status> {
    models
        .iter()
        .map(|(game, _)| {
            let mut actor = game.model.instance();
            if let Some((motion, _)) = game.model.motions().next() {
                actor.select(motion)?;
            }
            Ok(actor.sample(0.)?.retain())
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dirs: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if dirs.is_empty() {
        return Err("provide at least one exported model directory".into());
    }
    println!("cycle,models,load_ns,publish_ns,first_frames_ns,retire_ns,live_bytes,peak_bytes,after_bytes");
    // Warm up thread creation, process-wide caches, and stdout.
    drop(load(&dirs)?);
    let base = RESIDENT.load(Relaxed);
    let mut live = load(&dirs)?;
    let mut queued = render(&live)?;
    for cycle in 1..=100 {
        let before = RESIDENT.load(Relaxed);
        PEAK.store(before, Relaxed);
        let clock = Instant::now();
        let next = load(&dirs)?;
        let load = clock.elapsed().as_nanos();
        let clock = Instant::now();
        let prior = std::mem::replace(&mut live, next);
        std::hint::black_box(&live);
        let publish = clock.elapsed().as_nanos();
        let clock = Instant::now();
        let frames = render(&live)?;
        let first = clock.elapsed().as_nanos();
        let weak: Vec<_> = prior
            .iter()
            .map(|(game, _)| game.model.downgrade())
            .collect();
        let pixels: Vec<_> = prior
            .iter()
            .flat_map(|(_, images)| images.iter().map(Arc::downgrade))
            .collect();
        for ((_, images), packet) in prior.iter().zip(&queued) {
            for draw in packet.view().draws().chain(packet.view().dependencies()) {
                assert!(!images[draw.texture].is_empty());
            }
        }
        let peak = PEAK.load(Relaxed) - base;
        let clock = Instant::now();
        drop(prior);
        queued = frames;
        let retire = clock.elapsed().as_nanos();
        assert!(weak.iter().all(|handle| handle.upgrade().is_none()));
        assert!(pixels.iter().all(|handle| handle.upgrade().is_none()));
        drop((weak, pixels));
        let after = RESIDENT.load(Relaxed);
        println!(
            "{cycle},{},{load},{publish},{first},{retire},{},{peak},{}",
            dirs.len(),
            before - base,
            after - base
        );
    }
    drop((live, queued));
    eprintln!(
        "heap delta after draining all frames: {} bytes",
        RESIDENT.load(Relaxed) as isize - base as isize
    );
    Ok(())
}
