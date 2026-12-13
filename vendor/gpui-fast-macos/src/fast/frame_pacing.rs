//! Sample continuous Metal canvas updates a little later in a 60 Hz tick.
//! The display link remains the clock. Never wait on the main thread.
use std::time::{Duration, Instant};

#[derive(Default)]
pub(crate) struct FramePacing {
    tick: Option<Instant>,
    pending: bool,
    consecutive: u8,
    canvas: bool,
    cost: Duration,
    late: u8,
    cooldown: u8,
    last_surface: Option<usize>,
    repeats: u8,
    immediate: u8,
}

impl FramePacing {
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// A steady window FPS can hide a preview that is being drawn twice.
    /// Two repeats in eight draws temporarily restore immediate dispatch.
    /// A recycled address can only cause a conservative fallback. Never use
    /// the hint to skip rendering or drop an input.
    pub(crate) fn observe_surface(&mut self, surface: Option<usize>) -> bool {
        let previous = std::mem::replace(&mut self.last_surface, surface);
        self.repeats = (self.repeats << 1) | u8::from(surface.is_some() && surface == previous);
        if self.repeats.count_ones() >= 2 {
            self.repeats = 0;
            self.immediate = 60;
        }
        if self.immediate > 0 {
            self.immediate -= 1;
            return false;
        }
        surface.is_some()
    }

    /// A newer tick supersedes an outstanding timer. In that case draw now.
    pub(crate) fn begin(&mut self, now: Instant) -> Option<Duration> {
        let elapsed = self
            .tick
            .replace(now)
            .map(|t| now.saturating_duration_since(t));
        let ready = self.canvas && !self.pending;
        self.pending = false;
        self.canvas = false;
        let Some(period) =
            elapsed.filter(|v| (Duration::from_millis(15)..=Duration::from_millis(18)).contains(v))
        else {
            self.consecutive = 0;
            if elapsed.is_none_or(|d| d > Duration::from_millis(80)) {
                self.last_surface = None;
                self.repeats = 0;
                self.immediate = 0;
            }
            return None;
        };
        self.consecutive = self.consecutive.saturating_add(1);
        if !ready || self.consecutive < 2 {
            return None;
        }
        // Leave at least half the refresh period for GPU work. The cap avoids
        // trading away a full input sample even on very cheap frames.
        let delay = (period / 2)
            .saturating_sub(self.cost)
            .min(Duration::from_micros(3500));
        if delay < Duration::from_millis(1) {
            return None;
        }
        self.pending = true;
        Some(delay)
    }

    /// The previous draw was an eligible shared frame. If the compositor
    /// consistently presents three ticks behind, let one outstanding frame
    /// drain. Do not consume the display link wake or discard input.
    pub(crate) fn drain(&mut self, late: Option<bool>) -> bool {
        if !self.pending {
            self.late = 0;
            return false;
        }
        if self.cooldown > 0 {
            self.cooldown -= 1;
            return false;
        }
        if late != Some(true) {
            self.late = 0;
            return false;
        }
        self.late += 1;
        if self.late < 2 {
            return false;
        }
        self.late = 0;
        self.cooldown = 30;
        self.pending = false;
        true
    }

    pub(crate) fn take(&mut self, tick: Instant) -> bool {
        self.tick == Some(tick) && std::mem::take(&mut self.pending)
    }

