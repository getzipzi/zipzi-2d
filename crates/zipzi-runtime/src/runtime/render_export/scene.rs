use super::*;
use zipzi_animation::{MotionEditingPreview, MotionPreview};
use zipzi_contract::kernel_tasks::SampleInput;
use zipzi_observe::{ModelRoi, Observer, PreparedObservationTextures, RenderRequest, SceneFrame};

enum Player<'a> {
    Clip {
        clip: &'a zipzi_core::document::MotionClipView,
        preview: Box<MotionEditingPreview>,
    },
    Playback(Box<MotionPreview>),
}

pub(super) struct Evaluator<'a> {
    snapshot: &'a SourcedSnapshot,
    player: Player<'a>,
    hidden: std::collections::HashSet<&'a str>,
}

impl<'a> Evaluator<'a> {
    pub fn new(snapshot: &'a SourcedSnapshot, scene: &RenderScene) -> Result<Self> {
        let player = match scene {
            RenderScene::Clip { clip } => Player::Clip {
                clip: snapshot
                    .snapshot
                    .document()
                    .motion(clip)
                    .ok_or_else(|| error("MISSING_MOTION", clip))?,
                preview: Box::new(MotionEditingPreview::new(snapshot.snapshot.document())),
            },
            RenderScene::Playback {
                motions,
                expressions,
                inputs,
                physics,
                stabilized_start,
            } => {
                let playback = tasks::preview(
                    snapshot,
                    &SampleInput::Animation {
                        times: vec![],
                        motions: motions.clone(),
                        expressions: expressions.clone(),
                        inputs: inputs.clone(),
                        physics: *physics,
                        stabilized_start: *stabilized_start,
                    },
                )?
                .expect("playback input");
                tasks::check_animation_expansion(Some(&playback), BASE_WORKSPACE)?;
                Player::Playback(Box::new(playback))
            }
        };
        let hidden = snapshot.snapshot.document().editor_hidden_drawables();
        Ok(Self {
            snapshot,
            player,
            hidden,
        })
    }

    pub fn capture(&mut self, seconds: f64, cancel: &Cancellation) -> Result<SceneFrame<'a>> {
        cancel.check()?;
        let seconds = seconds as f32;
        let capture = match &mut self.player {
            Player::Clip { clip, preview } => SceneFrame::capture_clip_pose(
                self.snapshot,
                preview,
                &clip.id,
                seconds.min(clip.duration),
            ),
            Player::Playback(preview) => {
                let advanced =
                    preview.advance_to_with_progress(seconds, |_, _| !cancel.is_cancelled());
                cancel.check()?;
                advanced.map_err(|e| error("ANIMATION_EVALUATION", &e.to_string()))?;
                SceneFrame::capture_playback(self.snapshot, preview)
            }
        };
        let mut pose = capture.map_err(tasks::observation_error)?;
        pose.hide_drawables(&self.hidden);
        Ok(pose)
    }
}

pub(super) const BOUNDS_EDGE: u32 = 768;

const EMPTY_BOUNDS: ModelRoi = ModelRoi {
    x0: f32::INFINITY,
    y0: f32::INFINITY,
    x1: f32::NEG_INFINITY,
    y1: f32::NEG_INFINITY,
};

pub(super) fn content_bounds(
    evaluator: &mut Evaluator<'_>,
    schedule: &Schedule,
    observer: &mut Observer,
    textures: &PreparedObservationTextures,
    cancel: &Cancellation,
) -> Result<ModelRoi> {
    let mut bounds = EMPTY_BOUNDS;
    let mut geometry_union = EMPTY_BOUNDS;
    let control = cancel.conversion_control();
    for index in 0..schedule.time.frame_count {
        let pose = evaluator.capture(schedule.sample_seconds(index), cancel)?;
        // The mesh bounds only locate the measuring surface. Read composited
        // alpha so transparent texture margins, masks and clipping are respected.
        let mut geometry = EMPTY_BOUNDS;
        pose.extend_visible_bounds(&mut geometry);
        if geometry.x0 >= geometry.x1 || geometry.y0 >= geometry.y1 {
            continue;
        }
        geometry_union.x0 = geometry_union.x0.min(geometry.x0);
        geometry_union.y0 = geometry_union.y0.min(geometry.y0);
        geometry_union.x1 = geometry_union.x1.max(geometry.x1);
        geometry_union.y1 = geometry_union.y1.max(geometry.y1);
        let request = surface(BOUNDS_EDGE, BOUNDS_EDGE, geometry);
        let mapping = request.mapping().map_err(tasks::observation_error)?;
        let rgba = observer
            .render_scene(&pose, textures, &request, &control)
            .map_err(tasks::observation_error)?;
        let [left, top, right, bottom] = alpha_bounds(&rgba, BOUNDS_EDGE);
        if left >= right || top >= bottom {
            continue;
        }
        // Expand one sample on each side to allow for raster rounding and
        // different texture filtering at the final output size.
        let (x, y) = mapping.offset;
        let scale = mapping.scale;
        bounds.x0 = bounds
            .x0
            .min(((left as f32 - 1. - x) / scale).max(geometry.x0));
        bounds.y0 = bounds
            .y0
            .min(((y - bottom as f32 - 1.) / scale).max(geometry.y0));
        bounds.x1 = bounds
            .x1
            .max(((right as f32 + 1. - x) / scale).min(geometry.x1));
        bounds.y1 = bounds
            .y1
            .max(((y - top as f32 + 1.) / scale).min(geometry.y1));
    }
    if bounds.x0 < bounds.x1 && bounds.y0 < bounds.y1 {
        return Ok(bounds);
    }
    // Keep exports of transparent frames possible when a camera can be placed
    // using the existing geometry, even if the measurement found no coverage.
    if geometry_union.x0 < geometry_union.x1 && geometry_union.y0 < geometry_union.y1 {
        return Ok(geometry_union);
    }
    Err(error(
        "EMPTY_VIEW",
        "No drawable bounds in the export range. Choose a range with visible content.",
    ))
}

