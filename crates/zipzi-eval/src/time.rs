//! Shared motion clocks. Only exact grid times use integer arithmetic.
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
        self.local.min(f64::from(duration)) as f32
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
    let cycles = (delta / period).floor() as u64;
    if remainder == 0. {
        (cycles.saturating_sub(1), period)
    } else {
        (cycles, remainder)
    }
}

/// Preview timestamps originate as f32. Preserve their exact stored differences.
pub fn preview_position(start: f32, time: f32, period: f32, looping: bool) -> Position<f32> {
    let delta = elapsed(start, time).max(0.);
    if !looping || period <= 0. || delta <= period {
        return Position {
            cycle: 0,
            origin: start,
            local: delta,
        };
    }
    if let (Some(a), Some(b), Some(n)) = (
        canonical_tick(start),
        canonical_tick(time),
        canonical_tick(period),
    ) {
        let (cycle, origin, local) = grid(a.into(), b.into(), n.into());
        return Position {
            cycle,
            origin: origin as f32 / 60.,
            local: local as f32 / 60.,
        };
    }
    let (cycle, local) = wrapped(delta.into(), period.into());
    let local = local as f32;
    Position {
        cycle,
        origin: time - local,
        local,
    }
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
    if !looping || period == 0. || time == 0. {
        return Ok(Position {
            cycle: 0,
            origin: 0.,
            local: time,
        });
    }
    let mut span = f64::from(period);
    if let Some(n) = canonical_tick(period) {
        let tick = (time * 60.).round();
        if tick <= (1u64 << 52) as f64 && time == tick / 60. {
            let (cycle, origin, local) = grid(0, tick as u64, n.into());
            return Ok(Position {
                cycle,
                origin: origin as f64 / 60.,
                local: local as f64 / 60.,
            });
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
            return Ok(Position {
                cycle: cycle as u64,
                origin,
                local: time - origin,
            });
        }
    }
    if time / span >= u64::MAX as f64 {
        return Err(Status::error("INVALID_TIME", "Loop count overflow"));
    }
    let (cycle, local) = wrapped(time, span);
    Ok(Position {
        cycle,
        origin: time - local,
        local,
    })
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
}

impl Interval {
    pub(crate) fn game(
        previous: Option<Position<f64>>,
        through: Position<f64>,
        period: f32,
    ) -> Self {
        Self {
            previous,
            through,
            period: key_time(period),
        }
    }
    /// The preview updates the activation origin at every wrap, so its
    /// previous offset belongs to cycle zero of the current update.
    pub fn preview(previous: Option<f32>, through: Position<f32>, period: f32) -> Self {
        Self::game(
            previous.map(|local| Position {
                cycle: 0,
                origin: 0.,
                local: key_time(local),
            }),
            Position {
                cycle: through.cycle,
                origin: 0.,
                local: key_time(through.local),
            },
            period,
        )
    }

    pub(crate) fn cycles(self) -> u64 {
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
                before = Some(0.);
            }
            events.iter().enumerate().filter_map(move |(index, e)| {
                let at = key_time(e.time);
                (e.fires_in_motion_preview() && before.is_none_or(|v| at > v) && at <= through)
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
            let i = before.map_or(0, |t| keys.partition_point(|k| key_time(k.time) <= t));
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
        let range = Interval::game(previous, next, 1.);
        assert_eq!(
            range
                .events(&events, EventOrigin::Scheduled)
                .next()
                .is_some(),
            range.resets(&keys)
        );
    }
    assert_eq!(before.local as f32, keys[0].time);
    assert!(!Interval::game(None, before, 1.).resets(&keys));
    assert!(Interval::game(Some(before), key, 1.).resets(&keys));
    assert!(!Interval::game(Some(key), after, 1.).resets(&keys));
    assert!(!Interval::game(Some(after), at(1.25), 1.).resets(&keys));
    assert!(Interval::game(Some(after), at(2.25), 1.).resets(&keys));
}
