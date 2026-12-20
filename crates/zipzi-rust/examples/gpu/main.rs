//! cargo run --release --features gpu -p zipzi-rust --example gpu -- FILE [MOTION|-] [COUNTS] [PNG]
mod grid;
use grid::Grid;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use zipzi_rust::{
    gpu::{Batch, Skinning, WgpuContext},
    Model, RigClip,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const SIZE: [u32; 2] = [1280, 720];
const MODES: [Skinning; 3] = [Skinning::Cpu, Skinning::Compute, Skinning::Vertex];

fn validate(ctx: &WgpuContext, clip: &RigClip) -> Result<([f32; 4], Value)> {
    // Same consecutive 60 Hz steps as the CPU benchmark, plus time zero,
    // both endpoints and two off-grid samples, in one dispatch.
    let count = (((clip.duration() * 60.).ceil() as usize).saturating_sub(1)).min(60);
    let mut times = vec![0.];
    for _ in 0..count {
        times.push((times.last().unwrap() + 1. / 60_f32).min(clip.duration()));
    }
    times.extend([
        clip.duration(),
        clip.duration() * 0.387,
        clip.duration() * 0.721,
    ]);
    let mut batch = Batch::new(ctx.device(), clip, times.len())?;
    let mut encoder = ctx.device().create_command_encoder(&Default::default());
    batch.encode(ctx.queue(), &mut encoder, &times, Skinning::Compute)?;
    ctx.queue().submit([encoder.finish()]);
    let xy = batch.readback(ctx.device(), ctx.queue())?;
    let parts: Vec<_> = batch.parts().collect();
    let mut cpu = clip.player();
    let mut max_error = 0_f32;
    let mut vertices = 0;
    let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
    for (actor, &t) in times.iter().enumerate() {
        let f = cpu.sample(t)?;
        let draws = batch.draws(actor);
        assert_eq!(draws.len(), f.draws().len());
        for (cmd, expected) in draws.iter().zip(f.draws()) {
            let part = &parts[cmd.part];
            assert_eq!((part.mesh, part.texture), (expected.mesh, expected.texture));
            assert_eq!(part.uvs, expected.uvs);
            assert_eq!(part.indices, expected.indices);
            assert_eq!(cmd.appearance, expected.appearance);
            assert_eq!(cmd.dark, expected.dark_color);
            let actual = &xy[actor * batch.stride()..][part.vertices.clone()];
            assert_eq!(actual.len(), expected.positions.len());
            for (p, q) in actual.iter().zip(expected.positions) {
                let error = (q.x - p[0]).hypot(q.y - p[1]);
                if !error.is_finite() || error > 0.001 + q.x.hypot(q.y) * 1e-5 {
                    return Err(format!(
                        "vertex mismatch at t={t} on mesh {}: {p:?} vs {q:?}",
                        part.mesh
                    )
                    .into());
                }
                max_error = max_error.max(error);
                vertices += 1;
                bounds[0] = bounds[0].min(q.x);
                bounds[1] = bounds[1].min(q.y);
                bounds[2] = bounds[2].max(q.x);
                bounds[3] = bounds[3].max(q.y);
            }
        }
    }
    if vertices == 0 {
        return Err("no visible vertices".into());
    }
    Ok((
        bounds,
        json!({"samples":times.len(),"checked_vertices":vertices,"max_distance":max_error}),
    ))
}

fn times(t: &mut [f32], frame: usize, duration: f32) {
    let n = t.len() as f32;
    for (i, v) in t.iter_mut().enumerate() {
        *v = if duration == 0. {
            0.
        } else {
            (i as f32 / n * duration + frame as f32 / 60.) % duration
        };
    }
}

struct Scene<'a> {
    ctx: &'a WgpuContext,
    batch: Batch,
    grid: Grid,
    times: Vec<f32>,
}

