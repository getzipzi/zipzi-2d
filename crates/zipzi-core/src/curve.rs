//! Immutable numeric curves shared by Function sampling and animation playback.
//! Callers own state, playback clocks, target mixing and publication.
mod authoring;
pub mod editing;
use crate::document::MotionCurve;
use crate::document::{MotionPoint, MotionSegment, MotionTrack};
use crate::skeleton::ScalarCurve;
pub use authoring::*;

/// Numeric segments contain no authoring UUIDs or other persistent metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CompiledSegment {
    Linear {
        end: MotionPoint,
    },
    Bezier {
        control1: MotionPoint,
        control2: MotionPoint,
        end: MotionPoint,
    },
    Stepped {
        end: MotionPoint,
    },
    InverseStepped {
        end: MotionPoint,
    },
}

impl CompiledSegment {
    pub fn end(&self) -> MotionPoint {
        match self {
            Self::Linear { end }
            | Self::Bezier { end, .. }
            | Self::Stepped { end }
            | Self::InverseStepped { end } => *end,
        }
    }
}

/// Immutable numeric curve, including the clip FPS needed by segment frame stepping.
#[derive(Debug, Clone)]
pub struct CompiledCurve {
    /// Initial unweighted channel point in seconds.
    pub initial: MotionPoint,
    /// Compiled base curves, with automatic groups resolved to Beziers.
    pub segments: std::sync::Arc<Vec<CompiledSegment>>,
    frame_steps: std::sync::Arc<Vec<zipzi_contract::motion_curve::MotionFrameStep>>,
    fps: f32,
}

impl CompiledCurve {
    /// Construct an unstepped numeric curve without authoring metadata.
    pub fn new(initial: MotionPoint, segments: std::sync::Arc<Vec<CompiledSegment>>) -> Self {
        Self {
            initial,
            segments,
            frame_steps: Default::default(),
            fps: 1.0,
        }
    }

    /// Compile a validated track at its owning clip's FPS. FPS is part of cache
    /// identity even when the underlying segment allocation is unchanged.
    pub fn from_track(track: &MotionTrack, fps: f32) -> Self {
        Self::compile(track.initial.point(), &track.segments, fps)
    }

    /// Compile validated adjacent authored intervals, preserving their order.
    pub fn compile(initial: MotionPoint, source: &[MotionSegment], fps: f32) -> Self {
        let mut segments = Vec::with_capacity(source.len());
        let mut index = 0;
        while index < source.len() {
            if matches!(source[index].curve, MotionCurve::AutoSmooth {}) {
                let mut points = vec![if index == 0 {
                    initial
                } else {
                    source[index - 1].end.point()
                }];
                while index < source.len()
                    && matches!(source[index].curve, MotionCurve::AutoSmooth {})
                {
                    points.push(source[index].end.point());
                    index += 1;
                }
                let group = compile_motion_auto_smooth(&points).expect("validated automatic group");
                segments.extend(group.segments.iter().copied());
            } else {
                let end = source[index].end.point();
                segments.push(match &source[index].curve {
                    MotionCurve::Linear {} => CompiledSegment::Linear { end },
                    MotionCurve::Bezier {
                        control1, control2, ..
                    } => CompiledSegment::Bezier {
                        control1: *control1,
                        control2: *control2,
                        end,
                    },
                    MotionCurve::Stepped {} => CompiledSegment::Stepped { end },
                    MotionCurve::InverseStepped {} => CompiledSegment::InverseStepped { end },
                    MotionCurve::AutoSmooth {} => unreachable!(),
                });
                index += 1;
            }
        }
        Self {
            initial,
            segments: std::sync::Arc::new(segments),
            frame_steps: std::sync::Arc::new(source.iter().map(|s| s.frame_step).collect()),
            fps,
        }
    }

    pub fn fps(&self) -> f32 {
        self.fps
    }

    pub fn frame_step(&self, index: usize) -> zipzi_contract::motion_curve::MotionFrameStep {
        self.frame_steps.get(index).copied().unwrap_or_default()
    }

