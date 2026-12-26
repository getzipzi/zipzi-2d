//! Scheduled fades and explicit weights use the same ordered sample stream.
use crate::mixing::ease;
use std::sync::Arc;

#[derive(Clone, PartialEq)]
pub struct Expression {
    pub time: f32,
    pub id: String,
    pub slot: usize,
    pub transition: ExpressionTransition,
    pub fade_in: f32,
    pub fade_out: f32,
}
#[derive(Clone)]
struct Playing {
    activation: usize,
    started: f32,
    interrupted: bool,
    end: Option<f32>,
}

#[derive(Clone, Default)]
pub struct Expressions {
    schedule: Arc<Vec<Expression>>,
    next: usize,
    playing: Vec<Playing>,
}

#[derive(Clone, Copy)]
pub struct ExpressionSample {
    pub slot: usize,
    pub activation: usize,
    pub elapsed: f32,
    pub weight: f32,
    /// Relative contribution within a host crossfade. The whole mix is
    /// applied to the pre-expression parameters once, at its total weight.
    pub(crate) share: Option<f32>,
    incoming: f32,
}

fn mix<E>(
    layers: impl Iterator<Item = ExpressionSample>,
    mut apply: impl FnMut(usize, ExpressionSample) -> Result<(), E>,
) -> Result<(f32, f32), E> {
    let mut total = 0.;
    let mut latest = 0.;
    for (index, layer) in layers.enumerate() {
        total += layer.incoming;
        latest = layer.weight;
        apply(index, layer)?;
    }
    Ok((total.min(1.), latest))
}

impl Expressions {
    pub fn schedule(&mut self, input: Expression) {
        let i = self.schedule.partition_point(|a| a.time <= input.time);
        Arc::make_mut(&mut self.schedule).insert(i, input);
    }
    pub fn copy_schedule_from(&mut self, other: &Self) {
        self.schedule = other.schedule.clone();
    }
    pub fn first_difference(&self, other: &Self) -> Option<f32> {
        let common = self
            .schedule
            .iter()
            .zip(other.schedule.iter())
            .take_while(|(a, b)| a == b)
            .count();
        self.schedule
            .get(common)
            .into_iter()
            .chain(other.schedule.get(common))
            .map(|a| a.time)
            .min_by(f32::total_cmp)
    }
    pub fn reset(&mut self) {
        self.next = 0;
        self.playing.clear();
    }
    pub fn active_ids(&self) -> Vec<String> {
        self.playing
            .iter()
            .map(|p| self.schedule[p.activation].id.clone())
            .collect()
    }
    pub fn heap_bytes(&self) -> usize {
        self.schedule.capacity() * std::mem::size_of::<Expression>()
            + self.playing.capacity() * std::mem::size_of::<Playing>()
            + self.schedule.iter().map(|v| v.id.capacity()).sum::<usize>()
    }
    pub fn evaluate<E>(
        &mut self,
        time: f32,
        mut apply: impl FnMut(usize, &str, ExpressionSample) -> Result<(), E>,
    ) -> Result<f32, E> {
        let first = self.next;
        for (n, entry) in super::due(&self.schedule, &mut self.next, time.into(), |e| {
            e.time.into()
        })
        .iter()
        .enumerate()
        {
            if entry.transition == ExpressionTransition::Immediate {
                self.playing.clear();
            } else {
                for p in &mut self.playing {
                    p.interrupted = true;
                }
            }
            self.playing.push(Playing {
                activation: first + n,
                started: time,
                interrupted: false,
                end: None,
            });
        }
        let layers = self.playing.iter_mut().map(|p| {
            let e = &self.schedule[p.activation];
            let incoming = if e.transition == ExpressionTransition::Immediate || e.fade_in == 0. {
                1.
            } else {
                ease((time - p.started) / e.fade_in)
            };
            let outgoing = match p.end {
                Some(end) if e.fade_out != 0. => ease((end - time) / e.fade_out),
                _ => 1.,
            };
            if p.interrupted && p.end.is_none() {
                p.end = Some(time + e.fade_out);
            }
            ExpressionSample {
                slot: e.slot,
                activation: p.activation,
                elapsed: time - e.time,
                weight: incoming * outgoing,
                share: None,
                incoming,
            }
        });
        let (total, latest) = mix(layers, |i, s| apply(i, &self.schedule[s.activation].id, s))?;
        if self.playing.len() > 1 && latest >= 1. {
            self.playing.drain(..self.playing.len() - 1);
        }
        Ok(total)
    }
}

