use zipzi_contract::{
    document::{MotionCurve, MotionPoint, MotionSegment},
    skeleton,
};
/// Interpolate along one forward edge of the skeletal playback polyline.
pub fn sample_scalar_edge(left: MotionPoint, right: MotionPoint, time: f32) -> f32 {
    left.value + (right.value - left.value) * ((time - left.time) / (right.time - left.time))
}

/// Resolve a discrete sequence without starting another player.
pub fn sequence_frame(count: usize, keys: &[skeleton::SequenceKey], time: f32) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let i = keys.partition_point(|k| k.time <= time).checked_sub(1)?;
    let k = &keys[i];
    use skeleton::SequenceMode::*;
    let steps = if k.mode == Hold || k.delay == 0. {
        0
    } else {
        ((time - k.time) / k.delay + 0.00001).floor() as usize
    };
    let n = k.index.saturating_add(steps);
    Some(match k.mode {
        Hold | Once => n.min(count - 1),
        OnceReverse => count - 1 - n.min(count - 1),
        Loop => n % count,
        LoopReverse => count - 1 - n % count,
        Pingpong | PingpongReverse if count == 1 => 0,
        Pingpong | PingpongReverse => {
            let period = 2 * (count - 1);
            let pos = (n % period
                + if k.mode == PingpongReverse {
                    count - 1
                } else {
                    0
                })
                % period;
            pos.min(period - pos)
        }
    })
}

use skeleton::ScalarCurve;
/// Sample a stored skeletal scalar curve, using the caller's baseline before its first key.
pub fn sample_scalar_curve(curve: &ScalarCurve, time: f32, before_first: f32) -> f32 {
    sample_scalar(curve.initial, &curve.segments, time).unwrap_or(before_first)
}

/// Pre-expanded game segments and authored segments use the same search and interpolation.
pub trait ScalarInterval {
    fn end(&self) -> MotionPoint;
    fn stepped(&self) -> bool;
    fn cubic(&self) -> Option<[MotionPoint; 2]>;
    fn interior(&self, start: MotionPoint) -> impl Iterator<Item = MotionPoint> + '_;
}
/// Sample validated Spine intervals directly from a Function curve. No temporary
/// scalar track or sorted copy of the control polygon is needed.
impl ScalarInterval for MotionSegment {
    fn cubic(&self) -> Option<[MotionPoint; 2]> {
        match self.curve {
            MotionCurve::Bezier {
                control1, control2, ..
            } => Some([control1, control2]),
            _ => None,
        }
    }
    fn end(&self) -> MotionPoint {
        self.end.point()
    }

    fn stepped(&self) -> bool {
        matches!(
            self.curve,
            MotionCurve::Stepped {} | MotionCurve::Sampled { stepped: true, .. }
        )
    }

    fn interior(&self, start: MotionPoint) -> impl Iterator<Item = MotionPoint> + '_ {
        let end = self.end.point();
        let (handles, points): (_, &[MotionPoint]) = match &self.curve {
            MotionCurve::UniformCubic {
                control1, control2, ..
            } => (Some([*control1, *control2]), &[]),
            MotionCurve::Sampled { interior, .. } => (None, interior),
            _ => (None, &[]),
        };
        handles
            .into_iter()
            .flat_map(move |pair| skeleton::spine_bezier_samples(start, pair, end))
            .chain(points.iter().copied())
    }
}

impl ScalarInterval for skeleton::ScalarSegment {
    fn cubic(&self) -> Option<[MotionPoint; 2]> {
        self.spine_bezier.filter(|_| self.continuous)
    }
    fn end(&self) -> MotionPoint {
        self.end
    }
    fn stepped(&self) -> bool {
        self.stepped
    }
    fn interior(&self, start: MotionPoint) -> impl Iterator<Item = MotionPoint> + '_ {
        self.samples(start)
    }
}
#[inline]
pub fn sample_scalar<S: ScalarInterval>(
    initial: MotionPoint,
    segments: &[S],
    time: f32,
) -> Option<f32> {
    if time < initial.time {
        return None;
    }
    let index = segments.partition_point(|s| s.end().time <= time);
    let start = index.checked_sub(1).map_or(initial, |n| segments[n].end());
    let Some(segment) = segments.get(index) else {
        return Some(start.value);
    };
    if segment.stepped() {
        return Some(start.value);
    }
    if let Some([control1, control2]) = segment.cubic() {
        return Some(crate::motion::sample_motion_segment(
            start,
            &crate::motion::CompiledSegment::Bezier {
                control1,
                control2,
                end: segment.end(),
            },
            time,
            false,
        ));
    }
    Some(sample_polyline(
        start,
        segment.end(),
        segment.interior(start),
        time,
    ))
}

pub(crate) fn sample_polyline(
    start: MotionPoint,
    end: MotionPoint,
    interior: impl Iterator<Item = MotionPoint>,
    time: f32,
) -> f32 {
    let mut left = start;
    for right in interior.chain(std::iter::once(end)) {
        if right.time >= time && right.time > left.time {
            return sample_scalar_edge(left, right, time);
        }
        left = right;
    }
    end.value
}

pub fn at<K>(keys: &[K], time: f32, key_time: impl Fn(&K) -> f32) -> Option<usize> {
    keys.partition_point(|k| key_time(k) <= time).checked_sub(1)
}
