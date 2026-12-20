//! Internal probe used by bench/compare.py. Time the clip, not import or validation.
use std::{hint::black_box, path::Path, time::Instant};
use zipzi_rust::{DrawableFrame, Frame, Model, MotionPreview};

fn check(a: Frame<'_>, b: &DrawableFrame) {
    let mut expected: Vec<_> = b
        .drawables
        .iter()
        .enumerate()
        .filter(|(_, d)| d.renderable && d.enabled && d.visible && d.opacity > 0.)
        .collect();
    expected.sort_by_key(|(_, d)| d.render_order);
    assert_eq!(a.draws().len(), expected.len(), "visible count");
    for (draw, (i, d)) in a.draws().zip(expected) {
        assert_eq!(draw.mesh, i, "order");
        assert_eq!(draw.texture, d.texture_slot as usize);
        assert_eq!(draw.uvs, d.uvs.as_ref());
        assert_eq!(draw.indices, d.indices.as_ref());
        assert_eq!(draw.blend_mode, d.blend_mode);
        assert_eq!(draw.raw_blend_mode, d.raw_blend_mode);
        assert_eq!(draw.texture_repeat, d.texture_repeat);
        assert_eq!(draw.double_sided, d.double_sided);
        assert_eq!(draw.appearance.opacity, d.opacity);
        assert_eq!(draw.appearance.multiply, d.multiply_color[..3]);
        assert_eq!(draw.appearance.screen, d.screen_color[..3]);
        assert_eq!(draw.dark_color, d.dark_color);
        assert_eq!(draw.positions.len(), d.positions.len());
        for (p, q) in draw.positions.iter().zip(&d.positions) {
            assert!(
                (p.x - q.x).abs().max((p.y - q.y).abs()) < 0.001,
                "mesh {i}: {p:?} vs {q:?}"
            );
        }
    }
}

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
    let clip = model.compile_rig(&motion.id)?;
    // Exercise the same serialized data that an embedded player loads.
    let clip = zipzi_rust::RigClip::from_bytes(&clip.to_bytes()?)?;
    let frames = ((clip.duration() * 60.).ceil() as usize)
        .saturating_sub(1)
        .min(60);
    assert!(frames > 3);
    let mut player = clip.player();
    let mut reference = MotionPreview::new(doc);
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
            let f = player.advance(1. / 60.)?;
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
                black_box(player.advance(1. / 60.)?);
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
