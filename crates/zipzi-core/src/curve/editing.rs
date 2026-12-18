//! Interval math shared by motion track and Function curve authoring.
use super::{
    motion_bezier_parameter, motion_bezier_time_is_monotonic, sample_motion_curve_base,
    CompiledCurve,
};
use crate::document::{MotionCurve, MotionKey, MotionPoint, MotionSegment};
use crate::Status;

pub fn thirds(start: f32, end: f32) -> (f32, f32) {
    let span = f64::from(end) - f64::from(start);
    (
        (f64::from(start) + span / 3.0) as f32,
        (f64::from(end) - span / 3.0) as f32,
    )
}

pub fn is_monotonic(start: f32, segment: &MotionSegment) -> bool {
    match segment {
        MotionSegment {
            end,
            curve: MotionCurve::Bezier {
                control1, control2, ..
            },
            ..
        } => motion_bezier_time_is_monotonic(start, control1.time, control2.time, end.time),
        _ => true,
    }
}

pub fn bezier_value_tolerance(values: [f64; 4]) -> f64 {
    let minimum = values.into_iter().fold(f64::INFINITY, f64::min);
    let maximum = values.into_iter().fold(f64::NEG_INFINITY, f64::max);
    0.0001 * (maximum - minimum).max(1.0)
}

pub fn lerp(a: MotionPoint, b: MotionPoint, t: f32) -> MotionPoint {
    MotionPoint {
        time: (f64::from(a.time) + (f64::from(b.time) - f64::from(a.time)) * f64::from(t)) as f32,
        value: (f64::from(a.value) + (f64::from(b.value) - f64::from(a.value)) * f64::from(t))
            as f32,
    }
}

/// Split an interior interval at a sampled key. Bezier controls follow the
/// runtime time inversion. For Auto Smooth, the caller owns group validation.
pub fn split(
    start: MotionPoint,
    segment: &MotionSegment,
    mut key: MotionKey,
    restricted: bool,
) -> Result<(MotionSegment, MotionSegment), Status> {
    let end = segment.end().clone();
    let mut result = match segment {
        MotionSegment {
            curve: MotionCurve::Bezier {
                control1, control2, ..
            },
            ..
        } => {
            if !restricted && !is_monotonic(start.time, segment) {
                return Err(Status::error(
                    "NON_MONOTONIC_MOTION_BEZIER",
                    "Cannot split while preserving the runtime inverse-time branch",
                ));
            }
            let (mut first, mut second) = (*control1, *control2);
            if restricted {
                (first.time, second.time) = thirds(start.time, end.time);
            }
            let t =
                motion_bezier_parameter(start, first, second, end.point(), key.time, restricted);
            if !t.is_finite() || t <= 0.0 || t >= 1.0 {
                return Err(Status::error("MOTION_BEZIER_SPLIT_PRECISION", &key.id));
            }
            let a = lerp(start, first, t);
            let b = lerp(first, second, t);
            let c = lerp(second, end.point(), t);
            let d = lerp(a, b, t);
            let e = lerp(b, c, t);
            key.value = lerp(d, e, t).value;
            let (mut a, mut d, mut e, mut c) = (a, d, e, c);
            if restricted {
                (a.time, d.time) = thirds(start.time, key.time);
                (e.time, c.time) = thirds(key.time, end.time);
            }
            let result = (
                MotionSegment::new(
                    key,
                    MotionCurve::Bezier {
                        control1: a,
                        control2: d,
                        preset: None,
                    },
                ),
                MotionSegment::new(
                    end,
                    MotionCurve::Bezier {
                        control1: e,
                        control2: c,
                        preset: None,
                    },
                ),
            );
            verify_bezier_split(start, segment, &result, restricted)?;
            result
        }
        _ => (
            MotionSegment::new(key, segment.curve.clone()),
            segment.clone(),
        ),
    };
    result.0.frame_step = segment.frame_step;
    result.1.frame_step = segment.frame_step;
    Ok(result)
}

fn verify_bezier_split(
    start: MotionPoint,
    source: &MotionSegment,
    split: &(MotionSegment, MotionSegment),
    restricted: bool,
) -> Result<(), Status> {
    // Rounding split controls to f32 can lose shape on short segments at large
    // absolute times. Check the shared runtime sampler before accepting a split.
    let original = CompiledCurve::compile(start, std::slice::from_ref(source), 1.);
    let candidate = CompiledCurve::compile(start, &[split.0.clone(), split.1.clone()], 1.);
    let MotionSegment {
        end,
        curve: MotionCurve::Bezier {
            control1, control2, ..
        },
        ..
    } = source
    else {
        unreachable!()
    };
    let values = [start.value, control1.value, control2.value, end.value].map(f64::from);
    let tolerance = bezier_value_tolerance(values);
    let span = f64::from(end.time) - f64::from(start.time);
    let times = (0..=128)
        .map(|i| (f64::from(start.time) + span * f64::from(i) / 128.0) as f32)
        .chain(std::iter::once(split.0.end().time));
    for time in times {
        let a = sample_motion_curve_base(&original, time, restricted);
        let b = sample_motion_curve_base(&candidate, time, restricted);
        if !a.is_finite() || !b.is_finite() || (f64::from(a) - f64::from(b)).abs() > tolerance {
            return Err(Status::error(
                "MOTION_BEZIER_SPLIT_PRECISION",
                "The f32 runtime cannot preserve this Bezier split within numerical tolerance",
            ));
        }
    }
    Ok(())
}

/// A new automatic tangent can affect both neighbors. Validate the entire
/// uninterrupted group without changing unrelated segments or their modes.
pub(crate) fn check_auto_insert(
    initial: MotionPoint,
    segments: &[MotionSegment],
    index: usize,
    key: &MotionKey,
    restricted: bool,
) -> Result<(), Status> {
    let automatic = |s: &MotionSegment| matches!(s.curve, MotionCurve::AutoSmooth {});
    let first = segments[..index]
        .iter()
        .rposition(|s| !automatic(s))
        .map_or(0, |i| i + 1);
    let group = segments[first..].iter().take_while(|s| automatic(s));
    let start = first
        .checked_sub(1)
        .map_or(initial, |i| segments[i].end.point());
    let mut points: Vec<_> = std::iter::once(start)
        .chain(group.map(|s| s.end.point()))
        .collect();
    let compile = |p: &[MotionPoint]| {
        super::compile_motion_auto_smooth(p)
            .map_err(|_| Status::error("INVALID_FUNCTION_COORDINATE", &key.id))
    };
    let before = compile(&points)?;
    points.insert(index - first + 1, key.point());
    let after = compile(&points)?;
    for pair in points.windows(2) {
        let [a, b] = [pair[0], pair[1]];
        let tolerance = 1e-4 * (f64::from(b.value) - f64::from(a.value)).abs().max(1.);
        for i in 0..=32 {
            let time = lerp(a, b, i as f32 / 32.).time;
            let old = sample_motion_curve_base(&before, time, restricted);
            let new = sample_motion_curve_base(&after, time, restricted);
            if !old.is_finite()
                || !new.is_finite()
                || (f64::from(new) - f64::from(old)).abs() > tolerance
            {
                return Err(Status::error("FUNCTION_AUTO_SMOOTH_INSERT",
                    "Adding this key would change the Auto Smooth curve. Choose manual interpolation first."));
            }
        }
    }
    Ok(())
}
