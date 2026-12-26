//! Shared motion clocks. Only exact grid times use integer arithmetic.
mod replay;
pub use replay::{editing_steps, EditingTail, ReplayStep, ReplaySteps};

/// Accept only an actual replay timestamp, never its adjacent floats.
pub fn canonical_tick(time: f32) -> Option<u32> {
    let tick = (time * 60.).round();
    ((0.0..=1_000_000.).contains(&tick) && time == tick / 60.).then_some(tick as u32)
}

/// Subtract canonical ticks before converting back to seconds. Subtracting
/// rounded seconds can put a sample one float before an exact discrete key.
/// Preserve off-grid inputs, including the float immediately before a tick.
pub fn elapsed(start: f32, time: f32) -> f32 {
    if let (Some(a), Some(b)) = (canonical_tick(start), canonical_tick(time)) {
        (b as f32 - a as f32) / 60.
    } else {
        time - start
    }
}

use crate::Status;
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Position<T> {
    pub cycle: u64,
    pub origin: T,
    pub local: T,
}

impl Position<f64> {
    pub fn sample(self, duration: f32) -> f32 {
        self.sample_time().min(duration)
    }

    pub fn sample_time(self) -> f32 {
        // The sampler tests key <= time. Rounding upward can cross a key
        // before the event and reset cursors reach it. Compare on the host
        // clock, including authored grid keys represented as rational ticks.
        let t = self.local as f32;
        if key_time(t) > self.local {
            t.next_down()
        } else {
            t
        }
    }
}

/// A seam belongs to the preceding cycle, including its authored tail.
fn grid(a: u64, b: u64, span: u64) -> (u64, u64, u64) {
    let cycles = (b - a).saturating_sub(1) / span;
    let origin = a + cycles * span;
    (cycles, origin, b - origin)
}

fn wrapped(delta: f64, period: f64) -> (u64, f64) {
    let remainder = delta % period;
    let cycles = (delta / period).floor();
    if remainder == 0. {
        ((cycles - 1.) as u64, period)
    } else {
        (cycles as u64, remainder)
    }
}

/// Use the original activation on every wrap, including fractional periods.
/// The preview accepts arbitrarily large event-free advances and saturates
/// the reported cycle index. Its input times have already been validated.
pub fn preview_position(start: f32, time: f32, period: f32, looping: bool) -> Position<f64> {
    // A non-looping final update is expressed on the preview's f32 clock.
    // In particular 0.1 + 0.375 reaches the last key at 0.475_f32.
    let origin = key_time(start);
    let delta = if !looping && time > start && time == game_advance(origin, key_time(period)) as f32
    {
        key_time(period)
    } else {
        game_elapsed(origin, key_time(time))
    };
    position(delta.max(0.), period, looping)
}

/// Lift authored key times to the host clock before comparing boundaries.
/// Truncating the host clock to f32 can deliver an event one instant early.
pub fn key_time(time: f32) -> f64 {
    canonical_tick(time).map_or_else(|| f64::from(time), |tick| f64::from(tick) / 60.)
}

/// Game clocks retain f64 precision. An authored grid period is represented
/// as a rational number of ticks before comparing off-grid timestamps.
pub fn playback_position(time: f64, period: f32, looping: bool) -> Result<Position<f64>, Status> {
    if !time.is_finite() || time < 0. || !period.is_finite() || period < 0. {
        return Err(Status::error(
            "INVALID_TIME",
            "Expected finite nonnegative seconds",
        ));
    }
    let pos = position(time, period, looping);
    if pos.cycle == u64::MAX {
        return Err(Status::error("INVALID_TIME", "Loop count overflow"));
    }
    Ok(pos)
}

fn position(time: f64, period: f32, looping: bool) -> Position<f64> {
    if !looping || period == 0. || time == 0. {
        return Position {
            cycle: 0,
            origin: 0.,
            local: time,
        };
    }
    let mut span = f64::from(period);
    if let Some(n) = canonical_tick(period) {
        let tick = (time * 60.).round();
        if tick <= (1u64 << 52) as f64 && time == tick / 60. {
            let (cycle, origin, local) = grid(0, tick as u64, n.into());
            return Position {
                cycle,
                origin: origin as f64 / 60.,
                local: local as f64 / 60.,
            };
        }
        span = f64::from(n) / 60.;
        // Compare to the rounded absolute seam, not a sum of rounded periods.
        let cycle = (time / span).floor();
        if cycle <= (1u64 << 52) as f64 {
            let mut origin = cycle * f64::from(n) / 60.;
            let cycle = if cycle > 0. && time <= origin {
                origin = (cycle - 1.) * f64::from(n) / 60.;
                cycle - 1.
            } else {
                cycle
            };
            return Position {
                cycle: cycle as u64,
                origin,
                local: time - origin,
            };
        }
    }
    let (cycle, local) = wrapped(time, span);
    Position {
        cycle,
        origin: time - local,
        local,
    }
}

