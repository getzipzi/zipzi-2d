use std::{hint::black_box, path::Path, time::Instant};
use zipzi_rust::{Model, MotionPreview};

mod support;
use support::check;
use zipzi_animation::skeletal::SkeletalClip;
use zipzi_core::{FrameEvaluator, PreviewValues};
use zipzi_rust::DrawableFrame;

fn measure(path: &str, motion: &str) -> Result<(), Box<dyn std::error::Error>> {
    let path = Path::new(path).canonicalize()?;
    let tmp = tempfile::tempdir()?;
    let model = if path.extension().unwrap() == "zipzi" {
        Model::open(&path, tmp.path())?
    } else {
        Model::import_spine(&path)?
    };
    let doc = model.document();
    let id = if motion == "-" {
        &doc.motion_order()[0]
    } else {
        &doc.skeletal_motion_by_name(motion).unwrap().id
    };
    let bind = SkeletalClip::bind_motion(doc, id)?;
    let compiled = zipzi_animation::playback::model_input(doc)?.prepare()?;
    let handle = compiled.motion(id)?;
    let clip = compiled.plan(handle)?;
    let mut actor = compiled.instance();
    actor.select(handle)?;

    let mut clock = MotionPreview::new(doc);
    // Instance::sample reads a local pose without integrating constraints.
    clock.set_physics_enabled(false);
    clock.set_motion_fades_enabled(false);
    clock.schedule_motion(id, 0.)?;
    clock.advance(0.)?;
    let mut fe = FrameEvaluator::default();
    let mut out = DrawableFrame::default();
    let mut live = DrawableFrame::default();
    let preview = PreviewValues::new();
    let n = ((clip.duration() * 60.).ceil() as usize)
        .saturating_sub(1)
        .min(60);
    assert!(n > 0);
    let dt = 1. / 60.;
    let mut times = vec![];
    let mut samples = vec![];
    let mut draws = 0;
    for _ in 0..n {
        let time = clock.advance(dt)?.motion_positions[0].local_time;
        times.push(time);
        let frame = actor.sample(time)?;
        draws += frame.draws().len();
        clock.evaluate_drawables_into(&mut live)?;
        check(frame, &live);
        // Both SkeletalClip entry points integrate local springs from setup.
        // Use the corresponding editing policy outside the timing loop.
        let frame = actor.sample_editing(time)?;
        bind.evaluate(time, None, &preview, &mut fe, &mut out)?;
        check(frame, &out);
        samples.push(bind.sample(time)?);
        fe.evaluate_rig(doc, &preview, samples.last().unwrap().pose(None), &mut out)
            .into_result()?;
        check(frame, &out);
    }
    let mut stats: [Vec<f64>; 5] = Default::default();
    for k in 0..35 {
        for j in 0..5 {
            let order = (k + j) % 5;
            if order == 0 || order == 1 {
                clock.reset();
                clock.advance(0.)?;
            }
            let start = Instant::now();
            match order {
                0 => {
                    for _ in 0..n {
                        clock.advance(dt)?;
                        black_box(clock.evaluate_drawables()?);
                    }
                }
                1 => {
                    for _ in 0..n {
                        clock.advance(dt)?;
                        clock.evaluate_drawables_into(&mut live)?;
                        black_box(&live);
                    }
                }
                2 => {
                    for &t in &times {
                        bind.evaluate(t, None, &preview, &mut fe, &mut out)?;
                        black_box(&out);
                    }
                }
                3 => {
                    for s in &samples {
                        fe.evaluate_rig(doc, &preview, s.pose(None), &mut out)
                            .into_result()?;
                        black_box(&out);
                    }
                }
                4 => {
                    for &t in &times {
                        black_box(actor.sample(t)?);
                    }
                }
                _ => unreachable!(),
            }
            let us = start.elapsed().as_secs_f64() * 1e6 / (n as f64);
            if k >= 5 {
                stats[order].push(us);
            }
        }
    }
    print!(
        "{}\t{}\t{}\t{}\t{:.1}",
        path.file_stem().unwrap().to_string_lossy(),
        motion,
        n,
        doc.mesh_order().len(),
        draws as f64 / n as f64
    );
    eprintln!("{}", serde_json::to_string(&stats).unwrap());
    for t in &mut stats {
        t.sort_by(f64::total_cmp);
        print!("\t{:.3}", (t[14] + t[15]) / 2.);
    }
    let mut values: [Vec<f64>; 8] = Default::default();
    for _ in 0..10 {
        for s in &samples {
            let mut timings = zipzi_core::evaluation::EvaluationTimings::default();
            fe.evaluate_with_pose_capture(
                doc,
                &preview,
                &mut out,
                false,
                s.pose(None),
                Some(&mut timings),
                None,
                None,
            )
            .into_result()?;
            for (v, t) in values.iter_mut().zip([
                timings.preflight,
                timings.parameters,
                timings.selections,
                timings.parts,
                timings.transforms,
                timings.meshes,
                timings.glue,
                timings.render,
            ]) {
                v.push(t.as_secs_f64() * 1e6);
            }
            black_box(&out);
        }
    }
    for t in &mut values {
        t.sort_by(f64::total_cmp);
        print!("\t{:.3}", t[t.len() / 2]);
    }
    println!();
    Ok(())
}
fn main() {
    println!("name\tmotion\tn\tmesh_count\tvisible\tpreview_owned_us\tpreview_reuse_us\tskeletal_plus_core_us\tcore_presampled_us\tcompact_us\tpreflight\tparams\tselections\tparts\ttransforms\tmeshes_us\tglue\trender");
    let mut args = std::env::args().skip(1).peekable();
    assert!(args.peek().is_some(), "expected pairs of MODEL MOTION");
    while let Some(path) = args.next() {
        measure(&path, &args.next().expect("expected motion name or -")).unwrap();
    }
}
