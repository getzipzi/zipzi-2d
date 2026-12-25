//! Join the observed candidate, actual solver read and intervening writes.
//! Only the optional trace walks this data. No functions are sampled here.
use super::*;
use zipzi_core::skeleton::{Channel, ConstraintChannel as C, RigFunctionTrace};

#[derive(Clone, Debug, Serialize)]
pub struct ConstraintDecision {
    pub source: usize,
    /// Index in rig.reads, or simulation.reads for a spring input.
    pub read: Option<usize>,
    pub simulation: bool,
    /// The function supplied the base, including a base used by a partial blend.
    pub function_read: bool,
    /// The actual animation track IDs, in activation order.
    pub tracks: Vec<String>,
    /// Index in the corresponding writes list for a complete replacement.
    pub replaced_by_slider: Option<usize>,
}

impl FunctionTrace {
    pub(super) fn constraint_inputs(&mut self, pose: &RigFunctionTrace) {
        let mut tracks: HashMap<(&str, C), Vec<&str>> = HashMap::new();
        for c in &self.contributions {
            let s = &self.sources[c.source];
            if let (K::Motion, Some(id), Some(Channel::Constraint(ch))) =
                (s.kind, &s.target, s.channel)
            {
                let rows = tracks.entry((id.as_str(), ch)).or_default();
                if c.weight == Some(1.) {
                    rows.clear();
                }
                rows.push(&s.record);
            }
        }
        for (simulation, rig) in [(false, Some(pose)), (true, self.simulation.as_ref())] {
            let Some(rig) = rig else { continue };
            let reads = rig
                .reads
                .iter()
                .enumerate()
                .map(|(i, r)| ((r.constraint.as_str(), r.channel), (i, r)))
                .collect::<HashMap<_, _>>();
            let mut replaced = HashMap::new();
            for (i, w) in rig.writes.iter().enumerate() {
                let Some((id, ch)) = &w.constraint else {
                    continue;
                };
                let step = &rig.sliders[w.step];
                let key = (id.as_str(), *ch);
                if !step.additive
                    && step.mix == 1.
                    && reads.get(&key).is_some_and(|(_, r)| i < r.preceding_writes)
                {
                    replaced.insert(key, i);
                }
            }
            for c in &pose.candidates {
                if (c.channel.simulation_input() && self.simulation.is_some()) != simulation {
                    continue;
                }
                let Some(&source) = self.addresses.get(&c.application).and_then(|rows| {
                    rows.iter()
                        .find(|&&i| self.sources[i].kind == K::ConstraintInput)
                }) else {
                    continue;
                };
                let key = (c.constraint.as_str(), c.channel);
                let read = reads.get(&key).copied();
                let result = read.map(|(_, r)| r);
                let animated = result.is_some_and(|r| r.track.is_some());
                let slider = replaced.get(&key).copied();
                let muted = reads
                    .get(&(key.0, C::Mix))
                    .is_some_and(|(_, r)| r.value == 0.);
                let status = if c.value.is_none() {
                    Participation::Inactive
                } else if rig.disabled.contains(&c.constraint) {
                    Participation::Disabled
                } else if animated || slider.is_some() {
                    Participation::Overridden
                } else if muted {
                    Participation::ZeroWeight
                } else if c.channel.simulation_input() && !simulation {
                    Participation::Bypassed
                } else if c.channel.simulation_input() && !result.is_some_and(|r| r.consumed) {
                    Participation::NoStep
                } else if result.is_some_and(|r| r.consumed) {
                    Participation::Applied
                } else {
                    Participation::NotExecuted
                };
                self.constraint_decisions.push(ConstraintDecision {
                    source,
                    read: read.map(|(i, _)| i),
                    simulation,
                    function_read: result.is_some_and(|r| r.driven.is_some()) && !animated,
                    tracks: if animated {
                        tracks
                            .get(&key)
                            .into_iter()
                            .flatten()
                            .map(|s| s.to_string())
                            .collect()
                    } else {
                        vec![]
                    },
                    replaced_by_slider: slider,
                });
                self.participation[source] = status;
                if c.value.is_some() && self.contributions.len() <= 100_000 {
                    self.contributions.push(Contribution {
                        source,
                        before: result.map(|r| r.setup),
                        value: c.value,
                        after: result.map(|r| r.value),
                        ..Default::default()
                    });
                }
            }
        }
    }
}