    pub(crate) fn finish(&mut self, tick: Instant, cost: Duration, canvas: bool) {
        if self.tick == Some(tick) {
            self.cost = cost;
            self.canvas = canvas;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEP: Duration = Duration::from_micros(16_666);
    const FAST: Duration = Duration::from_millis(2);

    fn steady(cost: Duration) -> (FramePacing, Instant) {
        let now = Instant::now();
        let mut state = FramePacing::default();
        for tick in [now, now + STEP] {
            assert_eq!(state.begin(tick), None);
            state.finish(tick, cost, true);
        }
        (state, now + 2 * STEP)
    }

    #[test]
    fn only_recent_shared_frames_are_eligible() {
        let (mut state, tick) = steady(FAST);
        assert_eq!(state.begin(tick), Some(Duration::from_micros(3500)));
        assert!(state.take(tick));
        assert!(!state.take(tick));
        state.finish(tick, FAST, false);
        assert_eq!(state.begin(tick + STEP), None);
    }

    #[test]
    fn reduce_delay_or_skip_it_on_expensive_frames() {
        let (mut state, tick) = steady(Duration::from_millis(6));
        assert_eq!(state.begin(tick), Some(Duration::from_micros(2333)));
        assert!(state.take(tick));
        state.finish(tick, Duration::from_millis(8), true);
        assert_eq!(state.begin(tick + STEP), None);
    }

    #[test]
    fn fast_or_interrupted_callbacks_need_to_reestablish_cadence() {
        for duration in [STEP / 2, STEP * 2] {
            let (mut state, next) = steady(FAST);
            let tick = next - STEP + duration;
            assert_eq!(state.begin(tick), None);
            state.finish(tick, FAST, true);
            assert_eq!(state.begin(tick + STEP), None);
            state.finish(tick + STEP, FAST, true);
            assert!(state.begin(tick + STEP * 2).is_some());
        }
    }

    #[test]
    fn late_timer_cannot_run_or_cancel_another_frame() {
        let (mut state, tick) = steady(FAST);
        assert!(state.begin(tick).is_some());
        assert_eq!(state.begin(tick + STEP), None);
        state.finish(tick + STEP, FAST, true);
        state.finish(tick, STEP, false);
        let new = tick + STEP * 2;
        assert!(state.begin(new).is_some());
        assert!(!state.take(tick));
        assert!(state.take(new));
    }

    #[test]
    fn backlog_needs_repeated_feedback_and_cannot_starve_delivery() {
        let (mut state, mut tick) = steady(FAST);
        for late in [true, false, true, true] {
            assert!(state.begin(tick).is_some());
            if state.drain(Some(late)) {
                assert_eq!(state.cooldown, 30);
                assert!(!state.take(tick));
                break;
            }
            assert!(state.take(tick));
            state.finish(tick, FAST, true);
            tick += STEP;
        }
        assert_eq!(state.cooldown, 30);
        tick += STEP;
        assert_eq!(state.begin(tick), None);
        state.finish(tick, FAST, true);
        for _ in 0..30 {
            tick += STEP;
            assert!(state.begin(tick).is_some());
            assert!(!state.drain(Some(true)));
            assert!(state.take(tick));
            state.finish(tick, FAST, true);
        }
    }

    #[test]
    fn repeated_previews_back_off_then_recover() {
        let mut state = FramePacing::default();
        for id in [1, 1, 2, 3, 4] {
            assert!(state.observe_surface(Some(id)));
        }
        assert!(!state.observe_surface(Some(4)));
        for id in 5..64 {
            assert!(!state.observe_surface(Some(id)));
        }
        assert!(state.observe_surface(Some(64)));
        assert!(!state.observe_surface(None));
    }

    #[test]
    fn isolated_repeat_does_not_penalize_a_later_drag() {
        let mut state = FramePacing::default();
        for id in [1, 1, 2, 3, 4, 5, 6, 7, 8, 8] {
            assert!(state.observe_surface(Some(id)));
        }
        assert!(!state.observe_surface(Some(8)));
        state.reset();
        assert!(state.observe_surface(Some(8)));
    }

    #[test]
    fn restart_cancels_the_timer_and_forgets_previous_cost() {
        let (mut state, tick) = steady(FAST);
        assert!(state.begin(tick).is_some());
        state.reset();
        assert!(!state.take(tick));
        state.finish(tick, FAST, true);
        assert_eq!(state.begin(tick + STEP), None);
    }
}