    /// Locate using unquantized time. Exact keys belong to the outgoing segment.
    pub fn segment_index(&self, time: f32) -> usize {
        self.segments
            .partition_point(|segment| segment.end().time <= time)
    }

    fn segment_at_index(&self, index: usize) -> (MotionPoint, Option<&CompiledSegment>) {
        let start = index
            .checked_sub(1)
            .map_or(self.initial, |i| self.segments[i].end());
        (start, self.segments.get(index))
    }

    /// Resolve using the original, unquantized clip-local time. After the last
    /// key, returns that endpoint and no segment.
    pub fn segment_at(&self, time: f32) -> (MotionPoint, Option<&CompiledSegment>) {
        self.segment_at_index(self.segment_index(time))
    }
}

/// Sample the same four segment kinds used by Cubism MotionBehavior V2.
/// `restricted_beziers` selects the file's time-linear or inverse-time path.
/// `time` is a finite clip-local time in seconds. This low-level sampler assumes
/// validated points; it does not apply looping, fades, parameter clamping or events.
pub fn sample_motion_curve(curve: &CompiledCurve, time: f32, restricted_beziers: bool) -> f32 {
    let index = curve.segment_index(time);
    let (start, segment) = curve.segment_at_index(index);
    segment.map_or(start.value, |segment| {
        let time = motion_frame_step_time(start.time, time, curve.fps, curve.frame_step(index))
            .expect("validated frame-step context");
        sample_motion_segment(start, segment, time, restricted_beziers)
    })
}

/// Sample the continuous underlying curve, for structure edits and optional
/// graph overlays. Endpoint ownership is identical to stepped sampling.
pub fn sample_motion_curve_base(curve: &CompiledCurve, time: f32, restricted_beziers: bool) -> f32 {
    let (start, segment) = curve.segment_at(time);
    segment.map_or(start.value, |segment| {
        sample_motion_segment(start, segment, time, restricted_beziers)
    })
}

/// Evaluate one already selected base segment. Use `CompiledCurve::segment_at`
/// with the original time first; frame stepping may then map the sample time
/// without changing endpoint ownership. Time must precede this segment's end;
/// exact endpoints are resolved by `segment_at`, not the inverse-time solver.
/// Inputs must satisfy curve validation.
pub fn sample_motion_segment(
    start: MotionPoint,
    segment: &CompiledSegment,
    time: f32,
    restricted_beziers: bool,
) -> f32 {
    let end = segment.end();
    match segment {
        CompiledSegment::Linear { .. } => {
            let t = ((f64::from(time) - f64::from(start.time))
                / (f64::from(end.time) - f64::from(start.time)))
            .max(0.0) as f32;
            lerp(start.value, end.value, t)
        }
        CompiledSegment::Bezier {
            control1, control2, ..
        } => {
            let t =
                motion_bezier_parameter(start, *control1, *control2, end, time, restricted_beziers);
            bezier_value(start, *control1, *control2, end, t)
        }
        CompiledSegment::Stepped { .. } => start.value,
        CompiledSegment::InverseStepped { .. } => end.value,
    }
}

/// Runtime inverse-time evaluation, shared by sampling and authoring splits.
/// Monotone time coordinates have one root and use a safeguarded f64 solver.
/// Non-monotone curves retain the imported MotionBehavior V2 Cardano branch.
/// Inputs must be finite and the endpoint times strictly increasing.
pub fn motion_bezier_parameter(
    start: MotionPoint,
    control1: MotionPoint,
    control2: MotionPoint,
    end: MotionPoint,
    time: f32,
    restricted_beziers: bool,
) -> f32 {
    if restricted_beziers {
        ((f64::from(time) - f64::from(start.time)) / (f64::from(end.time) - f64::from(start.time)))
            .max(0.0) as f32
    } else if motion_bezier_time_is_monotonic(start.time, control1.time, control2.time, end.time) {
        monotonic_bezier_parameter(start.time, control1.time, control2.time, end.time, time)
    } else {
        let a = end.time - 3.0 * control2.time + 3.0 * control1.time - start.time;
        let b = 3.0 * control2.time - 6.0 * control1.time + 3.0 * start.time;
        let c = 3.0 * control1.time - 3.0 * start.time;
        cardano_bezier(a, b, c, start.time - time)
    }
}

