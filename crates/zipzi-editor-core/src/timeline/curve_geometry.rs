use super::*;
use zipzi_animation::{
    CompiledCurve, CompiledSegment, motion_frame_step_boundary, sample_motion_curve,
};
use zipzi_core::document::{MotionFrameStep, MotionPoint};

impl TimelineProjection {
    /// Visible sample-and-hold geometry. Grid lookup is logarithmic in time;
    /// subpixel steps are coalesced to a bounded number of visible edges.
    /// These points never enter the key list or editing hit targets.
    pub fn frame_step_points(
        &self,
        track: &TimelineTrack,
        index: usize,
        left: f32,
        right: f32,
        max_boundaries: usize,
    ) -> Option<Vec<MotionPoint>> {
        frame_step_points(
            track.curve()?,
            self.restricted_beziers,
            index,
            left,
            right,
            max_boundaries,
        )
    }
}

fn frame_step_points(
    curve: &CompiledCurve,
    restricted: bool,
    index: usize,
    left: f32,
    right: f32,
    max_boundaries: usize,
) -> Option<Vec<MotionPoint>> {
    let MotionFrameStep::EveryFrames { frames: 2.. } = curve.frame_step(index) else {
        return None;
    };
    let MotionFrameStep::EveryFrames { frames } = curve.frame_step(index) else {
        unreachable!()
    };
    if matches!(
        curve.segments[index],
        CompiledSegment::Stepped { .. } | CompiledSegment::InverseStepped { .. }
    ) {
        return None;
    }
    let origin = if index == 0 {
        curve.initial
    } else {
        curve.segments[index - 1].end()
    }
    .time;
    let boundary =
        |q| motion_frame_step_boundary(origin, curve.fps(), frames, q).unwrap_or(f32::INFINITY);
    let lower = |time: f32, inclusive: bool| {
        let (mut lo, mut hi) = (0_u64, (1_u64 << 53) - 1);
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let t = boundary(mid);
            if t < time || (!inclusive && t == time) {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }
        lo
    };
    let first = lower(left, false);
    let end = lower(right, true);
    let stride = (end.saturating_sub(first))
        .div_ceil(max_boundaries.clamp(1, 16384) as u64)
        .max(1);
    let sample = |time| sample_motion_curve(curve, time, restricted);
    let mut points = vec![MotionPoint {
        time: left,
        value: sample(left),
    }];
    let mut q = first;
    while q < end {
        let time = boundary(q);
        let previous = *points.last().unwrap();
        if time > previous.time && time < right {
            points.push(MotionPoint {
                time,
                value: previous.value,
            });
            points.push(MotionPoint {
                time,
                value: sample(time),
            });
        }
        q += stride;
    }
    points.push(MotionPoint {
        time: right,
        value: points.last().unwrap().value,
    });
    // Exact right boundaries still follow the outgoing source interval.
    points.push(MotionPoint {
        time: right,
        value: sample(right),
    });
    Some(points)
}

/// Shared, clipped path for authored tracks and function argument curves.
/// Keep discontinuities explicit and sample Beziers with the runtime evaluator.
pub fn curve_path(
    curve: &CompiledCurve,
    restricted: bool,
    range: (f64, f64),
    width: f32,
) -> Vec<MotionPoint> {
    let (start, end) = (range.0 as f32, range.1 as f32);
    let start = if curve.sample(start, restricted).is_some() {
        start
    } else {
        curve.initial.time
    };
    if start > end {
        return vec![];
    }
    let sample = |time| MotionPoint {
        time,
        value: sample_motion_curve(curve, time, restricted),
    };
    let mut points = vec![sample(start)];
    let first = curve.segment_index(start).saturating_sub(1);
    for (i, segment) in curve.segments.iter().enumerate().skip(first) {
        let a = if i == 0 {
            curve.initial
        } else {
            curve.segments[i - 1].end()
        };
        let b = segment.end();
        if a.time > end {
            break;
        }
        if b.time < start {
            continue;
        }
        let left = a.time.max(start);
        let right = b.time.min(end);
        let pixels = (width * ((right - left) as f64 / (range.1 - range.0)) as f32)
            .max(1.)
            .min(width.max(1.));
        if let Some(steps) =
            frame_step_points(curve, restricted, i, left, right, pixels.ceil() as usize)
        {
            points.extend(steps);
            continue;
        }
        match segment {
            CompiledSegment::Stepped { .. } => {
                points.push(MotionPoint {
                    time: left,
                    value: a.value,
                });
                points.push(MotionPoint {
                    time: right,
                    value: a.value,
                });
                if b.time <= end {
                    points.push(b);
                }
            }
            CompiledSegment::InverseStepped { .. } => {
                if a.time >= start {
                    points.push(a);
                }
                points.push(MotionPoint {
                    time: left,
                    value: b.value,
                });
                points.push(MotionPoint {
                    time: right,
                    value: b.value,
                });
            }
            CompiledSegment::Linear { .. } => points.extend([sample(left), sample(right)]),
            CompiledSegment::Bezier { .. } => {
                let n = (pixels * 0.5).ceil().max(2.) as usize;
                points.extend((0..=n).map(|j| sample(left + (right - left) * j as f32 / n as f32)));
            }
        }
    }
    points.push(sample(end));
    points
}
