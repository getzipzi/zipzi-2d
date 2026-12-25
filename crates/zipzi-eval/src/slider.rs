//! Slider evaluation in solver order. The containing solver owns writes.
use super::*;
use crate::constraints::{Pose, Values};
pub fn time(
    pose: &Pose<'_>,
    driver: usize,
    source: &SliderSource,
    values: &Values<'_>,
    looping: bool,
    duration: f64,
) -> (f64, f64) {
    match source {
        SliderSource::Manual => {
            let t = values.get(ConstraintChannel::Time, 0.);
            (t, t)
        }
        SliderSource::Bone {
            property,
            local,
            from,
            to,
            scale,
            ..
        } => {
            let input = pose.property(driver, *property, *local, &[0.; 6]);
            let t = to + (input - from) * scale;
            (
                input,
                if looping && duration > 0. {
                    duration + t % duration
                } else {
                    t.max(0.)
                },
            )
        }
    }
}

pub fn local(time: f64, looping: bool, duration: f64) -> f64 {
    let time = if duration == 0. {
        0.
    } else if looping {
        time % duration
    } else {
        time.min(duration)
    };
    time
}
pub fn bone(
    ch: BoneChannel,
    setup: f32,
    current: f32,
    value: f32,
    mix: f32,
    additive: bool,
) -> f32 {
    let target = ch.compose(setup, value);
    let v = if additive {
        current + (target - setup) * mix
    } else if mix == 1. {
        target
    } else {
        let base = if matches!(ch, BoneChannel::ScaleX | BoneChannel::ScaleY) {
            if target == 0. {
                0.
            } else {
                current.abs() * target.signum()
            }
        } else {
            current
        };
        base + (target - base) * mix
    };
    v
}
pub fn control(current: f32, value: f32, mix: f32, additive: bool) -> f32 {
    let result = if additive {
        current + mix * value
    } else if mix == 1. {
        value
    } else {
        current + mix * (value - current)
    };
    result
}