fn monotonic_bezier_parameter(start: f32, first: f32, second: f32, end: f32, time: f32) -> f32 {
    if time <= start {
        return 0.0;
    }
    if time >= end {
        return 1.0;
    }
    let span = f64::from(end) - f64::from(start);
    let first = (f64::from(first) - f64::from(start)) / span;
    let second = (f64::from(second) - f64::from(start)) / span;
    let target = (f64::from(time) - f64::from(start)) / span;
    let (mut low, mut high) = (0.0, 1.0);
    let mut t = target;
    for _ in 0..48 {
        let u = 1.0 - t;
        let x = 3.0 * u * u * t * first + 3.0 * u * t * t * second + t * t * t;
        if x == target {
            return t as f32;
        }
        if x < target {
            low = t;
        } else {
            high = t;
        }
        let derivative =
            3.0 * u * u * first + 6.0 * u * t * (second - first) + 3.0 * t * t * (1.0 - second);
        let newton = t - (x - target) / derivative;
        let next = if newton > low && newton < high {
            newton
        } else {
            (low + high) / 2.0
        };
        if next as f32 == t as f32 {
            return next as f32;
        }
        t = next;
    }
    t as f32
}

/// Whether the cubic time coordinate is monotone over its whole parameter range.
/// Ordered control times are sufficient but not necessary for this condition.
pub fn motion_bezier_time_is_monotonic(start: f32, first: f32, second: f32, end: f32) -> bool {
    if ![start, first, second, end].into_iter().all(f32::is_finite) || start >= end {
        return false;
    }
    let [s, p, q, e] = [start, first, second, end].map(f64::from);
    let a = -s + 3.0 * p - 3.0 * q + e;
    let b = 2.0 * (s - 2.0 * p + q);
    let c = p - s;
    let derivative = |t: f64| (a * t + b) * t + c;
    let mut minimum = derivative(0.0).min(derivative(1.0));
    if a > 0.0 {
        let t = -b / (2.0 * a);
        if (0.0..1.0).contains(&t) {
            minimum = minimum.min(derivative(t));
        }
    }
    minimum >= 0.0
}

fn lerp(start: f32, end: f32, t: f32) -> f32 {
    (f64::from(start) + (f64::from(end) - f64::from(start)) * f64::from(t)) as f32
}

fn bezier_value(
    start: MotionPoint,
    first: MotionPoint,
    second: MotionPoint,
    end: MotionPoint,
    t: f32,
) -> f32 {
    let a = lerp(start.value, first.value, t);
    let b = lerp(first.value, second.value, t);
    let c = lerp(second.value, end.value, t);
    lerp(lerp(a, b, t), lerp(b, c, t), t)
}

fn quadratic(a: f32, b: f32, c: f32) -> f32 {
    if a.abs() < 0.00001 {
        if b.abs() < 0.00001 {
            -c
        } else {
            -c / b
        }
    } else {
        -(b + (b * b - 4.0 * a * c).sqrt()) / (2.0 * a)
    }
}

fn cardano_bezier(a: f32, b: f32, c: f32, d: f32) -> f32 {
    if a.abs() < 0.00001 {
        return quadratic(b, c, d).clamp(0.0, 1.0);
    }
    let ba = b / a;
    let ca = c / a;
    let da = d / a;
    let p = (3.0 * ca - ba * ba) / 3.0;
    let p3 = p / 3.0;
    let q = (2.0 * ba * ba * ba - 9.0 * ba * ca + 27.0 * da) / 27.0;
    let q2 = q / 2.0;
    let discriminant = q2 * q2 + p3 * p3 * p3;
    let near_center = |root: f32| (root - 0.5).abs() < 0.51;
    if discriminant < 0.0 {
        let r = (-p3 * -p3 * -p3).sqrt();
        let angle = (-q / (2.0 * r)).clamp(-1.0, 1.0).acos();
        let scale = 2.0 * r.cbrt();
        let root1 = scale * (angle / 3.0).cos() - ba / 3.0;
        if near_center(root1) {
            return root1.clamp(0.0, 1.0);
        }
        let root2 = scale * ((angle + 2.0 * std::f32::consts::PI) / 3.0).cos() - ba / 3.0;
        if near_center(root2) {
            return root2.clamp(0.0, 1.0);
        }
        return (scale * ((angle + 4.0 * std::f32::consts::PI) / 3.0).cos() - ba / 3.0)
            .clamp(0.0, 1.0);
    }
    if discriminant == 0.0 {
        let u = if q2 < 0.0 { (-q2).cbrt() } else { -q2.cbrt() };
        let root = 2.0 * u - ba / 3.0;
        return if near_center(root) {
            root
        } else {
            -u - ba / 3.0
        }
        .clamp(0.0, 1.0);
    }
    let sd = discriminant.sqrt();
    ((sd - q2).cbrt() - (sd + q2).cbrt() - ba / 3.0).clamp(0.0, 1.0)
}

