use zipzi_contract::{document::MotionPoint, skeleton};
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

use skeleton::{Channel, ScalarCurve, Skeleton};
use std::collections::HashMap;
/// Sample a stored skeletal scalar curve, using the caller's baseline before its first key.
pub fn sample_scalar_curve(curve: &ScalarCurve, time: f32, before_first: f32) -> f32 {
    sample_scalar(curve.initial, &curve.segments, time).unwrap_or(before_first)
}

/// Pre-expanded game segments and authored segments use the same search and interpolation.
pub trait ScalarInterval {
    fn end(&self) -> MotionPoint;
    fn stepped(&self) -> bool;
    fn interior(&self, start: MotionPoint) -> impl Iterator<Item = MotionPoint> + '_;
}
impl ScalarInterval for skeleton::ScalarSegment {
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
    let mut left = start;
    for right in segment
        .interior(start)
        .chain(std::iter::once(segment.end()))
    {
        if right.time >= time && right.time > left.time {
            return Some(sample_scalar_edge(left, right, time));
        }
        left = right;
    }
    Some(segment.end().value)
}

pub fn at<K>(keys: &[K], time: f32, key_time: impl Fn(&K) -> f32) -> Option<usize> {
    keys.partition_point(|k| key_time(k) <= time).checked_sub(1)
}

pub struct ScalarTargets<'a> {
    bones: HashMap<&'a str, usize>,
    slots: HashMap<&'a str, usize>,
    constraints: HashMap<&'a str, usize>,
}
impl<'a> ScalarTargets<'a> {
    pub fn new(rig: Option<&'a Skeleton>) -> Self {
        Self {
            bones: rig
                .into_iter()
                .flat_map(|r| &r.bones)
                .enumerate()
                .map(|(i, b)| (b.id.as_str(), i))
                .collect(),
            slots: rig
                .into_iter()
                .flat_map(|r| &r.slots)
                .enumerate()
                .map(|(i, s)| (s.id.as_str(), i))
                .collect(),
            constraints: rig
                .into_iter()
                .flat_map(|r| &r.constraints)
                .enumerate()
                .map(|(i, c)| (c.id.as_str(), i))
                .collect(),
        }
    }
    pub fn resolve(&self, channel: Channel, target: &str) -> Result<usize, crate::Status> {
        match channel {
            Channel::Bone(_) => self.bones.get(target),
            Channel::Constraint(_) => self.constraints.get(target),
            _ => self.slots.get(target),
        }
        .copied()
        .ok_or_else(|| crate::Status::error("INVALID_SKELETAL_CLIP", target))
    }
}

/// Compact interval, with the Spine control polygon sampled at preparation.
pub(crate) struct Segment {
    pub end: MotionPoint,
    pub stepped: bool,
    pub interior: Vec<MotionPoint>,
}
impl ScalarInterval for Segment {
    fn end(&self) -> MotionPoint {
        self.end
    }
    fn stepped(&self) -> bool {
        self.stepped
    }
    fn interior(&self, _: MotionPoint) -> impl Iterator<Item = MotionPoint> + '_ {
        self.interior.iter().copied()
    }
}
