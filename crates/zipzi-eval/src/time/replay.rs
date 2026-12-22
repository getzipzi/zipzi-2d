//! Canonical replay. Editing uses its own local integration clock.

/// Only positive grid steps may seed checkpoints. Zero and a fractional
/// end are display updates. The index counts updates from the origin.
#[derive(Clone, Copy, Debug)]
pub struct ReplayStep {
    pub index: u32,
    pub time: f64,
    pub whole: bool,
    pub last: bool,
}

impl ReplayStep {
    /// Canonical solvers consume differences of displayed f32 timestamps.
    /// Rounding the interval instead can move a spring substep across a tick.
    /// The original f64 time still controls activation, events and sampling.
    pub fn delta(self, previous: f32) -> f32 {
        (self.time as f32 - previous).max(0.)
    }
}

#[derive(Clone, Copy)]
pub struct ReplaySteps {
    target: f64,
    total: u32,
    whole: bool,
}

impl ReplaySteps {
    /// Pass preview timestamps through `key_time` first. Native host
    /// timestamps retain their original precision.
    pub fn new(target: f64) -> Option<Self> {
        if !(0.0..=1_000_000. / 60.).contains(&target) {
            return None;
        }
        // Multiplication can round adjacent times onto the same tick.
        // Classify against the actual boundary, not a rounded tick count.
        let nearest = (target * 60.).round() as u32;
        let boundary = f64::from(nearest) / 60.;
        Some(Self {
            target,
            total: (nearest + u32::from(target > boundary)).max(1),
            whole: nearest != 0 && target == boundary,
        })
    }

    pub fn total(self) -> u32 {
        self.total
    }

    pub fn target_tick(self) -> Option<u32> {
        self.whole.then_some(self.total)
    }

    /// A checkpoint at the target requires no further integration.
    pub fn after(self, completed: u32) -> impl Iterator<Item = ReplayStep> {
        (completed..self.total).map(move |previous| {
            let index = previous + 1;
            let last = index == self.total;
            ReplayStep {
                index,
                time: if last {
                    self.target
                } else {
                    f64::from(index) / 60.
                },
                whole: !last || self.whole,
                last,
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::key_time;

    #[test]
    fn only_exact_positive_ticks_commit_in_both_clock_domains() {
        for n in [1, 3, 31, 62, 125, 999_999] {
            let tick = f64::from(n) / 60.;
            let preview = n as f32 / 60.;
            for (before, exact, after) in [
                (tick.next_down(), tick, tick.next_up()),
                (
                    key_time(preview.next_down()),
                    key_time(preview),
                    key_time(preview.next_up()),
                ),
            ] {
                for (time, whole, count) in
                    [(before, false, n), (exact, true, n), (after, false, n + 1)]
                {
                    let steps = ReplaySteps::new(time).unwrap();
                    assert_eq!(steps.total(), count);
                    assert_eq!(steps.target_tick(), whole.then_some(n));
                    let mut remaining = steps.after(n - 1);
                    let first = remaining.next().unwrap();
                    if count > n {
                        assert_eq!(first.time, tick);
                        assert!(first.whole && !first.last);
                    }
                    let end = remaining.next().unwrap_or(first);
                    assert!(end.last);
                    assert_eq!((end.time, end.whole), (time, whole));
                    assert!(remaining.next().is_none());
                }
            }
        }
    }

    #[test]
    fn zero_is_display_only_and_replay_is_bounded() {
        let zero = ReplaySteps::new(0.).unwrap().after(0).next().unwrap();
        assert!(zero.last && !zero.whole);
        assert_eq!(zero.time, 0.);
        let limit = 1_000_000_f64 / 60.;
        let steps = ReplaySteps::new(limit).unwrap();
        assert!(steps.after(1_000_000).next().is_none());
        for t in [-1., f64::NAN, f64::INFINITY, limit.next_up()] {
            assert!(ReplaySteps::new(t).is_none());
        }
    }
}

/// Editing advances from its own previous sample, never the absolute
/// playback grid. Dragging can retain only full steps. An isolated seek
/// may integrate the requested tail before reading the displayed pose.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EditingTail {
    RetainWhole,
    Include,
}
pub fn editing_steps(
    mut previous: Option<f64>,
    end: f64,
    tail: EditingTail,
) -> impl Iterator<Item = (Option<f64>, f64)> {
    std::iter::from_fn(move || {
        if previous.is_some_and(|t| t >= end) {
            return None;
        }
        let tick = super::editing_tick(previous);
        if tick > end && tail == EditingTail::RetainWhole {
            return None;
        }
        let next = tick.min(end);
        let before = previous.replace(next);
        Some((before, next))
    })
}
#[test]
fn editing_can_keep_only_whole_steps_or_resume_from_a_displayed_tail() {
    assert_eq!(
        editing_steps(None, 0.01, EditingTail::RetainWhole).collect::<Vec<_>>(),
        [(None, 0.)]
    );
    assert_eq!(
        editing_steps(Some(0.01), 0.03, EditingTail::Include)
            .map(|(_, t)| t)
            .collect::<Vec<_>>(),
        [0.01 + 1. / 60., 0.03]
    );
    assert_eq!(
        editing_steps(Some(0.03), 0.03, EditingTail::Include).count(),
        0
    );
}
