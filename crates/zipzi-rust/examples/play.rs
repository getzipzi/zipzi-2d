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
    let compiled = model.compile(&Default::default())?;
    let mut player = compiled.instance();
    if let Some(id) = args.next() {
        player.select(compiled.motion(&id)?)?;
    } else if let Some((handle, _)) = compiled.motions().next() {
        player.select(handle)?;
    }
    for tick in 0..60 {
        std::hint::black_box(player.sample_playback(tick as f64 / 60.)?);
    }
    println!(
        "{} bones, {} motions",
        player.worlds().len(),
        compiled.motions().len()
    );
    Ok(())
}
