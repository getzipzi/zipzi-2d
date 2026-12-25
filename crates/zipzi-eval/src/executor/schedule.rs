//! Stable command order and the lifecycle of a scheduled motion.
use crate::{
    mixing::Envelope,
    time::{self, Interval, Lifetime, Position},
    Status,
};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct Timing {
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
struct Command<T> {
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
        let entries = Arc::make_mut(&mut self.entries);
        let serial = entries.len() as u64;
        let index = entries.partition_point(|c| c.at <= at);
        entries.insert(
            index,
            Command {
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
    index: usize,
    start: f64,
    lifetime: Lifetime,
    previous: Option<Position<f64>>,
}
#[derive(Clone, Default)]
pub struct Scheduler {
    next: usize,
    active: Vec<Active>,
}
pub struct Sample {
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
        let base = self.next;
        for (n, c) in due(&queue.entries, &mut self.next, now, |c| c.at)
            .iter()
            .enumerate()
        {
            for old in &mut self.active {
                let previous = &queue.entries[old.index];
                if previous.lane != c.lane {
                    continue;
                }
                let m = &previous.start.as_ref().unwrap().1;
                old.lifetime
                    .interrupt(now, clock.enabled(m.enabled), c.start.is_some());
                old.lifetime = clock.deadline(old.lifetime);
            }
            if let Some((_, m)) = &c.start {
                self.active.push(Active {
                    index: base + n,
                    start: now,
                    lifetime: clock.deadline(Lifetime::start(now, m.duration, m.looping, m.fades)),
                    previous: None,
                });
            }
        }
        let updated = !self.active.is_empty();
        for a in &mut self.active {
            let c = &queue.entries[a.index];
            let (input, m) = c.start.as_ref().unwrap();
            let local = time::game_elapsed(a.start, now);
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
                    .envelope(now, elapsed as f32, clock.enabled(m.enabled), m.weight);
            let interval = Interval::new(a.previous, pos, m.period);
            sample(
                input,
                Sample {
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
            a.previous = Some(pos);
        }
        self.active.retain(|a| a.lifetime.continues(now));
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
