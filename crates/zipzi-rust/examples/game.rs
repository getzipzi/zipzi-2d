//! Headless game loop. Only the standalone runtime is linked.
use std::{error::Error, fs, path::PathBuf};
use zipzi_rust::RigClip;

fn main() -> Result<(), Box<dyn Error>> {
    let path = PathBuf::from(std::env::args_os().nth(1).ok_or("expected clip.zzr")?);
    let clip = RigClip::from_bytes(&fs::read(&path)?)?;
    // In an engine, load these once with its texture manager.
    let textures = (0..clip.texture_ids().len())
        .map(|i| fs::read(path.with_file_name(format!("{i}.png"))))
        .collect::<Result<Vec<_>, _>>()?;
    let mut actors = [clip.player(), clip.player()];
    let mut triangles = 0;
    for frame in 0..120 {
        for (i, actor) in actors.iter_mut().enumerate() {
            let elapsed = frame as f64 / 60. + i as f64 * 0.125;
            let pose = actor.sample_playback(elapsed)?;
            for draw in pose.draws() {
                let texture = &textures[draw.texture];
                // Submit the texture, mesh buffers and draw state to your renderer here.
                std::hint::black_box((texture, draw.positions, draw.uvs, draw.indices));
                triangles += draw.indices.len() / 3;
            }
        }
    }
    println!("2 actors, 120 frames, {triangles} triangles");
    Ok(())
}
