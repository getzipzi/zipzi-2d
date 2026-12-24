//! Stateless motion curve sampling. Queue state and fades are separate.
/// Recognize exact authoring frame times and their stored f32 representation.
pub fn represented_timeline_frame(time: f64, fps: f32) -> Option<f64> {
    let fps = f64::from(fps);
    let frame = (time * fps).round();
    let grid_time = frame / fps;
    (time == grid_time || time == f64::from(grid_time as f32)).then_some(frame)
}

/// Local seeks for canonical replay of one clip scheduled at absolute zero.
/// Activation occurs on the first 60 Hz step; use the SDK's returned loop index.
pub fn canonical_motion_seek_time(
    clip: &zipzi_core::document::MotionClipView,
    loop_index: u64,
    local: f32,
) -> Result<f32, crate::AnimationError> {
    let period = clip.playback_period();
    if !local.is_finite() || local < 0. || local > period || (!clip.looping && loop_index != 0) {
        return Err(crate::AnimationError::InvalidTime);
    }
    if loop_index == 0 && local == 0. {
        return Ok(0.);
    }
    // Invert the replay clock in ticks when possible. Adding one frame to
    // an already rounded local time can otherwise seek to an adjacent float.
    use crate::replay::canonical_tick;
    let origin_ticks = if loop_index == 0 {
        Some(1.)
    } else {
        canonical_tick(period).map(|n| f64::from(n) * loop_index as f64 + 1.)
    };
    let mut time = match (origin_ticks, canonical_tick(local)) {
        (Some(origin), Some(tick)) => ((origin + f64::from(tick)) / 60.) as f32,
        _ => (f64::from(period) * loop_index as f64 + f64::from(local) + 1. / 60.) as f32,
    };
    // An exact seam belongs to the preceding SDK cycle. A preview seek to the
    // next cycle's zero uses the next representable clock value, never a key edit.
    if loop_index > 0 && local == 0. {
        time = time.next_up();
    }
    if !time.is_finite() || time * 60. > 1_000_000. {
        return Err(crate::AnimationError::SeekLimit);
    }
    Ok(time)
}
