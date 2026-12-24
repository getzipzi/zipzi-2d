//! Numeric sampling of ordinary motion and Function curves.
use zipzi_contract::document::{MotionCurve, MotionPoint, MotionSegment, MotionTrack};
use zipzi_contract::motion_curve::MotionFrameStep;
pub mod diagnostics;
mod interpolation;
pub use interpolation::*;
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

/// A sampled linear interval can have zero interior points. An absent range
/// denotes a native interval, whose arithmetic follows its base segment.
#[derive(Debug, Default)]
struct Polylines {
    points: Vec<MotionPoint>,
    // Cumulative point counts. The low bit marks a polyline, so an empty
    // imported edge stays distinct from a native line. A Vec<MotionPoint>
    // can never contain more than isize::MAX / size_of::<MotionPoint>() items.
    ends: Vec<usize>,
}

/// Plan the two flat buffers before allocation. A stepped sampled
/// interval uses neither buffer, including legacy intervals carrying points.
fn buffer_layout(source: &[MotionSegment]) -> (usize, usize, usize) {
    let mut steps = 0;
    let (mut ranges, mut points) = (0, 0usize);
    for (index, s) in source.iter().enumerate() {
        if !matches!(s.frame_step, MotionFrameStep::Off {}) {
            steps = index + 1;
        }
        let count = match &s.curve {
            MotionCurve::UniformCubic { .. } => 9,
            MotionCurve::Sampled {
                stepped: false,
                interior,
            } => interior.len(),
            _ => continue,
        };
        ranges = index + 1;
        points = points.saturating_add(count);
    }
    (ranges, points, steps)
}

impl Polylines {
    fn push(&mut self, index: usize, points: impl Iterator<Item = MotionPoint>) {
        self.ends.resize(index, self.points.len() << 1);
        self.points.extend(points);
        self.ends.push((self.points.len() << 1) | 1);
    }
}

/// Immutable numeric curve, including the clip FPS needed by segment frame stepping.
#[derive(Debug, Clone)]
pub struct CompiledCurve {
    /// Initial unweighted channel point in seconds.
    pub initial: MotionPoint,
    /// Compiled base curves, with automatic groups resolved to Beziers.
    pub segments: std::sync::Arc<Vec<CompiledSegment>>,
    frame_steps: Option<std::sync::Arc<Vec<MotionFrameStep>>>,
    fps: f32,
    polylines: Option<std::sync::Arc<Polylines>>,
    inactive_before_first: bool,
}

impl CompiledCurve {
    /// Construct an unstepped numeric curve without authoring metadata.
    pub fn new(initial: MotionPoint, segments: std::sync::Arc<Vec<CompiledSegment>>) -> Self {
        Self {
            initial,
            segments,
            frame_steps: Default::default(),
            fps: 1.0,
            polylines: None,
            inactive_before_first: false,
        }
    }

    /// Compile a validated track at its owning clip's FPS. FPS is part of cache
    /// identity even when the underlying segment allocation is unchanged.
    pub fn from_track(track: &MotionTrack, fps: f32) -> Self {
        Self::compile(track.initial.point(), &track.segments, fps)
            .with_before_first(track.before_first)
    }

    /// Rig intervals have no frame step. Restricted time is supplied per
    /// call, so changing the caller's time mapping needs no recompilation.
    pub fn from_channel(track: &zipzi_contract::skeleton::BoundChannel) -> Self {
        Self::compile(track.curve.initial, &track.curve.segments, 1.)
            .with_before_first(track.before_first)
    }

    /// Heap storage for one compiled definition, excluding the inline
    /// CompiledCurve and allocator overhead. Saturation fails budget checks.
    pub fn storage_bytes(source: &[MotionSegment]) -> usize {
        use std::mem::size_of;
        use std::num::Saturating as S;
        let (ranges, points, steps) = buffer_layout(source);
        let arc = S(2 * size_of::<usize>());
        let mut bytes = arc
            + S(size_of::<Vec<CompiledSegment>>())
            + S(source.len()) * S(size_of::<CompiledSegment>());
        if steps > 0 {
            bytes += arc
                + S(size_of::<Vec<MotionFrameStep>>())
                + S(steps) * S(size_of::<MotionFrameStep>());
        }
        if ranges > 0 {
            bytes += arc
                + S(size_of::<Polylines>())
                + S(ranges) * S(size_of::<usize>())
                + S(points) * S(size_of::<MotionPoint>());
        }
        bytes.0
    }

    /// Heap storage retained by this curve. Shared clones count once at the owner.
    pub fn retained_bytes(&self) -> usize {
        use std::mem::{size_of, size_of_val};
        let header = 2 * size_of::<usize>();
        let mut bytes = header
            + size_of_val(self.segments.as_ref())
            + self.segments.capacity() * size_of::<CompiledSegment>();
        if let Some(steps) = &self.frame_steps {
            bytes += header
                + size_of_val(steps.as_ref())
                + steps.capacity() * size_of::<MotionFrameStep>();
        }
        if let Some(lines) = &self.polylines {
            bytes += header
                + size_of::<Polylines>()
                + lines.points.capacity() * size_of::<MotionPoint>()
                + lines.ends.capacity() * size_of::<usize>();
        }
        bytes
    }

