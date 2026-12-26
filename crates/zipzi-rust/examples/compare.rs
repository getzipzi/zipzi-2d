//! Internal probe used by bench/compare.py. Time the clip, not import or validation.
use std::{hint::black_box, path::Path, time::Instant};
use zipzi_rust::{Model, MotionPreview};

mod support;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = std::env::args().collect();
    if !(5..=6).contains(&args.len()) {
        return Err("expected MODEL ATLAS MOTION_NAME COUNT [preview]".into());
    }
    let path = Path::new(&args[1]);
    let workspace = tempfile::tempdir()?;
    let model = if path.extension().is_some_and(|ext| ext == "zipzi") {
        Model::open(&path.canonicalize()?, workspace.path())?
    } else {
        Model::import_spine(path)?
    };
    let doc = model.document();
    let motion = if args[3] == "-" {
        doc.motion_order().first().and_then(|id| doc.motion(id))
    } else {
        doc.skeletal_motion_by_name(&args[3])
    }
    .ok_or("missing motion")?;
    let count = args[4].parse::<usize>()?;
    let package = model.bake(&Default::default())?;
    let compiled = zipzi_rust::GameModel::from_bytes(&package.bytes)?.model;
    let textures: Vec<_> = package
        .source_textures
        .iter()
        .map(|t| doc.asset_order().iter().position(|id| id == t).unwrap())
        .collect();
    let check = |frame: zipzi_rust::RenderFrameView<'_>, reference: &zipzi_rust::DrawableFrame| {
        support::compare(frame, reference, &textures).unwrap();
    };
    let handle = compiled.motion_by_name(&motion.name)?;
    let clip = compiled.plan(handle)?;
    let mut actor = compiled.instance();
    actor.select(handle)?;
    let frames = ((clip.duration() * 60.).ceil() as usize)
        .saturating_sub(1)
        .min(60);
    assert!(frames > 3);
    let mut player = actor;
    let mut reference = MotionPreview::new(doc);
    // Instance::sample reads a local pose without integrating constraints.
    reference.set_physics_enabled(false);
    reference.schedule_motion(&motion.id, 0.)?;
    reference.advance(0.)?;
    if count == 0 {
        println!(
            "{} {} {}",
            frames,
            clip.duration(),
            doc.rig().unwrap().bones.len()
        );
        check(player.sample(0.)?, &reference.evaluate_drawables()?);
        for _ in 0..frames {
            reference.advance(1. / 60.)?;
            let f = player.sample(player.time() + 1. / 60.)?;
            check(f, &reference.evaluate_drawables()?);
            for p in f.positions() {
                print!("{} {} ", p.x, p.y);
            }
            println!();
        }
        return Ok(());
    }
    let mut samples = Vec::with_capacity(count);
    let preview = args.get(5).is_some_and(|arg| arg == "preview");
    for i in 0..count + 12 {
        if preview {
            reference.reset();
            reference.advance(0.)?;
            black_box(reference.evaluate_drawables()?);
        } else {
            black_box(player.sample(0.)?);
        }
        let now = Instant::now();
        if preview {
            for _ in 0..frames {
                reference.advance(1. / 60.)?;
                black_box(reference.evaluate_drawables()?);
            }
        } else {
            for _ in 0..frames {
                black_box(player.sample(player.time() + 1. / 60.)?);
            }
        }
        let ns = now.elapsed().as_secs_f64() * 1e9 / frames as f64;
        if i >= 12 {
            samples.push(ns);
        }
    }
    samples.sort_by(f64::total_cmp);
    println!(
        "{} {} {}",
        frames,
        samples[count / 2],
        samples[count * 95 / 100]
    );
    Ok(())
}
