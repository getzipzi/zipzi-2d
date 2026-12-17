//! Absolute time grid shared by standalone and combined previews.
use crate::AnimationError;

/// Subtract canonical ticks before converting back to seconds. Subtracting
/// rounded seconds can put a sample one float before an exact discrete key.
/// Preserve off-grid inputs, including the float immediately before a tick.
pub(crate) fn elapsed(start: f32, time: f32) -> f32 {
    let a = (start * 60.).round();
    let b = (time * 60.).round();
    if b <= 1_000_000. && start == a / 60. && time == b / 60. {
        (b - a) / 60.
    } else {
        time - start
    }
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
