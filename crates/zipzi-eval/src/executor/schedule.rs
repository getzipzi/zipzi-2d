//! Stable command order and the lifecycle of a scheduled motion.
use crate::{
    mixing::Envelope,
    time::{self, Interval, Lifetime, Position},
    Status,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Timing {
    pub speed: f64,
    pub duration: f32,
    pub period: f32,
    pub looping: bool,
    pub fades: (f32, f32),
    pub enabled: bool,
    pub weight: f32,
}

/// Preview deadlines must be representable on the f32 clock.
#[derive(Clone, Copy)]
pub enum Clock {
    Preview { time: f32, fades: bool },
    Host(f64),
}
impl Clock {
    fn now(self) -> f64 {
        match self {
            Self::Preview { time, .. } => time::key_time(time),
            Self::Host(t) => t,
        }
    }
    fn deadline(self, lifetime: Lifetime) -> Lifetime {
        match self {
            Self::Preview { .. } => lifetime.on_preview_clock(),
            Self::Host(_) => lifetime,
        }
    }
    fn enabled(self, enabled: bool) -> bool {
        match self {
            Self::Preview { fades, .. } => fades,
            Self::Host(_) => enabled,
        }
    }
}
#[derive(Clone)]
enum Control {
    Pause(u64, bool),
    Cancel(u64),
}
pub(crate) type Transitions = Arc<std::collections::HashMap<(usize, usize), f32>>;
#[derive(Clone)]
struct Command<T> {
    motion: usize,
    after: Option<(u64, f64)>,
    transitions: Option<Transitions>,
    control: Option<Control>,
    at: f64,
    serial: u64,
    lane: u32,
    start: Option<(T, Timing)>,
}
#[derive(Clone)]
pub struct Queue<T> {
    entries: Arc<Vec<Command<T>>>,
}
impl<T> Default for Queue<T> {
    fn default() -> Self {
        Self {
            entries: Arc::default(),
        }
    }
}
impl<T> Queue<T> {
    pub fn push(&mut self, at: f64, lane: u32, start: Option<(T, Timing)>) -> u64
    where
        T: Clone,
    {
        self.insert(at, lane, start, None)
    }
    pub(crate) fn schedule(
        &mut self,
        at: f64,
        lane: u32,
        entry: (T, Timing),
        motion: usize,
        after: Option<(u64, f64)>,
        transitions: &Transitions,
    ) -> u64
    where
        T: Clone,
    {
        let serial = self.push(at, lane, Some(entry));
        let index = self.entries.partition_point(|c| c.at <= at) - 1;
        let c = &mut Arc::make_mut(&mut self.entries)[index];
        c.after = after;
        c.motion = motion;
        c.transitions = (!transitions.is_empty()).then(|| transitions.clone());
        serial
    }
    pub(crate) fn pause(&mut self, at: f64, id: u64, paused: bool)
    where
        T: Clone,
    {
        self.insert(at, 0, None, Some(Control::Pause(id, paused)));
    }
    pub(crate) fn cancel(&mut self, at: f64, id: u64)
    where
        T: Clone,
    {
        self.insert(at, 0, None, Some(Control::Cancel(id)));
    }
    pub(crate) fn due_by(&self, index: usize, time: f64) -> bool {
        self.entries[index].at <= time
    }
    pub(crate) fn playback(&self, id: u64) -> Option<(usize, &T, Timing)> {
        let (index, cmd) = self
            .entries
            .iter()
            .enumerate()
            .find(|(_, c)| c.serial == id)?;
        cmd.start.as_ref().map(|(a, m)| (index, a, *m))
    }
    fn insert(
        &mut self,
        at: f64,
        lane: u32,
        start: Option<(T, Timing)>,
        control: Option<Control>,
    ) -> u64
    where
        T: Clone,
    {
        let entries = Arc::make_mut(&mut self.entries);
        let serial = entries.len() as u64;
        let index = entries.partition_point(|c| c.at <= at);
        entries.insert(
            index,
            Command {
                motion: 0,
                after: None,
                transitions: None,
                control,
                at,
                serial,
                lane,
                start,
            },
        );
        serial
    }
    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
    pub fn starts(&self) -> impl Iterator<Item = &T> {
        self.entries
            .iter()
            .filter_map(|c| c.start.as_ref().map(|s| &s.0))
    }
    pub fn heap_bytes(&self) -> usize {
        self.entries.capacity() * std::mem::size_of::<Command<T>>()
    }
}

#[derive(Clone)]
struct Active {
    paused: Option<f64>,
    interruption: Option<Interruption>,
    announced: bool,
    index: usize,
    start: f64,
    lifetime: Lifetime,
    previous: Option<Position<f64>>,
}
impl Active {
    fn clock(&self, now: f64, speed: f64) -> f64 {
        let host = self.paused.unwrap_or(now);
        if speed == 1. {
            host
        } else {
            time::game_advance(self.start, time::game_elapsed(self.start, host) * speed)
        }
    }
    fn pause(&mut self, now: f64, paused: bool) {
        if paused {
            self.paused.get_or_insert(now);
        } else if let Some(at) = self.paused.take() {
            let delay = time::game_elapsed(at, now);
            self.start = time::game_advance(self.start, delay);
            self.lifetime.shift(delay);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interruption {
    ReplacedBy(u64),
    Stopped,
    Cancelled,
}

#[derive(Clone, Default)]
pub struct Scheduler {
    waiting: Vec<usize>,
    cancelled: std::collections::HashSet<u64>,
    pub(crate) cancellations: Vec<u64>,
    next: usize,
    active: Vec<Active>,
}
pub struct Sample {
    pub(crate) started: bool,
    pub(crate) paused: bool,
    pub(crate) ended: bool,
    pub(crate) interruption: Option<Interruption>,
    pub(crate) interrupted: bool,
    pub(crate) looping: bool,
    pub(crate) period: f32,
    pub index: usize,
    pub serial: u64,
    pub position: Position<f64>,
    pub interval: Interval,
    pub envelope: Envelope,
}

pub fn due<'a, T>(
    entries: &'a [T],
    next: &mut usize,
    through: f64,
    at: impl Fn(&T) -> f64,
) -> &'a [T] {
    let first = *next;
    while entries.get(*next).is_some_and(|c| at(c) <= through) {
        *next += 1;
    }
    &entries[first..*next]
}
impl Scheduler {
    pub(crate) fn queued(&self, index: usize, serial: u64) -> bool {
        !self.consumed(index) && !self.cancelled.contains(&serial)
    }
    pub(crate) fn cancelled(&self, serial: u64) -> bool {
        self.cancelled.contains(&serial)
    }
    pub(crate) fn consumed(&self, index: usize) -> bool {
        index < self.next && !self.waiting.contains(&index)
    }
    pub fn pending<T>(&self, queue: &Queue<T>, target: f64) -> bool {
        queue.entries.get(self.next).is_some_and(|c| c.at <= target)
    }
    pub fn heap_bytes(&self) -> usize {
        self.active.capacity() * std::mem::size_of::<Active>()
    }
    pub fn active<'a, T>(&'a self, queue: &'a Queue<T>) -> impl Iterator<Item = &'a T> {
        self.active
            .iter()
            .map(|a| &queue.entries[a.index].start.as_ref().unwrap().0)
    }
    pub fn event_bound<T>(&self, queue: &Queue<T>, time: f32, count: impl Fn(&T) -> usize) -> f64 {
        self.active
            .iter()
            .map(|a| {
                let (input, m) = queue.entries[a.index].start.as_ref().unwrap();
                if !m.looping || count(input) == 0 {
                    return 0.;
                }
                let position = time::preview_position(a.start as f32, time, m.period, true);
                let interval = Interval::new(a.previous, position, m.period);
                (interval.cycles() as f64 + 1.) * count(input) as f64
            })
            .sum()
    }
    fn start<T>(&mut self, queue: &Queue<T>, index: usize, clock: Clock) {
        let now = clock.now();
        let c = &queue.entries[index];
        let mut incoming = None;
        for old in &mut self.active {
            let previous = &queue.entries[old.index];
            if previous.lane != c.lane {
                continue;
            }
            let m = &previous.start.as_ref().unwrap().1;
            if old.interruption.is_none() {
                if let Some(mix) = c
                    .transitions
                    .as_ref()
                    .and_then(|pairs| pairs.get(&(previous.motion, c.motion)))
                {
                    old.lifetime.fade_out(*mix);
                    incoming = Some(*mix);
                }
            }
            old.pause(now, false);
            old.interruption.get_or_insert(if c.start.is_some() {
                Interruption::ReplacedBy(c.serial)
            } else {
                Interruption::Stopped
            });
            old.lifetime.interrupt(
                old.clock(now, m.speed),
                clock.enabled(m.enabled),
                c.start.is_some(),
            );
            old.lifetime = clock.deadline(old.lifetime);
        }
        if let Some((_, m)) = &c.start {
            self.active.push(Active {
                paused: None,
                interruption: None,
                announced: false,
                index,
                start: now,
                lifetime: clock.deadline(Lifetime::start(
                    now,
                    m.duration,
                    m.looping,
                    (incoming.unwrap_or(m.fades.0), m.fades.1),
                )),
                previous: None,
            });
        }
    }
    /// Sample before retiring. Commands may only be inserted after the
    /// consumed prefix, so the active indices remain valid after appends.
    pub fn step<T, E>(
        &mut self,
        queue: &Queue<T>,
        clock: Clock,
        error: impl Fn(Status) -> E,
        mut sample: impl FnMut(&T, Sample) -> Result<(), E>,
    ) -> Result<bool, E> {
        let now = clock.now();
        self.cancellations.clear();
        let base = self.next;
        for (n, c) in due(&queue.entries, &mut self.next, now, |c| c.at)
            .iter()
            .enumerate()
        {
            if let Some(control) = &c.control {
                let id = match *control {
                    Control::Pause(id, _) | Control::Cancel(id) => id,
                };
                if let Some(active) = self
                    .active
                    .iter_mut()
                    .find(|a| queue.entries[a.index].serial == id)
                {
                    match *control {
                        Control::Pause(_, paused) => active.pause(now, paused),
                        Control::Cancel(_) => {
                            active.pause(now, false);
                            active.interruption.get_or_insert(Interruption::Cancelled);
                            let speed = queue.entries[active.index].start.as_ref().unwrap().1.speed;
                            active
                                .lifetime
                                .interrupt(active.clock(now, speed), false, false);
                        }
                    }
                } else if matches!(control, Control::Cancel(_))
                    && queue
                        .playback(id)
                        .is_some_and(|(i, ..)| i > base + n || self.waiting.contains(&i))
                    && self.cancelled.insert(id)
                {
                    self.cancellations.push(id);
                }
                continue;
            }
            if self.cancelled.contains(&c.serial) {
                continue;
            }
            let index = base + n;
            if c.after.is_some() {
                self.waiting.push(index);
            } else {
                self.start(queue, index, clock);
            }
        }
        // Relative commands wait on the predecessor's local playback clock.
        // The first eligible update samples both sides of the handoff.
        let mut keep = 0;
        for n in 0..self.waiting.len() {
            let index = self.waiting[n];
            let cmd = &queue.entries[index];
            if self.cancelled.contains(&cmd.serial) {
                continue;
            }
            let (id, overlap) = cmd.after.unwrap();
            let state = self
                .active
                .iter()
                .find(|a| queue.entries[a.index].serial == id);
            let waiting = match state {
                Some(parent) if parent.interruption.is_none() => {
                    let m = &queue.entries[parent.index].start.as_ref().unwrap().1;
                    let local = time::game_elapsed(parent.start, parent.clock(now, m.speed));
                    let cycle = parent.previous.map_or(0, |p| p.cycle);
                    let end = time::key_time(m.period) * (cycle + 1) as f64;
                    if parent.paused.is_none() && local >= time::game_elapsed(overlap, end) {
                        self.start(queue, index, clock);
                        continue;
                    }
                    true
                }
                None => queue.playback(id).is_some_and(|(i, ..)| self.queued(i, id)),
                _ => false,
            };
            if waiting {
                self.waiting[keep] = index;
                keep += 1;
            } else if self.cancelled.insert(cmd.serial) {
                self.cancellations.push(cmd.serial);
            }
        }
        self.waiting.truncate(keep);
        let updated = !self.active.is_empty();
        for a in &mut self.active {
            let c = &queue.entries[a.index];
            let (input, m) = c.start.as_ref().unwrap();
            let current = a.clock(now, m.speed);
            let local = time::game_elapsed(a.start, current);
            let pos = match clock {
                Clock::Preview { time, .. } => {
                    time::preview_position(a.start as f32, time, m.period, m.looping)
                }
                Clock::Host(_) => {
                    time::playback_position(local, m.period, m.looping).map_err(&error)?
                }
            };
            let elapsed = local - a.previous.map_or(0., |p| p.origin);
            let envelope =
                a.lifetime
                    .envelope(current, elapsed as f32, clock.enabled(m.enabled), m.weight);
            let interval = Interval::new(a.previous, pos, m.period);
            sample(
                input,
                Sample {
                    started: a.previous.is_none(),
                    paused: a.paused.is_some(),
                    ended: !a.lifetime.continues(current),
                    interruption: a.interruption,
                    interrupted: a.interruption.is_some() && !a.announced,
                    looping: m.looping,
                    period: m.period,
                    index: a.index,
                    serial: c.serial,
                    position: Position {
                        origin: time::game_advance(a.start, pos.origin),
                        ..pos
                    },
                    interval,
                    envelope,
                },
            )?;
            a.announced = a.interruption.is_some();
            a.previous = Some(pos);
        }
        self.active.retain(|a| {
            a.lifetime
                .continues(a.clock(now, queue.entries[a.index].start.as_ref().unwrap().1.speed))
        });
        Ok(updated)
    }
}

impl Sample {
    pub fn events<'a>(
        &self,
        events: &'a [zipzi_contract::document::MotionEvent],
    ) -> impl Iterator<Item = (u64, usize)> + 'a {
        self.interval.events(events, time::EventOrigin::Scheduled)
    }
    pub fn reset(
        &self,
        tracks: &std::collections::BTreeMap<
            String,
            zipzi_contract::skeleton::SkeletalKeyTrack<zipzi_contract::skeleton::PhysicsResetKey>,
        >,
        springs: &mut crate::physics::SkeletalPhysics,
        mut record: impl FnMut(&str),
    ) {
        for (id, track) in tracks {
            if self.interval.resets(&track.keys) {
                springs.reset_constraint(id);
                record(&track.id);
            }
        }
    }
}
#[test]
fn committed_command_indices_survive_earlier_future_appends_and_lane_stops() {
    let mut queue = Queue::default();
    let start = |id| {
        Some((
            id,
            Timing {
                speed: 1.,
                duration: 1.,
                period: 1.,
                looping: false,
                fades: (0., 0.),
                enabled: false,
                weight: 1.,
            },
        ))
    };
    queue.push(0., 0, start(1));
    queue.push(0.75, 1, start(2));
    let mut state = Scheduler::default();
    let run = |state: &mut Scheduler, queue: &Queue<u32>, time| {
        let mut samples = vec![];
        state
            .step(queue, Clock::Host(time), std::convert::identity, |id, s| {
                samples.push((*id, s.serial, s.position.local));
                Ok(())
            })
            .unwrap();
        samples
    };
    assert_eq!(run(&mut state, &queue, 0.), [(1, 0, 0.)]);
    let saved = queue.clone();
    queue.push(0.25, 0, None);
    queue.push(0.25, 1, start(3));
    assert_eq!(run(&mut state, &queue, 0.25), [(1, 0, 0.25), (3, 3, 0.)]);
    assert_eq!(state.active(&queue).copied().collect::<Vec<_>>(), [3]);
    assert_eq!(run(&mut state, &queue, 0.75), [(3, 3, 0.5), (2, 1, 0.)]);
    assert_eq!(saved.len(), 2);
}
