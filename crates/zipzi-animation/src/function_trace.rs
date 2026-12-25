//! Optional, single-step observer. A trace belongs to one isolated replay and
//! is never kept in a checkpoint or shared between activations.
mod constraints;
use crate::{AnimationError, MotionOperation, MotionSnapshot};
pub use constraints::ConstraintDecision;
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
    pub elapsed: Option<f32>,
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
    NotExecuted,
    Overridden,
    ZeroWeight,
    Excluded,
    Disabled,
}

#[derive(Debug, Clone, Serialize)]
pub struct ClipRead {
    parameter: String,
    value: f32,
    /// Index of the last executed write. None identifies the editing default.
    writer: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FunctionTrace {
    pub operation: MotionOperation,
    pub step: u32,
    pub sources: Vec<FunctionSource>,
    pub states: Vec<crate::CallState>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rig: Option<zipzi_core::skeleton::RigFunctionTrace>,
    /// Reads while advancing springs, kept separate from the subsequent pose solve.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub simulation: Option<zipzi_core::skeleton::RigFunctionTrace>,
    pub constraint_decisions: Vec<ConstraintDecision>,
    #[serde(skip)]
    pub(crate) pose_activations: Vec<usize>,
    #[serde(skip)]
    pub(crate) defer_rig: bool,
    /// Actual clip coordinates per executed motion application, in seconds.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub clip_times: HashMap<String, f32>,
    /// One list per observed write, in contribution order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub clip_reads: Vec<Vec<ClipRead>>,
    pub participation: Vec<Participation>,
    pub contributions: Vec<Contribution>,
    /// Indexed by contribution position. A numeric value cannot represent clear vs no write.
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub discrete: std::collections::BTreeMap<usize, zipzi_core::skeleton::DiscreteWrite>,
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
                } else if source.kind == K::ConstraintInput {
                    Participation::NotExecuted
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
            rig: None,
            simulation: None,
            constraint_decisions: Vec::new(),
            pose_activations: Vec::new(),
            defer_rig: false,
            sources,
            clip_times: HashMap::new(),
            clip_reads: Vec::new(),
            participation,
            contributions: Vec::new(),
            discrete: Default::default(),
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
            self.participation[item.source] = match self.sources[item.source].kind {
                K::Control if item.value.is_none() || item.weight.is_none() => {
                    Participation::Inactive
                }
                K::Control | K::Bone | K::RigConstraint if item.weight == Some(0.) => {
                    Participation::ZeroWeight
                }
                _ => Participation::Applied,
            };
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

    pub(crate) fn model_opacity(&mut self, overridden: bool, value: f32) {
        for i in 0..self.sources.len() {
            let s = &self.sources[i];
            if s.kind == K::Shape
                && s.property == Some(zipzi_core::function::PropertyKey::ModelOpacity)
            {
                if overridden {
                    self.participation[i] = Participation::Overridden;
                } else {
                    self.push(Contribution {
                        source: i,
                        before: Some(1.),
                        value: Some(value),
                        after: Some(value),
                        weight: Some(1.),
                        ..Default::default()
                    });
                }
            }
        }
    }

    pub(crate) fn local_appearance(&mut self, frame: &zipzi_core::DrawableFrame) {
        for i in 0..self.sources.len() {
            let s = &self.sources[i];
            let (Some(channel), Some(target)) = (s.mesh_channel, s.target.as_deref()) else {
                continue;
            };
            if s.kind != K::Shape || s.status != SourceStatus::Available {
                continue;
            }
            let Some(local) = frame.local_appearance.get(target) else {
                continue;
            };
            let Some(delta) = local.offsets[channel as usize] else {
                self.participation[i] = Participation::Inactive;
                continue;
            };
            let before = channel.get(local.ordinary);
            let after = channel.get(local.character);
            self.push(Contribution {
                source: i,
                before: Some(before),
                after: Some(after),
                value: Some(delta),
                weight: Some(1.),
                ..Default::default()
            });
        }
    }
    pub(crate) fn needs_rig(&self) -> bool {
        self.sources.iter().any(|s| {
            matches!(
                s.kind,
                K::Slider
                    | K::RigConstraint
                    | K::DrawOrder
                    | K::SlotColor
                    | K::ConstraintInput
                    | K::Bone
                    | K::Attachment
                    | K::Sequence
            ) || s.mesh_channel.is_some()
                || s.kind == K::Shape
                    && s.property.as_ref().is_some_and(|key| {
                        key.scene_scalar().is_some()
                            || matches!(
                                key,
                                zipzi_core::function::PropertyKey::MeshAppearance { .. }
                            )
                    })
                || (s.kind == K::Motion && s.channel.is_none())
                || matches!(
                    s.channel,
                    Some(
                        zipzi_core::skeleton::Channel::Constraint(_)
                            | zipzi_core::skeleton::Channel::Bone(_)
                    )
                )
        })
    }

    pub(crate) fn discrete_write(
        &mut self,
        kind: K,
        owner: &str,
        write: zipzi_core::skeleton::DiscreteWrite,
        activation: Option<usize>,
        weight: f32,
    ) {
        let index = self.contributions.len();
        let Some(&source) = self.addresses.get(&write.application).and_then(|ids| {
            ids.iter().find(|&&i| {
                let row = &self.sources[i];
                row.kind == kind
                    && row.owner == owner
                    && row.target.as_deref() == Some(write.target.as_str())
            })
        }) else {
            return;
        };
        self.push(Contribution {
            source,
            activation,
            weight: Some(weight),
            elapsed: write.position.seconds(),
            ..Default::default()
        });
        if let Some(c) = self.contributions.get(index) {
            if write.overridden || weight < 0.5 {
                self.participation[c.source] = Participation::Overridden;
            }
            self.discrete.insert(index, write);
        }
    }

    /// Direct tracks and nested calls write in order within one motion sample.
    /// Only executed writes can replace an earlier selection, including a clear.
    pub(crate) fn finish_motion_discrete(&mut self, start: usize) {
        let mut written = std::collections::HashSet::new();
        for (&index, write) in self.discrete.range_mut(start..).rev() {
            if !written.insert((std::mem::discriminant(&write.value), write.target.as_str())) {
                write.overridden = true;
                self.participation[self.contributions[index].source] = Participation::Overridden;
            }
        }
    }

    pub(crate) fn rig_writes(&mut self, mut trace: zipzi_core::skeleton::RigFunctionTrace) {
        for write in std::mem::take(&mut trace.shape_scalars) {
            self.write(
                K::Shape,
                zipzi_core::function::CHARACTER_INSTANCE,
                &write.application,
                Contribution {
                    value: Some(write.value),
                    before: write.before,
                    after: write.after,
                    weight: Some(1.),
                    ..Default::default()
                },
            );
        }
        for i in 0..self.sources.len() {
            let source = &self.sources[i];
            if source.kind != K::Shape
                || source.mesh_channel.is_some()
                || source.status != SourceStatus::Available
            {
                continue;
            }
            if let Some(zipzi_core::function::PropertyKey::MeshAppearance { mesh, channel }) =
                &source.property
            {
                if let Some(value) = trace
                    .mesh_scalars
                    .get(mesh)
                    .and_then(|a| a[*channel as usize])
                {
                    self.push(Contribution {
                        source: i,
                        value: Some(value),
                        after: Some(value),
                        weight: Some(1.),
                        ..Default::default()
                    });
                }
            }
        }
        trace.mesh_scalars.clear();
        for write in std::mem::take(&mut trace.discrete) {
            let kind = match write.value {
                zipzi_core::skeleton::DiscreteValue::SlotOrder { .. }
                | zipzi_core::skeleton::DiscreteValue::MeshOrder { .. } => K::DrawOrder,
                zipzi_core::skeleton::DiscreteValue::Sequence { .. } => K::Sequence,
                zipzi_core::skeleton::DiscreteValue::Attachment { .. } => K::Attachment,
            };
            self.discrete_write(
                kind,
                zipzi_core::function::CHARACTER_INSTANCE,
                write,
                None,
                1.,
            );
        }
        for w in std::mem::take(&mut trace.slot_colors) {
            let Some(&source) = self.addresses.get(&w.application).and_then(|entries| {
                entries
                    .iter()
                    .find(|&&i| self.sources[i].kind == K::SlotColor)
            }) else {
                continue;
            };
            self.push(Contribution {
                source,
                before: Some(w.setup),
                value: Some(w.value),
                after: Some(w.value),
                weight: Some(1. - w.motion_weight),
                ..Default::default()
            });
            if w.motion_weight == 1. {
                self.participation[source] = Participation::Overridden
            }
        }
        self.constraint_inputs(&trace);
        if !trace.disabled.is_empty() {
            let disabled = trace
                .disabled
                .iter()
                .collect::<std::collections::HashSet<_>>();
            for (i, source) in self.sources.iter().enumerate() {
                if source.kind == K::RigConstraint && disabled.contains(&source.owner) {
                    self.participation[i] = Participation::Disabled;
                }
            }
        }
        let mut steps = trace.solvers.iter().peekable();
        let mut functions = trace.function_steps.iter().peekable();
        for i in 0..=trace.writes.len() {
            loop {
                let next = steps
                    .peek()
                    .filter(|s| s.preceding_writes == i)
                    .map_or(usize::MAX, |s| s.position);
                if let Some(step) =
                    functions.next_if(|s| s.preceding_writes == i && s.position < next)
                {
                    for w in &step.outputs {
                        if w.value.is_some() || w.weight == 0. {
                            self.write(
                                K::RigConstraint,
                                &step.constraint,
                                &w.application,
                                Contribution {
                                    before: Some(w.before),
                                    value: w.value,
                                    weight: Some(w.weight),
                                    after: Some(w.after),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                    continue;
                }
                let Some(step) = steps.next_if(|s| s.preceding_writes == i) else {
                    break;
                };
                let id = &step.applied.constraint_id;
                let weight = step
                    .applied
                    .channels
                    .iter()
                    .find(|c| c.channel == zipzi_core::skeleton::ConstraintChannel::Mix)
                    .map(|c| c.value as f32);
                if let Some(rows) = self.addresses.get(id) {
                    for source in rows.clone() {
                        if self.sources[source].kind == K::RigConstraint {
                            self.push(Contribution {
                                source,
                                weight,
                                ..Default::default()
                            });
                        }
                    }
                }
            }
            let Some(write) = trace.writes.get(i) else {
                break;
            };
            let step = &trace.sliders[write.step];
            if let Some(sample) = trace.slider_frames.remove(&i) {
                for (&index, prior) in &mut self.discrete {
                    if prior.target == sample.target
                        && std::mem::discriminant(&prior.value)
                            == std::mem::discriminant(&sample.value)
                    {
                        prior.overridden = true;
                        self.participation[self.contributions[index].source] =
                            Participation::Overridden;
                    }
                }
                let index = self.contributions.len();
                self.write(
                    K::Slider,
                    &step.instance,
                    &write.application,
                    Contribution {
                        weight: Some(step.mix),
                        elapsed: sample.position.seconds(),
                        ..Default::default()
                    },
                );
                if index < self.contributions.len() {
                    self.discrete.insert(index, sample);
                }
                continue;
            }
            self.write(
                K::Slider,
                &step.instance,
                &write.application,
                Contribution {
                    before: write.before,
                    value: Some(write.value),
                    after: Some(write.after),
                    weight: Some(step.mix),
                    ..Default::default()
                },
            );
        }
        self.rig = Some(trace);
        self.addresses.clear();
    }

    // Join only executed reads to earlier parameter writes. In particular a
    // disabled, excluded or zero-weight application never becomes a writer.
    pub(crate) fn clip_reads(
        &mut self,
        defaults: &std::collections::BTreeMap<String, f32>,
    ) -> Result<(), AnimationError> {
        let mut current = HashMap::new();
        let mut count = 0;
        for (i, c) in self.contributions.iter().enumerate() {
            let s = &self.sources[c.source];
            let mut reads = vec![];
            if matches!(
                s.kind,
                K::Control | K::Bone | K::RigConstraint | K::Shape | K::Sequence | K::Attachment
            ) {
                for (index, id) in s.inputs.iter().enumerate() {
                    if c.input.is_some_and(|n| n != index) {
                        continue;
                    }
                    if let Some(&default) = defaults.get(id) {
                        let (value, writer) = current.get(id).copied().unwrap_or((default, None));
                        reads.push(ClipRead {
                            parameter: id.clone(),
                            value,
                            writer,
                        });
                        count += 1;
                        if count > 100_000 {
                            return Err(AnimationError::Evaluation(
                                "Clip read limit exceeded".into(),
                            ));
                        }
                    }
                }
            }
            self.clip_reads.push(reads);
            if matches!(s.kind, K::Motion | K::Control)
                && self.participation[c.source] == Participation::Applied
            {
                if let (Some(id), Some(value)) = (&s.target, c.after) {
                    current.insert(id, (value, Some(i)));
                }
            }
        }
        Ok(())
    }

    pub(crate) fn finish(
        &mut self,
        _doc: &DocumentState,
        s: &MotionSnapshot,
    ) -> Result<(), AnimationError> {
        for i in 0..self.sources.len() {
            let source = &self.sources[i];
            if source.status != SourceStatus::Available {
                continue;
            }
            match source.kind {
                K::Shape
                    if source.mesh_channel.is_none()
                        && !source.property.as_ref().is_some_and(|key| {
                            key.is_scene_output()
                                || matches!(
                                    key,
                                    zipzi_core::function::PropertyKey::MeshAppearance { .. }
                                )
                        }) =>
                {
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
                _ => {}
            }
        }
        if !self.defer_rig {
            self.addresses = HashMap::new();
        }
        self.expression_rows = HashMap::new();
        if self.contributions.len() > 100_000 {
            return Err(AnimationError::Evaluation(
                "Function trace limit exceeded".into(),
            ));
        }
        Ok(())
    }
}
