//! Host-driven culling, layered motion switches and generation retirement.
//! Run with exported directories. All CPU timings include dispatch and join.
use std::{
    error::Error,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    sync::{mpsc, Arc},
    time::Instant,
};
use zipzi_rust::{Activation, CompiledModel, GameModel, Timeline};
const TICKS: usize = 144;

struct Actor {
    index: usize,
    clock: Timeline,
}
fn actor(index: usize, model: &CompiledModel) -> Actor {
    let motions: Vec<_> = model.motions().map(|(handle, _)| handle).collect();
    let mut clock = model.timeline();
    for k in 0..6 {
        let mut motion = Activation::immediate(motions[(index + k) % motions.len()]);
        motion.lane = (k % 2) as u32;
        if motion.lane == 1 {
            motion.weight = 0.35;
        }
        clock
            .schedule((k * 25 + index % 8) as f64 / 60., motion)
            .unwrap();
    }
    Actor { index, clock }
}

fn step(actors: &mut [Actor], tick: usize, stride: usize) {
    for Actor { index, clock } in actors {
        let time = tick as f64 / 60.;
        if tick == TICKS || (tick + *index).is_multiple_of(stride) {
            clock.advance_to(time).unwrap();
        } else {
            clock.advance_hidden_to(time).unwrap();
        }
    }
}

fn run(models: &[CompiledModel], count: usize, workers: usize, stride: usize) -> (u64, u64) {
    let mut actors: Vec<_> = (0..count)
        .map(|i| actor(i, &models[i % models.len()]))
        .collect();
    let mut events = DefaultHasher::new();
    let mut geometry = DefaultHasher::new();
    let mut times = Vec::with_capacity(TICKS);
    let mut triangles = 0;
    let mut draws = 0;
    let mut total_events = 0;
    // Use scoped, persistent workers. The result barrier gives the host
    // exclusive access to the same shard until the next command.
    std::thread::scope(|scope| {
        let mut channels = vec![];
        let mut shards: Vec<_> = actors
            .chunks_mut(count.div_ceil(workers))
            .map(Some)
            .collect();
        if workers > 1 {
            for _ in 0..workers {
                let (send, recv) = mpsc::sync_channel::<(&mut [Actor], usize)>(1);
                let (done, wait) = mpsc::sync_channel(1);
                scope.spawn(move || {
                    for (shard, tick) in recv {
                        step(shard, tick, stride);
                        done.send(shard).unwrap();
                    }
                });
                channels.push((send, wait));
            }
        }
        for tick in 1..=TICKS {
            let now = Instant::now();
            if workers == 1 {
                step(shards[0].as_mut().unwrap(), tick, stride);
            } else {
                for ((send, _), shard) in channels.iter().zip(&mut shards) {
                    send.send((shard.take().unwrap(), tick)).unwrap();
                }
                for ((_, wait), shard) in channels.iter().zip(&mut shards) {
                    *shard = Some(wait.recv().unwrap());
                }
            }
            if tick > 24 {
                times.push(now.elapsed().as_nanos());
            }
            // Validation is deliberately outside the timed interval.
            for actor in shards.iter().flat_map(|v| v.as_deref().unwrap()) {
                for event in actor.clock.events() {
                    total_events += 1;
                    (
                        actor.index,
                        tick,
                        event.activation,
                        event.cycle,
                        &event.event.id,
                    )
                        .hash(&mut events);
                }
                if actor.clock.has_current_frame() {
                    for draw in actor.clock.frame().draws() {
                        triangles += draw.indices.len() / 3;
                        draws += 1;
                        // Compare each common visible sample with the full-rate run.
                        if tick == TICKS || (tick + actor.index).is_multiple_of(4) {
                            (actor.index, tick, draw.id, draw.texture, draw.indices)
                                .hash(&mut geometry);
                            for point in draw.positions {
                                (point.x.to_bits(), point.y.to_bits()).hash(&mut geometry);
                            }
                        }
                    }
                }
            }
        }
    });
    times.sort_unstable();
    let p50 = times[59];
    let p95 = times[113];
    let slow = times.iter().filter(|&&ns| ns > 16_666_667).count();
    println!("{count},{workers},{stride},{p50},{p95},{slow},{total_events},{draws},{triangles}");
    (events.finish(), geometry.finish())
}
fn main() -> Result<(), Box<dyn Error>> {
    let dirs: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if dirs.is_empty() {
        return Err("provide at least one exported model directory".into());
    }
    let mut models = vec![];
    let mut leases = vec![];
    for dir in dirs {
        let (game, textures) = GameModel::load(&dir)?;
        let old = game.model.downgrade();
        let pixels: Vec<_> = textures.iter().map(Arc::downgrade).collect();
        let Some((motion, _)) = game.model.motions().next() else {
            return Err("no motion".into());
        };
        let mut prior = game.model.instance();
        prior.select(motion)?;
        let packet = prior.sample(0.)?.retain();
        assert!(GameModel::from_bytes(b"broken update").is_err());
        let (replacement, resources) = GameModel::load(&dir)?;
        assert!(replacement.model.plan(motion).is_err());
        drop((prior, game));
        assert!(old.upgrade().is_some());
        for draw in packet.view().draws().chain(packet.view().dependencies()) {
            assert!(!textures[draw.texture].is_empty());
        }
        drop((packet, textures));
        assert!(old.upgrade().is_none());
        assert!(pixels.iter().all(|weak| weak.upgrade().is_none()));
        models.push(replacement.model);
        leases.push(resources);
    }
    println!("actors,workers,render_stride,p50_ns,p95_ns,over_60hz,events,draws,triangles");
    for count in [1, 16, 64, 256, 1024] {
        let expected = run(&models, count, 1, 1);
        assert_eq!(expected, run(&models, count, 1, 4));
        if count > 1 {
            for stride in [1, 4] {
                assert_eq!(expected, run(&models, count, 4, stride));
            }
        }
    }
    drop(leases);
    Ok(())
}