fn alpha_bounds(rgba: &[u8], width: u32) -> [u32; 4] {
    let mut bounds = [width, u32::MAX, 0, 0];
    for (y, row) in rgba.chunks_exact(width as usize * 4).enumerate() {
        let Some(left) = row.chunks_exact(4).position(|pixel| pixel[3] != 0) else {
            continue;
        };
        let right = row
            .chunks_exact(4)
            .rposition(|pixel| pixel[3] != 0)
            .unwrap();
        bounds[0] = bounds[0].min(left as u32);
        bounds[1] = bounds[1].min(y as u32);
        bounds[2] = bounds[2].max(right as u32 + 1);
        bounds[3] = y as u32 + 1;
    }
    bounds
}

fn density_axis(min: &mut f32, max: &mut f32, density: f32, align: u32) -> Result<u32> {
    let extent = f64::from(*max) - f64::from(*min);
    let density = f64::from(density);
    let alignment = f64::from(align);
    let size = (extent * density / alignment).ceil() * alignment;
    if !size.is_finite() || size <= 0. || size > f64::from(u32::MAX) {
        return Err(error(
            "INVALID_VIEW",
            "Pixel density or view yields an invalid size",
        ));
    }
    // Preserve the requested scale by adding the rounded fraction of a pixel
    // (up to two for video) to the camera instead of stretching the artwork.
    let inset = (size / density - extent) * 0.5;
    *min = (f64::from(*min) - inset) as f32;
    *max = (f64::from(*max) + inset) as f32;
    Ok(size as u32)
}

pub(super) fn view(
    settings: &RenderSettings,
    output: &RenderOutput,
    auto_bounds: Option<ModelRoi>,
) -> Result<RenderRequest> {
    let mut roi = match settings.framing {
        RenderFraming::FixedRoi {
            rect: [x0, y0, x1, y1],
        }
        | RenderFraming::CropRoi {
            rect: [x0, y0, x1, y1],
        } => ModelRoi { x0, y0, x1, y1 },
        RenderFraming::AutoFit { padding_model } => {
            if !padding_model.is_finite() || padding_model < 0. {
                return Err(error(
                    "INVALID_VIEW",
                    "Auto-fit padding must be finite and nonnegative",
                ));
            }
            let bounds = auto_bounds.expect("resolved alpha bounds");
            ModelRoi {
                x0: bounds.x0 - padding_model,
                y0: bounds.y0 - padding_model,
                x1: bounds.x1 + padding_model,
                y1: bounds.y1 + padding_model,
            }
        }
    };
    let (width, height) = match settings.size {
        RenderSize::Pixels { width, height } => (width, height),
        RenderSize::Density { pixels_per_unit } => {
            if !pixels_per_unit.is_finite() || pixels_per_unit <= 0. {
                return Err(error(
                    "INVALID_VIEW",
                    "Pixel density must be positive and finite",
                ));
            }
            let align = if matches!(output, RenderOutput::Movie { .. }) {
                2
            } else {
                1
            };
            (
                density_axis(&mut roi.x0, &mut roi.x1, pixels_per_unit, align)?,
                density_axis(&mut roi.y0, &mut roi.y1, pixels_per_unit, align)?,
            )
        }
    };
    if matches!(settings.framing, RenderFraming::CropRoi { .. }) && width > 0 && height > 0 {
        let width_model = f64::from(roi.x1) - f64::from(roi.x0);
        let height_model = f64::from(roi.y1) - f64::from(roi.y0);
        if width_model > 0. && height_model > 0. {
            let aspect = f64::from(width) / f64::from(height);
            let inset_x = ((width_model - height_model * aspect).max(0.) / 2.) as f32;
            let inset_y = ((height_model - width_model / aspect).max(0.) / 2.) as f32;
            roi.x0 += inset_x;
            roi.x1 -= inset_x;
            roi.y0 += inset_y;
            roi.y1 -= inset_y;
        }
    }
    Ok(surface(width, height, roi))
}

pub(super) fn surface(width: u32, height: u32, roi: ModelRoi) -> RenderRequest {
    RenderRequest {
        width,
        height,
        roi,
        padding_model: 0.,
        topology: None,
        quality: false,
        skin_weights: None,
        bones: None,
        diagnostics: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn movie_density_rounds_up_to_even_dimensions_at_the_requested_scale() {
        let settings = RenderSettings {
            fps: RenderRate { num: 30, den: 1 },
            range: RenderRange::FullClip { cycles: 1 },
            framing: RenderFraming::FixedRoi {
                rect: [0., 0., 321., 241.],
            },
            size: RenderSize::Density {
                pixels_per_unit: 1.,
            },
            textures: Default::default(),
            exact_loop: false,
        };
        let movie = RenderOutput::Movie {
            codec: RenderCodec::H264,
            quality: RenderQuality::High,
            bitrate: None,
            background: [0; 3],
        };
        let video = view(&settings, &movie, None).unwrap();
        assert_eq!((video.width, video.height), (322, 242));
        assert_eq!(video.mapping().unwrap().scale, 1.);
        assert_eq!(video.roi.x0, -0.5);
        assert_eq!(video.roi.y1, 241.5);
        let png = view(&settings, &RenderOutput::Frames { background: None }, None).unwrap();
        assert_eq!((png.width, png.height), (321, 241));
        assert_eq!(png.mapping().unwrap().scale, 1.);
    }
}