#[test]
fn endpoint_and_its_neighbors_are_distinct() {
    for n in [62, 124, 186, 62000] {
        let t = n as f64 / 60.;
        let pos = |x| playback_position(x, 1. + 1. / 30., true).unwrap();
        assert_eq!(pos(t).cycle, n / 62 - 1);
        assert_eq!(pos(t).local, 62. / 60.);
        assert_eq!(pos(t.next_down()).cycle, n / 62 - 1);
        assert_eq!(pos(t.next_up()).cycle, n / 62);
        assert_eq!(pos((n + 1) as f64 / 60.).local, 1. / 60.);
    }
}

/// Editing sessions retain their requested tail as the start of the next step.
pub fn editing_tick(previous: Option<f64>) -> f64 {
    previous.map_or(0., |t| t + 1. / 60.)
}
pub fn integration_clock(clock: f64, previous: Option<f64>, next: f64) -> f64 {
    clock + f64::from((next - previous.unwrap_or(0.)) as f32)
}

/// Preserve exact integer ticks only when both operands are on the grid.
pub fn game_advance(start: f64, delta: f64) -> f64 {
    let a = (start * 60.).round();
    let b = (delta * 60.).round();
    if a / 60. == start && b / 60. == delta {
        (a + b) / 60.
    } else {
        start + delta
    }
}
pub fn game_elapsed(start: f64, time: f64) -> f64 {
    let a = (start * 60.).round();
    let b = (time * 60.).round();
    if a / 60. == start && b / 60. == time {
        (b - a) / 60.
    } else {
        time - start
    }
}

/// Scale integral grid steps before converting to seconds. Adjacent host
/// timestamps must not be rounded to the nearest tick.
pub(crate) fn game_scale(seconds: f64, factor: f64) -> f64 {
    if factor == 1. {
        return seconds;
    }
    let tick = (seconds * 60.).round();
    if tick / 60. == seconds {
        let scaled = tick * factor;
        if scaled.fract() == 0. {
            return scaled / 60.;
        }
    }
    seconds * factor
}

/// A host timestamp may have lost precision when the activation origin
/// was added. Recover the exact boundary only at its representable deadline.
pub(crate) fn activation_elapsed(start: f64, now: f64, speed: f64, period: f32) -> f64 {
    if start == 0. && speed == 1. {
        return now;
    }
    let elapsed = game_elapsed(start, now);
    let local = game_scale(elapsed, speed);
    if now == start || !local.is_finite() {
        return local;
    }
    // Interior keys and queue overlaps can also land on a tick. For a
    // fractional period, consider its nearest seam as well.
    let tick = (local * 60.).round();
    let mut boundary = tick / 60.;
    let mut delta = (tick / speed) / 60.;
    if period > 0. && canonical_tick(period).is_none() {
        let span = f64::from(period);
        let seam = (local / span).round() * span;
        if (seam - local).abs() < (boundary - local).abs() {
            boundary = seam;
            delta = seam / speed;
        }
    }
    if boundary == 0. {
        return local;
    }
    let deadline = game_advance(start, delta);
    if now == deadline {
        boundary
    } else if now < deadline {
        local.min(boundary.next_down())
    } else {
        local.max(boundary.next_up())
    }
}

/// The current update samples every due activation before retirement.
/// Repeated interruption may only shorten an existing deadline.
#[derive(Clone, Copy)]
pub struct Lifetime {
    end: Option<f64>,
    replaced: bool,
    fades: (f32, f32),
}
impl Lifetime {
    pub fn start(now: f64, duration: f32, looping: bool, fades: (f32, f32)) -> Self {
        Self {
            replaced: false,
            end: (!looping).then(|| game_advance(now, key_time(duration))),
            fades,
        }
    }
    /// A preview deadline must be reachable on the same f32 clock as its
    /// final sample. Keep exact canonical ticks on that clock as well.
    pub fn on_preview_clock(mut self) -> Self {
        self.end = self.end.map(|end| key_time(end as f32));
        self
    }
    pub(crate) fn fade_out(&mut self, seconds: f32) {
        self.fades.1 = seconds;
    }
    pub fn interrupt(&mut self, now: f64, enabled: bool, replaced: bool) {
        let stop = if enabled {
            game_advance(now, key_time(self.fades.1))
        } else {
            now
        };
        if self.end.is_none_or(|end| stop < end) {
            self.end = Some(stop);
            self.replaced = replaced;
        } else if self.end == Some(stop) && !replaced {
            self.replaced = false;
        }
    }
    pub fn envelope(
        self,
        now: f64,
        elapsed: f32,
        enabled: bool,
        weight: f32,
    ) -> crate::mixing::Envelope {
        crate::mixing::Envelope {
            enabled,
            elapsed,
            remaining: self.end.map(|at| game_elapsed(now, at) as f32),
            spans: self.fades,
            weight,
        }
    }
    pub fn continues(self, now: f64) -> bool {
        // Recorded SDK playback keeps an interrupted activation through
        // its deadline. The next update samples it once before removal.
        // Natural completion and explicit stops release at the deadline.
        self.end
            .is_none_or(|end| end > now || (self.replaced && end == now))
    }
}