impl Scene<'_> {
    fn frame(&mut self, frame: usize, mode: Skinning) -> Result<(usize, usize)> {
        times(&mut self.times, frame, self.batch.clip().duration());
        let mut encoder = self
            .ctx
            .device()
            .create_command_encoder(&Default::default());
        let bytes = self
            .batch
            .encode(self.ctx.queue(), &mut encoder, &self.times, mode)?;
        let draws = self.grid.draw(&self.batch, self.ctx.queue(), &mut encoder);
        self.ctx.queue().submit([encoder.finish()]);
        Ok((bytes, draws))
    }

    fn pixels(&mut self, mode: Skinning, png: Option<&str>) -> Result<Value> {
        self.frame(3, Skinning::Cpu)?;
        let cpu = self.ctx.read_rgba8(&self.grid.target)?;
        let (_, calls) = self.frame(3, mode)?;
        let gpu = self.ctx.read_rgba8(&self.grid.target)?;
        let mut changed = 0;
        let mut coverage = 0;
        let mut total = 0_u64;
        for (a, b) in cpu.as_chunks::<4>().0.iter().zip(gpu.as_chunks::<4>().0) {
            if a[3] != 0 || b[3] != 0 {
                coverage += 1;
            }
            if a.iter().zip(b).any(|(x, y)| x.abs_diff(*y) > 3) {
                changed += 1;
            }
            total += a
                .iter()
                .zip(b)
                .map(|(x, y)| u64::from(x.abs_diff(*y)))
                .sum::<u64>();
        }
        if coverage == 0 || changed > coverage / 100 + 2 {
            return Err(format!("pixel parity failed: {changed}/{coverage}").into());
        }
        if let Some(file) = png {
            let mut pixels = gpu;
            for p in pixels.as_chunks_mut::<4>().0 {
                let a = u32::from(p[3]);
                for c in &mut p[..3] {
                    *c = (u32::from(*c) * 255 + a / 2)
                        .checked_div(a)
                        .unwrap_or(0)
                        .min(255) as u8;
                }
            }
            let mut encoder = png::Encoder::new(
                std::io::BufWriter::new(std::fs::File::create_new(file)?),
                SIZE[0],
                SIZE[1],
            );
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder.write_header()?.write_image_data(&pixels)?;
        }
        Ok(
            json!({"draw_calls":calls,"covered":coverage,"pixels_over_3":changed,"mean_channel_error":total as f64/cpu.len() as f64}),
        )
    }

    fn measure(
        &mut self,
        mode: Skinning,
        first: usize,
        frames: usize,
    ) -> Result<(f64, f64, usize)> {
        let start = Instant::now();
        let mut bytes = 0;
        for frame in first..first + frames {
            bytes = self.frame(frame, mode)?.0;
        }
        let submit = start.elapsed();
        self.ctx.device().poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(30)),
        })?;
        let per_frame = 1e6 / frames as f64;
        Ok((
            start.elapsed().as_secs_f64() * per_frame,
            submit.as_secs_f64() * per_frame,
            bytes,
        ))
    }
}

