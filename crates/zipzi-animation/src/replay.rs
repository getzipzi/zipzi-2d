//! Absolute time grid shared by standalone and combined previews.
use crate::AnimationError;

/// Accept only an actual replay timestamp, never its adjacent floats.
pub(crate) fn canonical_tick(time: f32) -> Option<u32> {
    let tick = (time * 60.).round();
    ((0.0..=1_000_000.).contains(&tick) && time == tick / 60.).then_some(tick as u32)
}

/// Subtract canonical ticks before converting back to seconds. Subtracting
/// rounded seconds can put a sample one float before an exact discrete key.
/// Preserve off-grid inputs, including the float immediately before a tick.
pub(crate) fn elapsed(start: f32, time: f32) -> f32 {
    if let (Some(a), Some(b)) = (canonical_tick(start), canonical_tick(time)) {
        (b as f32 - a as f32) / 60.
    } else {
        time - start
    }
}

/// Split a wrapped clock into completed cycles, absolute cycle origin and
/// local seconds. An exact multiple samples the end of the preceding cycle.
pub(crate) fn wrapped_position(start: f32, time: f32, period: f32, delta: f32) -> (u64, f32, f32) {
    debug_assert!(delta > period && period > 0.);
    if let (Some(a), Some(b), Some(span)) = (
        canonical_tick(start),
        canonical_tick(time),
        canonical_tick(period),
    ) {
        let completed = (b - a - 1) / span;
        let origin = a + completed * span;
        return (
            u64::from(completed),
            origin as f32 / 60.,
            (b - origin) as f32 / 60.,
        );
    }
    let remainder = delta % period;
    let cycles = (f64::from(delta) / f64::from(period)).floor() as u64;
    let offset = if remainder == 0. { period } else { remainder };
    (cycles - u64::from(remainder == 0.), time - offset, offset)
}

#[test]
fn canonical_differences_preserve_discrete_boundaries_and_subframes() {
    let start = 1. / 60.;
    let end = 31_f32 / 60.;
    assert_eq!(elapsed(start, end), 0.5);
    assert!(elapsed(start, end.next_down()) < 0.5);
    assert!(elapsed(start, end.next_up()) > 0.5);
    assert_eq!(elapsed(0.001, end), end - 0.001);
}

pub(crate) struct ReplaySteps {
    time: f32,
    next: u32,
    total: u32,
}
impl ReplaySteps {
    pub(crate) fn new(time: f32) -> Result<Self, AnimationError> {
        if !time.is_finite() || time < 0.0 {
            return Err(AnimationError::InvalidTime);
        }
        if time * 60.0 > 1_000_000.0 {
            return Err(AnimationError::SeekLimit);
        }
        let whole = (time * 60.0).floor() as u32;
        let total = if time == 0.0 {
            1
        } else {
            whole + u32::from(time > whole as f32 / 60.0)
        };
        Ok(Self {
            time,
            next: 1,
            total,
        })
    }
    pub(crate) fn resume_after(&mut self, completed: u32) {
        self.next = completed + 1;
    }
    pub(crate) fn total(&self) -> u32 {
        self.total
    }
}
impl Iterator for ReplaySteps {
    type Item = f32;
    fn next(&mut self) -> Option<f32> {
        if self.next > self.total {
            return None;
        }
        let time = if self.next == self.total {
            self.time
        } else {
            self.next as f32 / 60.0
        };
        self.next += 1;
        Some(time)
    }
}
