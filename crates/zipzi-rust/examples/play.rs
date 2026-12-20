//! Load a .zipzi project or Spine export and evaluate one second on the CPU.
use std::{error::Error, path::PathBuf};
use zipzi_rust::Model;

fn main() -> Result<(), Box<dyn Error>> {
    let mut args = std::env::args().skip(1);
    let file = PathBuf::from(args.next().ok_or("expected FILE [MOTION_ID]")?).canonicalize()?;
    let workspace = tempfile::tempdir()?;
    let model = if file.extension().is_some_and(|e| e == "zipzi") {
        Model::open(&file, workspace.path())?
    } else {
        Model::import_spine(&file)?
    };
    let id = args
        .next()
        .or_else(|| model.document().motion_order().first().cloned());
    if let Some(id) = &id {
        println!("motion {id}");
        match model.compile_rig(id) {
            Ok(clip) => {
                let mut player = clip.player();
                for _ in 0..60 {
                    let frame = player.advance_looping(1. / 60.)?;
                    // A renderer can consume frame.draws() here before the next tick.
                    std::hint::black_box(frame);
                }
                println!("compiled clip, {} bones", player.worlds().len());
                return Ok(());
            }
            Err(e) if e.code == "UNSUPPORTED_RIG_CLIP" => eprintln!("{e}"),
            Err(e) => return Err(e.into()),
        }
    }
    let mut player = model.player();
    if let Some(id) = id {
        player.playback_mut().schedule_motion(&id, 0.)?;
    }
    player.advance(0.)?;
    for _ in 0..60 {
        std::hint::black_box(player.advance(1. / 60.)?);
    }
    println!("live player, {} s", player.snapshot().time);
    Ok(())
}