/// Interpolate along one forward edge of the skeletal playback polyline.
pub fn sample_scalar_edge(left: MotionPoint, right: MotionPoint, time: f32) -> f32 {
    left.value + (right.value - left.value) * ((time - left.time) / (right.time - left.time))
}

/// Sample a stored skeletal scalar curve, using the caller's baseline before its first key.
pub fn sample_scalar_curve(curve: &ScalarCurve, time: f32, before_first: f32) -> f32 {
    if time < curve.initial.time {
        return before_first;
    }
    let i = curve.segments.partition_point(|s| s.end.time <= time);
    let start = i
        .checked_sub(1)
        .map_or(curve.initial, |n| curve.segments[n].end);
    let Some(segment) = curve.segments.get(i) else {
        return start.value;
    };
    if segment.stepped {
        return start.value;
    }
    let mut left = start;
    for right in segment.samples(start).chain(std::iter::once(segment.end)) {
        if right.time >= time && right.time > left.time {
            return sample_scalar_edge(left, right, time);
        }
        left = right;
    }
    segment.end.value
}

/// Resolve a discrete sequence without starting another player.
pub fn sequence_frame(
    count: usize,
    keys: &[crate::skeleton::SequenceKey],
    time: f32,
) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let i = keys.partition_point(|k| k.time <= time).checked_sub(1)?;
    let k = &keys[i];
    use crate::skeleton::SequenceMode::*;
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

#[cfg(test)]
mod sequence_tests {
    use super::sequence_frame;
    use crate::skeleton::{SequenceKey, SequenceMode::*};

    #[test]
    fn sequence_modes_are_stateless_at_keys_and_in_reverse_seek_order() {
        for (mode, frames) in [
            (Hold, [0, 0, 0, 0, 0]),
            (Once, [0, 1, 2, 2, 2]),
            (Loop, [0, 1, 2, 0, 1]),
            (Pingpong, [0, 1, 2, 1, 0]),
            (OnceReverse, [2, 1, 0, 0, 0]),
            (LoopReverse, [2, 1, 0, 2, 1]),
            (PingpongReverse, [2, 1, 0, 1, 2]),
        ] {
            let mut keys = [
                SequenceKey {
                    id: "start".into(),
                    time: 0.5,
                    mode,
                    index: 0,
                    delay: 0.125,
                },
                SequenceKey {
                    id: "stop".into(),
                    time: 1.125,
                    mode: Hold,
                    index: 1,
                    delay: 0.,
                },
            ];
            assert_eq!(sequence_frame(3, &keys, 0.5_f32.next_down()), None);
            assert_eq!(sequence_frame(3, &keys, 1.125), Some(1));
            assert_eq!(sequence_frame(3, &keys, 9.), Some(1));
            for step in (0..5).chain((0..5).rev()) {
                let t = 0.5 + step as f32 * 0.125;
                assert_eq!(
                    sequence_frame(3, &keys, t),
                    Some(frames[step]),
                    "{mode:?} {t}"
                );
                assert_eq!(sequence_frame(1, &keys, t), Some(0));
                assert_eq!(sequence_frame(0, &keys, t), None);
            }
            keys[0].delay = 0.;
            assert_eq!(sequence_frame(3, &keys, 1.), Some(frames[0]));
        }
    }
}
