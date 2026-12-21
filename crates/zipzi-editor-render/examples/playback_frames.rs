//! Offscreen Editor playback probe. CPU submission, device completion and
//! validation readback are separate. Never include readback in frame timings.
use anyhow::{Context, Result, ensure};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use zipzi_editor_core::{
    AnimationEvaluator, AnimationPreviewMode, Document, Editor, LayoutTemplate, MotionSelection,
    ViewportId, ViewportMetrics, ViewportTransform,
};
use zipzi_editor_render::{WgpuSceneRenderer, WgpuTargetConfig};

fn main() -> Result<()> {
    let path = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .context("expected a native project path")?,
    )
    .canonicalize()?;
    let doc = Document::open(&path)?;
    let model = doc.skeletal_document();
    let clip_id = model.motion_order().first().context("no motion")?.clone();
    let duration = model.motion(&clip_id).unwrap().duration;
    let mut editor = Editor::from_document(doc);
    editor.set_workspace(LayoutTemplate::Modeling)?;
    for kind in LayoutTemplate::ALL {
        editor.register_primary_viewport(ViewportId::new(), kind)?;
    }
    let metrics = ViewportMetrics {
        width: 640.,
        height: 480.,
        scale_factor: 1.,
    };
    editor.set_canvas_metrics(metrics);
    let id = editor.active_id().unwrap();
    editor.enter_setup(id)?;
    let view = editor.preview()?.view;
    let transform = ViewportTransform::new(metrics, view).unwrap();
    let motion = MotionSelection {
        clip_id,
        entry: None,
    };
    editor.select_motion(id, motion.clone())?;
    let config = WgpuTargetConfig {
        width: 640,
        height: 480,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer = WgpuSceneRenderer::new(config)?;
    let mut reference = WgpuSceneRenderer::new(config)?;
    let mut evaluator = AnimationEvaluator::default();
    println!("mode,tick,evaluate_us,submit_us,complete_us,vertices,vertex_bytes,index_bytes");
    for mode in [AnimationPreviewMode::Editing, AnimationPreviewMode::Result] {
        editor.set_animation_preview_mode(id, mode)?;
        let mut playback = None;
        let mut seen = false;
        let mut compared_bones = 0;
        let mut drawn = false;
        for tick in (0..=60).chain([7, 0]) {
            let time = (tick as f32 / 60.).min(duration);
            editor.seek_timeline(id, time)?;
            let request = editor
                .animation_request()
                .context("missing animation request")?;
            ensure!(
                request.expressions.is_empty()
                    && request.function.is_none()
                    && request.clip_filter.is_none(),
                "expected unfiltered playback"
            );
            if playback.is_none() {
                playback = Some(
                    request
                        .source
                        .playback(&motion, mode, request.motion_fades)?,
                );
            }
            let start = Instant::now();
            let sample = playback.as_mut().unwrap().sample(request.identity.time)?;
            let vertices = sample.view.positions().len();
            drawn |= vertices > 0;
            let evaluate = start.elapsed();
            let frame = renderer.submit_playback(config, sample, transform)?;
            let submit = start.elapsed();
            renderer.context().device().poll(wgpu::PollType::Wait {
                submission_index: Some(frame.submission),
                timeout: Some(Duration::from_secs(30)),
            })?;
            let complete = start.elapsed();
            let stats = renderer.last_frame_stats();
            println!(
                "{mode:?},{tick},{},{},{},{vertices},{},{}",
                evaluate.as_micros(),
                (submit - evaluate).as_micros(),
                complete.as_micros(),
                stats.vertex_upload_bytes,
                stats.index_upload_bytes
            );
            if tick % 10 == 0 || tick == 7 {
                let target = evaluator.evaluate(&request, |_, _| true)?;
                if let Some(rig) = target.model.rig() {
                    let worlds = playback.as_ref().unwrap().worlds();
                    ensure!(worlds.len() == rig.bones.len(), "skeleton layout mismatch");
                    for (bone, world) in rig.bones.iter().zip(worlds) {
                        if let Some(expected) = target
                            .geometry
                            .as_ref()
                            .and_then(|g| g.bone_world(&bone.id))
                        {
                            ensure!(
                                expected == *world,
                                "{mode:?} tick {tick}, bone {}",
                                bone.name
                            );
                            compared_bones += 1;
                        }
                    }
                }
                let full = reference.submit_transformed(config, &target.scene, transform)?;
                let a = renderer.read_straight_bgra8(&frame.image)?;
                let b = reference.read_straight_bgra8(&full.image)?;
                seen |= b.chunks_exact(4).any(|pixel| pixel[3] != 0);
                let delta = a
                    .iter()
                    .zip(&b)
                    .map(|(a, b)| a.abs_diff(*b))
                    .max()
                    .unwrap_or(0);
                ensure!(
                    a.len() == b.len() && delta <= 1,
                    "{mode:?} tick {tick}, maximum channel delta {delta}"
                );
            }
        }
        ensure!(
            seen || (!drawn && compared_bones > 0),
            "neither visible pixels nor a skeleton in {mode:?}"
        );
        eprintln!("{mode:?} compared {compared_bones} bone transforms, visible pixels {seen}");
    }
    Ok(())
}