/// Event queries include time zero at a fresh start. Scheduled previews
/// only deliver it on a wrap. Resets always include a fresh start.
#[derive(Clone, Copy, PartialEq)]
pub enum EventOrigin {
    Raw,
    Scheduled,
}

#[derive(Clone, Copy)]
pub struct Interval {
    previous: Option<Position<f64>>,
    through: Position<f64>,
    period: f64,
    start: f64,
}

impl Interval {
    pub fn new(previous: Option<Position<f64>>, through: Position<f64>, period: f32) -> Self {
        Self {
            previous,
            through,
            period: key_time(period),
            start: 0.,
        }
    }
    /// Offset the cursor and keys together. A rounded f32 span can be
    /// slightly shorter than the difference of the original endpoints.
    pub(crate) fn window(&mut self, start: f32, end: f32) -> f64 {
        let span = self.period;
        self.start = key_time(start);
        self.period = key_time(end);
        for p in self
            .previous
            .iter_mut()
            .chain(std::iter::once(&mut self.through))
        {
            p.local = if p.local >= span {
                self.period
            } else {
                game_advance(self.start, p.local).min(self.period)
            };
        }
        self.through.local
    }
    pub fn cycles(self) -> u64 {
        self.through
            .cycle
            .saturating_sub(self.previous.map_or(0, |p| p.cycle))
    }
    fn bounds(self, cycle: u64) -> (Option<f64>, f64) {
        (
            self.previous.filter(|p| p.cycle == cycle).map(|p| p.local),
            if cycle == self.through.cycle {
                self.through.local
            } else {
                self.period
            },
        )
    }

    pub fn events(
        self,
        events: &[zipzi_contract::document::MotionEvent],
        origin: EventOrigin,
    ) -> impl Iterator<Item = (u64, usize)> + '_ {
        let start = self.previous.map_or(0, |p| p.cycle);
        (start..=self.through.cycle).flat_map(move |cycle| {
            let (mut before, through) = self.bounds(cycle);
            if cycle == 0 && before.is_none() && origin == EventOrigin::Scheduled {
                before = Some(self.start);
            }
            events.iter().enumerate().filter_map(move |(index, e)| {
                let at = key_time(e.time);
                (at >= self.start
                    && e.fires_in_motion_preview()
                    && before.is_none_or(|v| at > v)
                    && at <= through)
                    .then_some((cycle, index))
            })
        })
    }

    /// A reset is idempotent within one update. Only the first tail and
    /// the next head (or a whole middle cycle) need a lookup.
    pub fn resets(self, keys: &[zipzi_contract::skeleton::PhysicsResetKey]) -> bool {
        let first = self.previous.map_or(0, |p| p.cycle);
        let crossed = |cycle| {
            let (before, through) = self.bounds(cycle);
            let i = before.map_or_else(
                || keys.partition_point(|k| key_time(k.time) < self.start),
                |t| keys.partition_point(|k| key_time(k.time) <= t),
            );
            keys.get(i).is_some_and(|k| key_time(k.time) <= through)
        };
        crossed(first) || (self.cycles() > 0 && crossed(first + 1))
    }
}

#[test]
fn physics_reset_and_event_intervals_keep_the_host_clock_precision() {
    use zipzi_contract::skeleton::PhysicsResetKey;
    let keys = [PhysicsResetKey {
        id: String::new(),
        time: 0.5,
    }];
    let at = |time| playback_position(time, 1., true).unwrap();
    let before = at(0.5_f64.next_down());
    let key = at(0.5);
    let after = at(0.5_f64.next_up());
    let events = [zipzi_contract::document::MotionEvent {
        id: String::new(),
        time: 0.5,
        value: String::new(),
        extensions: Default::default(),
        skeletal: None,
    }];
    for (previous, next) in [
        (None, before),
        (Some(before), key),
        (Some(key), after),
        (Some(after), at(2.25)),
    ] {
        let range = Interval::new(previous, next, 1.);
        assert_eq!(
            range
                .events(&events, EventOrigin::Scheduled)
                .next()
                .is_some(),
            range.resets(&keys)
        );
    }
    assert_eq!(before.local as f32, keys[0].time);
    assert!(!Interval::new(None, before, 1.).resets(&keys));
    assert!(Interval::new(Some(before), key, 1.).resets(&keys));
    assert!(!Interval::new(Some(key), after, 1.).resets(&keys));
    assert!(!Interval::new(Some(after), at(1.25), 1.).resets(&keys));
    assert!(Interval::new(Some(after), at(2.25), 1.).resets(&keys));
}
