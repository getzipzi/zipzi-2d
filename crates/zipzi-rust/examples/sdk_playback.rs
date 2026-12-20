//! Use an SDK snapshot and its animation clock to sample one compiled motion.
use std::{error::Error, path::PathBuf};
use zipzi_rust::{Model, MotionPreview};
use zipzi_sdk::{AuthoringSession, ProjectIo, ResourceStore, Snapshot};

fn play(snapshot: &Snapshot, motion: Option<&str>) -> Result<(), Box<dyn Error>> {
    let doc = snapshot.document();
    let id = motion
        .or_else(|| doc.motion_order().first().map(String::as_str))
        .ok_or("no motion in snapshot")?;
    let model = Model::new(doc.clone(), snapshot.resources().clone());
    let clip = model.compile_rig(id)?;
    let mut actor = clip.player();

    // An existing host can supply these positions from its own clock.
    let mut clock = MotionPreview::new(doc);
    clock.set_motion_fades_enabled(false);
    clock.schedule_motion(id, 0.)?;
    let mut vertices = 0;
    let mut frames = 0;
    for tick in 0..120 {
        let state = clock.advance(if tick == 0 { 0. } else { 1. / 60. })?;
        let Some(position) = state.motion_positions.first() else {
            break;
        };
        // Native loops hold the last pose for one extra authoring frame.
        let frame = actor.sample(position.local_time.min(clip.duration()))?;
        vertices += frame.positions().len();
        frames += 1;
    }
    println!("Motion {id}, {frames} frames, {vertices} vertices");
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("expected FILE.zipzi [MOTION_ID]")?);
    let workspace = tempfile::tempdir()?;
    let io = ProjectIo::new(workspace.path(), ResourceStore::default());
    let (session, diagnostics) = AuthoringSession::open(&io, &path.canonicalize()?, || true)?;
    for diagnostic in diagnostics {
        eprintln!("{diagnostic:?}");
    }
    play(session.snapshot(), args.next().as_deref())
}
