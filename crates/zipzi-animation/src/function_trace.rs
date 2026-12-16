//! Optional, single-step observer. A trace belongs to one isolated replay and
//! is never kept in a checkpoint or shared between activations.
use crate::{AnimationError, MotionOperation, MotionSnapshot};
use serde::Serialize;
use std::collections::HashMap;
use zipzi_core::{
    function::{ControlFrame, FunctionSource, SourceKind as K, SourceStatus},
    state::DocumentState,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize)]
pub struct Contribution {
    /// Index in FunctionTrace.sources. A source can execute more than once.
    pub source: usize,
    /// Ordinal in the source input list when inspecting a multi-axis grid.
    pub input: Option<usize>,
    /// Zero-based index in the ordered motion or expression schedule.
    pub activation: Option<usize>,
    /// One-based physics substep. None at final interpolation.
    pub substep: Option<u32>,
    pub before: Option<f32>,
    pub value: Option<f32>,
    pub weight: Option<f32>,
    pub after: Option<f32>,
    /// Expression entries contribute components to a single manager write.
    pub manager_weight: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Participation {
    Applied,
    Inactive,
    Bypassed,
    Unavailable,
    NoStep,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionTrace {
    pub operation: MotionOperation,
    pub step: u32,
    pub sources: Vec<FunctionSource>,
    pub states: Vec<crate::CallState>,
    pub participation: Vec<Participation>,
    pub contributions: Vec<Contribution>,
    #[serde(skip)]
    addresses: HashMap<String, Vec<usize>>,
    #[serde(skip)]
    expression_rows: HashMap<String, Vec<usize>>,
}

impl FunctionTrace {
    pub(crate) fn new(
        sources: Vec<FunctionSource>,
        operation: MotionOperation,
        enabled: bool,
    ) -> Self {
        let participation = sources
            .iter()
            .map(|source| {
                if source.status != SourceStatus::Available {
                    Participation::Unavailable
                } else if matches!(source.kind, K::PhysicsInput | K::PhysicsOutput) {
                    if enabled {
                        Participation::NoStep
                    } else {
                        Participation::Bypassed
                    }
                } else {
                    Participation::Inactive
                }
            })
            .collect();
        let mut addresses = HashMap::<String, Vec<usize>>::new();
        for (i, s) in sources.iter().enumerate() {
            addresses.entry(s.record.clone()).or_default().push(i);
        }
        Self {
            addresses,
            expression_rows: Default::default(),
            operation,
            step: 0,
            states: Vec::new(),
            sources,
            participation,
            contributions: Vec::new(),
        }
    }

    pub(crate) fn write(&mut self, kind: K, owner: &str, record: &str, mut item: Contribution) {
        let Some(rows) = self.addresses.get(record) else {
            return;
        };
        if let Some(&i) = rows
            .iter()
            .find(|&&i| self.sources[i].kind == kind && self.sources[i].owner == owner)
        {
            if self.contributions.len() <= 100_000 && kind == K::Expression {
                if let Some(target) = &self.sources[i].target {
                    self.expression_rows
                        .entry(target.clone())
                        .or_default()
                        .push(self.contributions.len());
                }
            }
            item.source = i;
            self.push(item);
        }
    }

    fn push(&mut self, item: Contribution) {
        // Limit expansion before Runtime serializes a task result.
        if self.contributions.len() <= 100_000 {
            self.participation[item.source] = Participation::Applied;
            self.contributions.push(item);
        }
    }

    pub(crate) fn expression_result(&mut self, target: &str, after: f32, weight: f32) {
        if let Some(rows) = self.expression_rows.remove(target) {
            for i in rows {
                self.contributions[i].after = Some(after);
                self.contributions[i].manager_weight = Some(weight);
            }
        }
    }

    pub(crate) fn physics_output(
        &mut self,
        slots: &zipzi_core::state::PhysicsGroupSlots,
        index: usize,
        substep: Option<u32>,
        weight: f32,
        result: &crate::PhysicsOutputSnapshot,
    ) {
        self.write(
            K::PhysicsOutput,
            &slots.group_id,
            &slots.outputs.runtime_to_native[index],
            Contribution {
                substep,
                before: Some(result.before),
                value: Some(result.raw),
                weight: Some(weight / 100.),
                after: Some(result.after),
                ..Default::default()
            },
        );
    }

    pub(crate) fn controls(&mut self, frame: &ControlFrame) {
        for c in &frame.contributions {
            self.write(
                K::Control,
                zipzi_core::function::CHARACTER_INSTANCE,
                &c.application,
                Contribution {
                    value: c.source.scalar(),
                    before: Some(c.before),
                    after: Some(c.after),
                    weight: c.weight,
                    ..Default::default()
                },
            );
        }
    }

    pub(crate) fn finish(
        &mut self,
        doc: &DocumentState,
        s: &MotionSnapshot,
    ) -> Result<(), AnimationError> {
        for i in 0..self.sources.len() {
            let source = &self.sources[i];
            if source.status != SourceStatus::Available {
                continue;
            }
            match source.kind {
                K::Shape => {
                    for j in 0..source.inputs.len() {
                        let value = s.parameters.get(&self.sources[i].inputs[j]).copied();
                        self.push(Contribution {
                            source: i,
                            input: Some(j),
                            value,
                            ..Default::default()
                        });
                    }
                }
                K::PoseEntry | K::PoseLink => {
                    let Some(after) = source
                        .target
                        .as_ref()
                        .and_then(|target| s.part_opacities.get(target))
                        .copied()
                    else {
                        continue;
                    };
                    let value = source
                        .inputs
                        .first()
                        .and_then(|id| {
                            if source.kind == K::PoseLink {
                                s.part_opacities.get(id)
                            } else if doc.parameter(id).is_some() {
                                s.parameters.get(id)
                            } else {
                                s.part_opacity_channels.get(id)
                            }
                        })
                        .copied();
                    self.push(Contribution {
                        source: i,
                        value,
                        after: Some(after),
                        ..Default::default()
                    });
                }
                _ => {}
            }
        }
        self.addresses = HashMap::new();
        self.expression_rows = HashMap::new();
        if self.contributions.len() > 100_000 {
            return Err(AnimationError::Evaluation(
                "Function trace limit exceeded".into(),
            ));
        }
        Ok(())
    }
}
