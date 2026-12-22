//! Headless game loop. Only the standalone runtime is linked.
use std::{error::Error, path::PathBuf};
use zipzi_rust::GameModel;
fn main() -> Result<(), Box<dyn Error>> {
    let dir = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or("expected directory containing model.zzr")?,
    );
    let (game, textures) = GameModel::load(&dir)?;
    let model = game.model;
    let mut actors = [model.instance(), model.instance()];
    let motions: Vec<_> = model.motions().map(|(h, _)| h).collect();
    let mut triangles = 0;
    for frame in 0..120 {
        for (i, actor) in actors.iter_mut().enumerate() {
            if frame % 60 == 0 && !motions.is_empty() {
                actor.select(motions[(i ^ (frame / 60)) % motions.len()])?;
            }
            let pose = actor.advance_to((frame % 60) as f64 / 60.)?;
            for draw in pose.draws() {
                std::hint::black_box((
                    &textures[draw.texture],
                    draw.positions,
                    draw.uvs,
                    draw.indices,
                ));
                triangles += draw.indices.len() / 3;
            }
        }
    }
    println!(
        "2 actors, {} motions, 120 frames, {triangles} triangles",
        motions.len()
    );
    Ok(())
}