    /// Compile validated adjacent authored intervals, preserving their order.
    pub fn compile(initial: MotionPoint, source: &[MotionSegment], fps: f32) -> Self {
        let (ranges, points, steps) = buffer_layout(source);
        let mut lines = Polylines {
            points: Vec::with_capacity(points),
            ends: Vec::with_capacity(ranges),
        };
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
                    MotionCurve::Sampled { stepped: true, .. } => CompiledSegment::Stepped { end },
                    MotionCurve::Sampled { interior, .. } => {
                        lines.push(index, interior.iter().copied());
                        CompiledSegment::Linear { end }
                    }
                    MotionCurve::UniformCubic { control1, control2 } => {
                        let start = if index == 0 {
                            initial
                        } else {
                            source[index - 1].end.point()
                        };
                        lines.push(
                            index,
                            zipzi_contract::skeleton::spine_bezier_samples(
                                start,
                                [*control1, *control2],
                                end,
                            ),
                        );
                        CompiledSegment::Linear { end }
                    }
                });
                index += 1;
            }
        }
        Self {
            initial,
            segments: std::sync::Arc::new(segments),
            frame_steps: (steps != 0).then(|| {
                std::sync::Arc::new(source[..steps].iter().map(|s| s.frame_step).collect())
            }),
            fps,
            polylines: (!lines.ends.is_empty()).then(|| lines.into()),
            inactive_before_first: false,
        }
    }

    pub fn with_before_first(mut self, rule: zipzi_contract::function::BeforeFirst) -> Self {
        self.inactive_before_first = rule == zipzi_contract::function::BeforeFirst::Inactive;
        self
    }
    pub fn sample(&self, time: f32, restricted: bool) -> Option<f32> {
        if self.inactive_before_first && time < self.initial.time {
            return None;
        }
        Some(sample_motion_curve(self, time, restricted))
    }

    /// Source order matters for a folded time axis. An empty slice
    /// still denotes an imported edge with single-precision arithmetic.
    pub fn polyline(&self, index: usize) -> Option<&[MotionPoint]> {
        let lines = self.polylines.as_ref()?;
        let end = *lines.ends.get(index)?;
        if end & 1 == 0 {
            return None;
        }
        let start = if index == 0 {
            0
        } else {
            lines.ends[index - 1] >> 1
        };
        Some(&lines.points[start..end >> 1])
    }

    fn sample_at(
        &self,
        index: usize,
        start: MotionPoint,
        seg: &CompiledSegment,
        time: f32,
        restricted: bool,
    ) -> f32 {
        if let Some(points) = self.polyline(index) {
            if time < start.time {
                return start.value;
            }
            return crate::curve::sample_polyline(start, seg.end(), points.iter().copied(), time);
        }
        sample_motion_segment(start, seg, time, restricted)
    }

    pub fn fps(&self) -> f32 {
        self.fps
    }

    pub fn frame_step(&self, index: usize) -> zipzi_contract::motion_curve::MotionFrameStep {
        self.frame_steps
            .as_ref()
            .and_then(|steps| steps.get(index))
            .copied()
            .unwrap_or_default()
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
        let time = if let Some(step) = curve
            .frame_steps
            .as_ref()
            .and_then(|steps| steps.get(index))
        {
            motion_frame_step_time(start.time, time, curve.fps, *step)
                .expect("validated frame-step context")
        } else {
            time
        };
        curve.sample_at(index, start, segment, time, restricted_beziers)
    })
}

/// Sample the continuous underlying curve, for structure edits and optional
/// graph overlays. Endpoint ownership is identical to stepped sampling.
pub fn sample_motion_curve_base(curve: &CompiledCurve, time: f32, restricted_beziers: bool) -> f32 {
    let index = curve.segment_index(time);
    let (start, segment) = curve.segment_at_index(index);
    segment.map_or(start.value, |segment| {
        curve.sample_at(index, start, segment, time, restricted_beziers)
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

fn interpolate(a: f32, b: f32, w: f32) -> f32 {
    a + (b - a) * w
}
pub fn sample_track(
    track: &MotionTrack,
    curve: &CompiledCurve,
    time: f32,
    looping: bool,
    duration: f32,
    fps: f32,
    restricted: bool,
) -> f32 {
    let value = sample_motion_curve(curve, time, restricted);
    if looping
        && time < duration + 1.0 / fps
        && time
            > track
                .segments
                .last()
                .map_or(track.initial.time, |segment| segment.end().time)
    {
        let end = track
            .segments
            .last()
            .map_or(&track.initial, MotionSegment::end);
        let cycle = duration + 1.0 / fps;
        return match track.segments.last() {
            Some(
                MotionSegment {
                    curve: MotionCurve::Linear {} | MotionCurve::AutoSmooth {},
                    ..
                }
                | MotionSegment {
                    curve: MotionCurve::Bezier { .. },
                    ..
                },
            ) => interpolate(
                end.value,
                track.initial.value,
                ((time - end.time) / (cycle - end.time)).clamp(0.0, 1.0),
            ),
            Some(MotionSegment {
                curve: MotionCurve::InverseStepped {},
                ..
            }) => track.initial.value,
            _ => value,
        };
    }
    value
}
