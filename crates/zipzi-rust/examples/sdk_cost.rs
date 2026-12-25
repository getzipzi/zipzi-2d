//! Measure compilation of one edited curve and replay independently of project I/O.
#[path = "support/allocations.rs"]
mod allocations;
use allocations::{BYTES, CALLS, RESIDENT};
use std::{
    error::Error,
    fs,
    path::Path,
    sync::{atomic::Ordering::Relaxed, Arc},
    time::Instant,
};
use zipzi_rust::{Activation, Model};
use zipzi_sdk::{AuthoringSession, Snapshot};

fn measure<T>(trial: usize, operation: &str, action: impl FnOnce() -> T) -> T {
    let start = RESIDENT.load(Relaxed);
    BYTES.store(0, Relaxed);
    CALLS.store(0, Relaxed);
    let clock = Instant::now();
    let result = action();
    let ns = clock.elapsed().as_nanos();
    let bytes = BYTES.load(Relaxed);
    let calls = CALLS.load(Relaxed);
    let diff = RESIDENT.load(Relaxed) as isize - start as isize;
    if trial > 0 {
        println!("{trial},{operation},{ns},{calls},{bytes},{diff}");
    }
    result
}

fn main() -> Result<(), Box<dyn Error>> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("hero.json");
    fs::copy(fixtures.join("playback/weighted.json"), &file)?;
    fs::copy(
        fixtures.join("spine_compat/dating/dating.atlas"),
        file.with_extension("atlas"),
    )?;
    fs::copy(
        fixtures.join("spine_compat/dating/tile.png"),
        tmp.path().join("tile.png"),
    )?;
    let src = Model::import_spine(&file)?;
    let clip = src.document().skeletal_motion_by_name("idle").unwrap();
    let other = src.document().skeletal_motion_by_name("motion").unwrap();
    let base = Snapshot::new(src.document().clone(), src.resources().clone())?;
    let mut session = AuthoringSession::new(base);
    let mut setup = session.begin_draft();
    for asset in [clip, other] {
        let mut looping = asset.clone();
        looping.looping = true;
        setup.batch(setup.source(), |c| c.replace_motion(looping))?;
    }
    session.publish(setup.prepare("Loop both layers")?)?;
    let old = session.snapshot().compile_playback()?;
    println!("trial,operation,ns,allocations,allocated_bytes,live_delta");
    for trial in 0..=40 {
        let mut changed = clip.clone();
        changed.looping = true;
        let offset = (trial + 1) as f32 * 0.1;
        if let Some(t) = changed.tracks.first_mut() {
            t.initial.value += offset;
        } else {
            Arc::make_mut(&mut changed.skeletal.as_mut().unwrap().channels).scalars[0]
                .curve
                .initial
                .value += offset;
        }
        let mut draft = session.begin_draft();
        draft.batch(draft.source(), |c| c.replace_motion(changed))?;
        let candidate = draft.read_snapshot()?.snapshot;
        let fresh = Snapshot::new(candidate.document().clone(), candidate.resources().clone())?;
        let cold = || measure(trial, "cold", || fresh.compile_playback());
        let patch = || measure(trial, "edit", || candidate.compile_playback());
        let (a, b) = if trial % 2 == 0 {
            (cold()?, patch()?)
        } else {
            let b = patch()?;
            (cold()?, b)
        };
        let cached = measure(trial, "cache", || candidate.compile_playback())?;
        assert!(b.shares_topology(&old));
        assert!(b.shares_geometry(&old));
        assert!(b.shares_motion(&old, &other.id));
        assert!(!b.shares_motion(&old, &clip.id));
        assert!(cached.plan(b.motion(&clip.id)?).is_ok());
        let mut reference = a.instance();
        reference.select(a.motion(&clip.id)?)?;
        let mut actor = b.instance();
        actor.select(b.motion(&clip.id)?)?;
        let mut previous = old.instance();
        previous.select(old.motion(&clip.id)?)?;
        assert_ne!(
            actor.sample(0.)?.positions(),
            previous.sample(0.)?.positions()
        );
        for tick in [0, 15, 30, 60, 12] {
            let time = tick as f32 / 60.;
            assert_eq!(
                actor.sample(time)?.positions(),
                reference.sample(time)?.positions()
            );
        }
        let mut timeline = b.timeline();
        for (lane, id) in [&clip.id, &other.id].into_iter().enumerate() {
            let mut play = Activation::immediate(b.motion(id)?);
            play.lane = lane as u32;
            timeline.schedule(0., play)?;
        }
        timeline.advance_to(0.)?;
        measure(trial, "replay600", || timeline.seek(10.))?;
        let positions = timeline.frame().positions().to_vec();
        timeline.seek(0.)?;
        for i in 1..=600 {
            timeline.advance_to(i as f64 / 60.)?;
        }
        assert_eq!(positions, timeline.frame().positions());
    }
    Ok(())
}