const GROUP: usize = 8;
const TRIALS: usize = 12;
fn run(
    ctx: &WgpuContext,
    clip: &RigClip,
    bounds: [f32; 4],
    count: usize,
    png: Option<&str>,
) -> Result<Value> {
    let batch = Batch::new(ctx.device(), clip, count)?;
    let grid = Grid::new(ctx, &batch, bounds, SIZE)?;
    let mut scene = Scene {
        ctx,
        batch,
        grid,
        times: vec![0.; count],
    };
    let compute_pixels = scene.pixels(Skinning::Compute, None)?;
    let vertex_pixels = scene.pixels(Skinning::Vertex, png)?;
    let mut samples = [vec![], vec![], vec![]];
    let mut submit = [vec![], vec![], vec![]];
    let mut bytes = [0; 3];
    for mode in MODES {
        scene.measure(mode, 0, GROUP)?;
    }
    for trial in 0..TRIALS {
        const ORDERS: [[usize; 3]; 6] = [
            [0, 1, 2],
            [2, 1, 0],
            [1, 2, 0],
            [0, 2, 1],
            [2, 0, 1],
            [1, 0, 2],
        ];
        for i in ORDERS[trial % ORDERS.len()] {
            let (wall, cpu, b) = scene.measure(MODES[i], trial * GROUP, GROUP)?;
            samples[i].push(wall);
            submit[i].push(cpu);
            bytes[i] = b;
        }
    }
    let median = |values: &[f64]| {
        let mut t = values.to_vec();
        t.sort_by(f64::total_cmp);
        (t[(TRIALS - 1) / 2] + t[TRIALS / 2]) / 2.
    };
    let path = |i: usize| json!({"us":median(&samples[i]),"submit_us":median(&submit[i]),"geometry_bytes":bytes[i],"trials_us":samples[i]});
    Ok(
        json!({"actors":count,"compute_pixels":compute_pixels,"vertex_pixels":vertex_pixels,
        "cpu":path(0),"compute":path(1),"vertex":path(2),"compute_speedup":median(&samples[0])/median(&samples[1]),
        "vertex_speedup":median(&samples[0])/median(&samples[2])}),
    )
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let file = PathBuf::from(
        args.next()
            .ok_or("expected FILE [MOTION|-] [COUNTS] [PNG]")?,
    )
    .canonicalize()?;
    let motion = args.next().unwrap_or_else(|| "-".into());
    let counts = args.next().unwrap_or_else(|| "1,16,64,256".into());
    let png = args.next();
    let temp = tempfile::tempdir()?;
    let model = if file.extension().is_some_and(|e| e == "zipzi") {
        Model::open(&file, temp.path())?
    } else {
        Model::import_spine(&file)?
    };
    let doc = model.document();
    let m = if motion == "-" {
        doc.motion_order().first().and_then(|id| doc.motion(id))
    } else {
        doc.motion(&motion)
            .or_else(|| doc.skeletal_motion_by_name(&motion))
    }
    .ok_or("unknown motion")?;
    let clip = model.compile_rig(&m.id)?;
    let ctx = WgpuContext::new()?;
    let (bounds, validation) = validate(&ctx, &clip)?;
    let mut rows = vec![];
    for (i, n) in counts.split(',').enumerate() {
        let row = run(
            &ctx,
            &clip,
            bounds,
            n.parse()?,
            if i == 0 { png.as_deref() } else { None },
        )?;
        eprintln!(
            "{} actors: CPU {:.1} us, compute {:.1} us, vertex {:.1} us",
            n,
            row["cpu"]["us"].as_f64().unwrap(),
            row["compute"]["us"].as_f64().unwrap(),
            row["vertex"]["us"].as_f64().unwrap()
        );
        rows.push(row);
    }
    let result = json!({"gpu":ctx.adapter_name(),"backend":ctx.adapter_backend(),"model":file.file_name().unwrap().to_string_lossy(),"motion":m.name,
        "size":SIZE,"validation":validation,"frames_per_trial":GROUP,"trials":TRIALS,"cases":rows});
    println!("{}", serde_json::to_string_pretty(&result)?);
    Ok(())
}

#[test]
fn sequence_pixels_match_in_both_gpu_paths() -> Result<()> {
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/spine_compat/dating/sequence.json");
    let model = Model::import_spine(&input)?;
    let clip = model.compile_rig(&model.document().motion_order()[0])?;
    let ctx = WgpuContext::new()?;
    let (bounds, _) = validate(&ctx, &clip)?;
    let batch = Batch::new(ctx.device(), &clip, 4)?;
    let grid = Grid::new(&ctx, &batch, bounds, [256, 144])?;
    let mut scene = Scene {
        ctx: &ctx,
        batch,
        grid,
        times: vec![0.; 4],
    };
    scene.pixels(Skinning::Compute, None)?;
    scene.pixels(Skinning::Vertex, None)?;
    assert!(scene.batch.readback(ctx.device(), ctx.queue()).is_err());
    Ok(())
}
