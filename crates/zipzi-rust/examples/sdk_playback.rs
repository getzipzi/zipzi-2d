//! Use an SDK snapshot and its animation clock to sample one compiled motion.
use std::{error::Error, path::PathBuf};

use zipzi_sdk::{AuthoringSession, ProjectIo, ResourceStore, Snapshot};

fn play(snapshot: &Snapshot, motion: Option<&str>) -> Result<(), Box<dyn Error>> {
    let doc = snapshot.document();
    let id = motion
        .or_else(|| doc.motion_order().first().map(String::as_str))
        .ok_or("no motion in snapshot")?;
    let model = snapshot.compile_playback()?;
    let mut actor = model.instance();
    actor.select(model.motion(id)?)?;
    let mut vertices = 0;
    for tick in 0..120 {
        vertices += actor.advance_to(tick as f64 / 60.)?.positions().len();
    }
    println!("Motion {id}, 120 frames, {vertices} vertices");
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