#[derive(Clone, Default)]
pub struct Weights(Vec<Weight>);
#[derive(Clone)]
struct Weight {
    slot: usize,
    value: f32,
    at: f64,
    // Explicit weights keep the ordered expression manager's merge rules.
    fade_in: Option<f32>,
    release: Option<(f64, f32)>,
}
impl Weight {
    fn sample(&self, clock: f64) -> f32 {
        let factor = |elapsed: f64, span: f32| {
            if span > 0. {
                ease(elapsed as f32 / span)
            } else {
                1.
            }
        };
        let (through, out) = self.release.map_or((clock, 1.), |(at, span)| {
            (at, 1. - factor(clock - at, span))
        });
        self.value * factor(through - self.at, self.fade_in.unwrap_or(0.)) * out
    }
}
impl Weights {
    pub fn set(&mut self, slot: usize, weight: Option<f32>, at: f64) {
        self.0.retain(|x| x.slot != slot);
        if let Some(w) = weight {
            self.0.push(Weight {
                slot,
                value: w,
                at,
                fade_in: None,
                release: None,
            });
        }
    }
    pub(crate) fn switch(
        &mut self,
        slot: Option<usize>,
        at: f64,
        transition: ExpressionTransition,
        assets: &[zipzi_contract::document::ExpressionAsset],
    ) {
        let immediate = transition == ExpressionTransition::Immediate;
        if immediate {
            self.0.clear();
        } else {
            self.0.retain_mut(|old| {
                old.release
                    .get_or_insert((at, assets[old.slot].fade_out.unwrap_or(1.)));
                old.sample(at) > 0.
            });
        }
        if let Some(slot) = slot {
            self.0.push(Weight {
                slot,
                value: 1.,
                at,
                fade_in: Some(if immediate {
                    0.
                } else {
                    assets[slot].fade_in.unwrap_or(1.)
                }),
                release: None,
            });
        }
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn evaluate<E>(
        &self,
        clock: Option<f64>,
        local: f32,
        apply: impl FnMut(usize, ExpressionSample) -> Result<(), E>,
    ) -> Result<f32, E> {
        let mut total = 0.;
        let layers = self
            .0
            .iter()
            .filter_map(|entry| {
                let weight = clock.map_or(entry.value, |t| entry.sample(t));
                (entry.release.is_none() || weight > 0.).then_some((entry, weight))
            })
            .enumerate()
            .map(|(activation, (entry, weight))| {
                total += weight;
                ExpressionSample {
                    slot: entry.slot,
                    weight,
                    share: entry
                        .fade_in
                        .map(|_| if total > 0. { weight / total } else { 0. }),
                    incoming: weight,
                    activation,
                    elapsed: clock.map_or(local, |t| (t - entry.at).max(0.) as f32),
                }
            });
        mix(layers, apply).map(|(total, _)| total)
    }
}
/// How an expression enters the runtime queue. Immediate cuts are useful for
/// paused inspection; subsequent faded activations still use authored fades.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionTransition {
    /// Blend using the expression's authored fade-in and fade-out durations.
    #[default]
    Fade,
    /// Replace the current queue at full weight on the activation frame.
    Immediate,
}

#[test]
fn expression_origin_and_fade_start_are_independent() {
    let mut queue = Expressions::default();
    queue.schedule(Expression {
        time: 0.25,
        slot: 1,
        id: "a".into(),
        transition: ExpressionTransition::Fade,
        fade_in: 0.25,
        fade_out: 0.25,
    });
    let mut log = vec![];
    for t in [0.5, 0.75] {
        queue
            .evaluate(t, |_, _, s| {
                log.push((s.elapsed, s.weight));
                Ok::<_, ()>(())
            })
            .unwrap();
    }
    assert_eq!(log, [(0.25, 0.), (0.5, 1.)]);
    let mut explicit = Weights::default();
    explicit.set(1, Some(0.5), 0.25);
    explicit
        .evaluate(Some(0.5), 0., |_, s| {
            assert_eq!((s.elapsed, s.weight), (0.25, 0.5));
            Ok::<_, ()>(())
        })
        .unwrap();
    explicit.set(1, None, 0.5);
    assert!(explicit.is_empty());
}
