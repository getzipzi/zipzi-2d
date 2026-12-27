//! Ordered solvers in model space. Propagate each write through its descendants
//! before reading the next target, keeping independent branches untouched.
use super::*;
use crate::Status;
use std::collections::{BTreeMap, HashMap};

mod function;
mod slider;
pub use math::EvaluatedPath;
use zipzi_eval::constraints::{self as math, path, PropertyMix, Values};

/// Active constraints and the transform components they drive directly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BoneConstraintEffect {
    pub active: bool,
    driven: u8,
}

impl BoneConstraintEffect {
    fn drive(&mut self, property: TransformProperty) {
        self.driven |= 1 << property as u8;
    }

    pub fn drives(self, property: TransformProperty) -> bool {
        self.driven & (1 << property as u8) != 0
    }
}

#[derive(Clone, Debug)]
pub(super) struct Solver {
    slider: Option<Box<slider::Slider>>,
    function: Option<Box<function::Step>>,
    data: RigConstraint,
    binding: math::Binding,
}
impl Solver {
    pub(super) fn writes_appearance(&self) -> bool {
        self.slider.as_ref().is_some_and(|s| s.appearance)
    }
    pub(super) fn writes_controls(&self) -> bool {
        self.slider.as_ref().is_some_and(|s| s.writes_controls())
    }
    pub(super) fn is_path(&self) -> bool {
        matches!(self.data.kind, ConstraintKind::Path { .. })
    }
    pub(super) fn compile(
        c: &RigConstraint,
        rig: &Skeleton,
        bound: &math::Binding,
        graph: &zipzi_eval::GeometryOrder,
        slots: &HashMap<String, usize>,
        program: Option<&(std::sync::Arc<crate::function::FunctionProgram>, f32)>,
        functions: Option<&std::sync::Arc<crate::function::FunctionProgram>>,
        doc: &impl crate::evaluation::EvaluationModel,
    ) -> Result<Self, Status> {
        let ids = graph.bone_indices();
        let mut binding = bound.clone();
        let mut data = c.clone();
        let mut function = None;
        let mut slider = None;
        if matches!(c.kind, ConstraintKind::Function { .. }) {
            function = Some(Box::new(function::Step::bind(
                c,
                rig,
                ids,
                functions
                    .ok_or_else(|| Status::error("MISSING_FUNCTION", &c.target))?
                    .clone(),
                doc,
            )?));
        } else if let ConstraintKind::Slider { .. } = &c.kind {
            let (program, duration) =
                program.ok_or_else(|| Status::error("MISSING_SLIDER_MOTION", &c.name))?;
            slider = Some(Box::new(slider::Slider::bind(
                &mut data,
                rig,
                graph,
                slots,
                program.clone(),
                *duration,
                doc,
            )?));
            binding.bones = data
                .bones
                .iter()
                .map(|id| {
                    ids.get(id)
                        .copied()
                        .ok_or_else(|| Status::error("INVALID_CONSTRAINT", id))
                })
                .collect::<Result<_, _>>()?;
        }
        Ok(Self {
            function,
            slider,
            data,
            binding,
        })
    }
    fn active(&self, pose: RigPoseInput<'_>, rig: &PreparedRig, active: &[bool]) -> bool {
        if !self.data.skin_required {
            return self.binding.enabled(&self.data, active, &[]);
        }
        rig.skin_layers(pose)
            .is_ok_and(|layers| self.binding.enabled(&self.data, active, &layers))
    }

    fn ik_mix(&self, tree: &BoneTree, values: &Values<'_>) -> Option<f64> {
        math::ik_mix(&self.binding.bones, tree, values)
    }

    fn bone_effect(
        &self,
        pose: RigPoseInput<'_>,
        rig: &PreparedRig,
        selected: &[Option<usize>],
        active: &[bool],
        resolved: Option<&RigPoseChannels>,
    ) -> BoneConstraintEffect {
        let mut effect = BoneConstraintEffect::default();
        if !self.active(pose, rig, active) {
            return effect;
        }
        let values = Values {
            indexed: None,
            setup: &self.data.setup,
            driven: pose
                .character_inputs
                .and_then(|v| v.channels.get(&self.data.id)),
            animated: resolved
                .or(pose.channels)
                .and_then(|c| c.constraints.get(&self.data.id)),
        };
        let mixed = |channel| values.get(channel, 1.) != 0.;
        use ConstraintChannel as C;
        match &self.data.kind {
            ConstraintKind::Function { .. } => {
                effect.active = true;
                effect.drive(TransformProperty::Rotate);
            }
            ConstraintKind::Slider { .. } => effect.active = values.get(C::Mix, 0.) != 0.,
            ConstraintKind::Physics(_) => effect.active = mixed(C::Mix),
            ConstraintKind::Ik { .. } if self.ik_mix(rig.bone_tree(), &values).is_some() => {
                effect.active = true;
                // IK poses a coupled chain; keep its existing direct-manipulation guard.
                effect.driven = u8::MAX;
            }
            ConstraintKind::Transform { mappings, .. } => {
                for mapping in mappings.iter().filter(|m| mixed(m.to.mix())) {
                    effect.active = true;
                    effect.drive(mapping.to);
                }
            }
            ConstraintKind::Path { rotation, .. }
                if rig.has_path(self.binding.target, selected[self.binding.target]) =>
            {
                for (channel, property) in [
                    (C::MixRotate, TransformProperty::Rotate),
                    (C::MixX, TransformProperty::X),
                    (C::MixY, TransformProperty::Y),
                ] {
                    if mixed(channel) {
                        effect.active = true;
                        effect.drive(property);
                    }
                }
                if *rotation == PathRotation::ChainScale && mixed(C::MixRotate) {
                    effect.drive(TransformProperty::ScaleX);
                }
            }
            _ => {}
        }
        effect
    }
    pub(super) fn mark_bone_constraint_effects(
        &self,
        pose: RigPoseInput<'_>,
        rig: &PreparedRig,
        selected: &[Option<usize>],
        active: &[bool],
        effects: &mut [BoneConstraintEffect],
        resolved: Option<&RigPoseChannels>,
    ) {
        let effect = self.bone_effect(pose, rig, selected, active, resolved);
        if let Some(slider) = &self.slider {
            if effect.active {
                slider.mark_effects(active, effects);
            }
            return;
        }
        for (pos, &i) in self.binding.bones.iter().enumerate() {
            if !active[i]
                || self
                    .function
                    .as_ref()
                    .is_some_and(|f| !f.enabled(pos, active))
            {
                continue;
            }
            effects[i].active |= effect.active;
            effects[i].driven |= effect.driven;
        }
    }

    pub(super) fn mark_setup_inputs(
        &self,
        rig: &PreparedRig,
        selected: &[Option<usize>],
        active: &[bool],
        needed: &mut [bool],
    ) {
        // Modeling evaluates constraints without a physics history.
        if matches!(self.data.kind, ConstraintKind::Physics(_))
            || !self.binding.bones.iter().any(|&i| needed[i])
            || !self
                .bone_effect(Default::default(), rig, selected, active, None)
                .active
        {
            return;
        }
        for &bone in self.binding.bones.iter() {
            rig.mark_ancestors(bone, needed);
        }
        if matches!(self.data.kind, ConstraintKind::Path { .. }) {
            rig.mark_path_inputs(self.binding.target, selected, needed);
        } else if let Some(step) = &self.function {
            for i in step.bones() {
                rig.mark_ancestors(i, needed);
            }
        } else if !matches!(
            self.data.kind,
            ConstraintKind::Slider {
                source: SliderSource::Manual,
                ..
            }
        ) {
            rig.mark_ancestors(self.binding.target, needed);
        }
    }

    pub(super) fn bound(&self) -> (&RigConstraint, &math::Binding) {
        (&self.data, &self.binding)
    }

    pub(super) fn apply(
        &self,
        pose: RigPoseInput<'_>,
        s: &mut Pose<'_>,
        rig: &PreparedRig,
        selected: &[Option<usize>],
        active: &[bool],
        control: &mut zipzi_eval::skinning::ControlPoints,
        path_scratch: &mut path::Workspace,
        simulation: Option<&mut PhysicsStep>,
        mut functions: Option<&mut RigFunctionTrace>,
        trace: Option<&mut Vec<zipzi_contract::spatial::AppliedConstraint>>,
        paths: Option<&mut Vec<PosedControlPath>>,
        mut appearance: Option<&mut RigPoseChannels>,
    ) -> Result<(), Status> {
        // Consume this position once. Later writes cannot rerun an earlier
        // solver or leak into the next sample.
        let pending = s.pending.remove(&self.data.id);
        if let (Some(values), Some(out)) = (&pending, appearance.as_deref_mut()) {
            out.constraints.insert(self.data.id.clone(), values.clone());
        }
        let input = pending.as_ref().or_else(|| {
            pose.channels
                .and_then(|ch| ch.constraints.get(&self.data.id))
        });
        let values = Values {
            indexed: None,
            setup: &self.data.setup,
            driven: pose
                .character_inputs
                .and_then(|v| v.channels.get(&self.data.id)),
            animated: input,
        };
        let observe = |t: &mut RigFunctionTrace, channel, default, value, consumed, substeps| {
            t.reads.push(ConstraintRead {
                constraint: self.data.id.clone(),
                channel,
                position: t.position,
                preceding_writes: t.writes.len(),
                setup: self.data.setup.get(&channel).copied().unwrap_or(default),
                track: pose
                    .channels
                    .and_then(|c| c.constraints.get(&self.data.id))
                    .and_then(|c| c.get(&channel))
                    .copied(),
                driven: values.driven.and_then(|c| c.get(&channel)).copied(),
                value,
                consumed,
                substeps,
            })
        };
        let sample = |s: &Pose<'_>, i: usize| BoneSample {
            local: s.kinematics.locals[i],
            world: s.kinematics.worlds[i],
        };
        let capture = functions.is_some() && crate::function::is_solver_call(&self.data.kind);
        let driven = self.binding.bones.as_ref();
        let before = if capture {
            if driven.len() > 4096 {
                return Err(Status::error(
                    "RESOURCE_LIMIT",
                    "Constraint bone limit exceeded",
                ));
            }
            Some((
                (!self.is_path()).then(|| sample(s, self.binding.target)),
                driven.iter().map(|&i| sample(s, i)).collect(),
            ))
        } else {
            None
        };
        let mut path_points = Vec::new();
        let mut applied = true;
        let mut slider_time = 0.;
        match &self.data.kind {
            ConstraintKind::Function { .. } => {
                applied = self.function.as_ref().unwrap().apply(
                    &self.data,
                    &self.binding.bones,
                    s,
                    active,
                    functions.as_deref_mut(),
                )?;
            }
            ConstraintKind::Slider {
                source,
                looping,
                additive,
            } => {
                let mix = values.get(ConstraintChannel::Mix, 0.) as f32;
                if let Some(t) = functions.as_deref_mut() {
                    observe(t, ConstraintChannel::Mix, 0., mix, mix != 0., None);
                }
                if mix == 0. {
                    return Ok(());
                }
                let slider = self.slider.as_ref().expect("bound slider");
                let (input, mapped) =
                    slider.time(s, self.binding.target, source, &values, *looping);
                if let Some(t) = functions
                    .as_deref_mut()
                    .filter(|_| matches!(source, SliderSource::Manual))
                {
                    observe(t, ConstraintChannel::Time, 0., input as f32, true, None);
                }
                slider_time = mapped;
                slider.apply(
                    s,
                    rig,
                    selected,
                    active,
                    appearance,
                    functions.as_deref_mut(),
                    input,
                    slider_time,
                    mix,
                    *additive,
                    *looping,
                )?;
            }
            ConstraintKind::Physics(_) => {
                let mix = values.get(ConstraintChannel::Mix, 1.);
                if let Some(t) = functions.as_deref_mut() {
                    let running = simulation.is_some()
                        || pose
                            .channels
                            .is_some_and(|c| c.physics.contains_key(&self.data.id));
                    observe(
                        t,
                        ConstraintChannel::Mix,
                        1.,
                        mix as f32,
                        running && mix != 0.,
                        None,
                    );
                }
                let (input, output) = match simulation {
                    Some(step) => (
                        math::PhysicsInput::Advance(step.state, step.time),
                        Some(&mut *step.output),
                    ),
                    None => (
                        math::PhysicsInput::Display(
                            pose.channels
                                .and_then(|ch| ch.physics.get(&self.data.id).copied()),
                        ),
                        None,
                    ),
                };
                let Some(offset) = self.binding.physics(
                    &self.data,
                    &mut s.kinematics,
                    &values,
                    input,
                    |_, count| {
                        if let Some(t) = functions.as_deref_mut() {
                            for (ch, setup) in self.data.setup_channels() {
                                if ch.simulation_input() {
                                    observe(
                                        t,
                                        ch,
                                        setup,
                                        values.get(ch, setup.into()) as f32,
                                        count != 0,
                                        Some(count),
                                    );
                                }
                            }
                        }
                    },
                )?
                else {
                    return Ok(());
                };
                if let Some(out) = output {
                    out.insert(self.data.id.clone(), offset);
                }
            }
            ConstraintKind::Path { .. } => {
                applied = false;
                let captured = paths.map(|paths| {
                    let path = rig.path_input(
                        self.binding.target,
                        selected,
                        s.kinematics.worlds,
                        &self.data.id,
                    );
                    paths.push_mut(path)
                });
                if let Some(kind) = rig.control_points(
                    self.binding.target,
                    selected,
                    s.kinematics.worlds,
                    pose.channels,
                    control,
                )? {
                    if matches!(kind, ControlKind::Path { .. }) {
                        let vertices = &control.points;
                        applied = self.binding.path(
                            &self.data,
                            &mut s.kinematics,
                            &values,
                            kind,
                            vertices,
                            path_scratch,
                        );
                        if let Some(t) = functions.as_deref_mut().filter(|_| applied) {
                            t.path_points += vertices.len();
                            if t.path_points > 100_000 {
                                return Err(Status::error(
                                    "RESOURCE_LIMIT",
                                    "Too many traced path points",
                                ));
                            }
                            path_points.clone_from(vertices);
                        }
                        if let Some(path) = captured {
                            path.points.clone_from(vertices);
                        }
                    }
                }
            }
            ConstraintKind::Ik { .. } | ConstraintKind::Transform { .. } => {
                applied = self.binding.spatial(&self.data, &mut s.kinematics, &values);
                if matches!(self.data.kind, ConstraintKind::Ik { .. }) {
                    if let Some(t) = functions.as_deref_mut() {
                        observe(
                            t,
                            ConstraintChannel::Mix,
                            1.,
                            values.get(ConstraintChannel::Mix, 1.) as f32,
                            applied,
                            None,
                        );
                    }
                    if !applied {
                        return Ok(());
                    }
                }
            }
        }
        if let Some(t) = functions.as_deref_mut().filter(|_| {
            matches!(
                self.data.kind,
                ConstraintKind::Path { .. }
                    | ConstraintKind::Transform { .. }
                    | ConstraintKind::Ik { .. }
            )
        }) {
            for (ch, setup) in self.data.setup_channels() {
                if ch != ConstraintChannel::Mix {
                    observe(
                        t,
                        ch,
                        setup,
                        values.get(ch, setup.into()) as f32,
                        applied,
                        None,
                    );
                }
            }
        }
        if applied && (trace.is_some() || capture) {
            use zipzi_contract::spatial::{AppliedConstraint, EffectiveChannel};
            use ConstraintChannel as C;
            if trace.as_ref().is_some_and(|rows| rows.len() >= 4096) || self.data.bones.len() > 4096
            {
                return Err(Status::error(
                    "RESOURCE_LIMIT",
                    "Constraint trace limit exceeded",
                ));
            }
            let mut channels = Vec::new();
            let mut add = |channel, default| {
                if !channels
                    .iter()
                    .any(|c: &EffectiveChannel| c.channel == channel)
                {
                    channels.push(EffectiveChannel {
                        channel,
                        value: values.get(channel, default),
                    });
                }
            };
            let (kind, member) = match &self.data.kind {
                ConstraintKind::Function { .. } => ("function", None),
                ConstraintKind::Slider { .. } => {
                    add(C::Mix, 0.);
                    channels.push(EffectiveChannel {
                        channel: C::Time,
                        value: slider_time,
                    });
                    ("slider", None)
                }
                ConstraintKind::Physics(_) => {
                    for (c, v) in [
                        (C::Mix, 1.),
                        (C::Inertia, 0.5),
                        (C::Strength, 100.),
                        (C::Damping, 0.85),
                        (C::Mass, 1.),
                        (C::Wind, 0.),
                        (C::Gravity, 0.),
                    ] {
                        add(c, v);
                    }
                    ("physics", None)
                }
                ConstraintKind::Ik { .. } => {
                    add(C::Mix, 1.);
                    add(C::Stretch, 0.);
                    if self.binding.bones.len() == 2 {
                        add(C::BendPositive, 1.);
                        add(C::Softness, 0.);
                    } else {
                        add(C::Compress, 0.);
                    }
                    ("ik", None)
                }
                ConstraintKind::Path { .. } => {
                    for (c, v) in [
                        (C::MixRotate, 1.),
                        (C::MixX, 1.),
                        (C::MixY, 1.),
                        (C::Position, 0.),
                        (C::Spacing, 0.),
                    ] {
                        add(c, v);
                    }
                    (
                        "path",
                        selected[self.binding.target]
                            .map(|i| rig.member_id(self.binding.target, i).to_owned()),
                    )
                }
                ConstraintKind::Transform { mappings, .. } => {
                    for mapping in mappings {
                        add(mapping.to.mix(), 1.);
                    }
                    ("transform", None)
                }
            };
            let row = AppliedConstraint {
                constraint_id: self.data.id.clone(),
                kind: kind.to_owned(),
                bone_ids: if kind == "physics" {
                    vec![self.data.target.clone()]
                } else {
                    self.data.bones.clone()
                },
                target_id: self.data.target.clone(),
                path_member_id: member,
                channels,
            };
            if let (Some(t), Some((target, before))) = (functions, before) {
                t.bone_count += driven.len();
                if t.bone_count > 16384 || t.solvers.len() >= 4096 {
                    return Err(Status::error(
                        "RESOURCE_LIMIT",
                        "Constraint function trace limit exceeded",
                    ));
                }
                t.solvers.push(SolverStep {
                    position: t.position,
                    preceding_writes: t.writes.len(),
                    path: path_points,
                    applied: row.clone(),
                    target,
                    before,
                    after: driven.iter().map(|&i| sample(s, i)).collect(),
                });
            }
            if let Some(trace) = trace {
                trace.push(row);
            }
        }
        Ok(())
    }
}
pub(super) struct Pose<'a> {
    pub kinematics: math::Pose<'a>,
    pub incoming: Option<&'a RigPoseChannels>,
    pub driven: Option<&'a CharacterInputs>,
    pub pending: &'a mut HashMap<String, BTreeMap<ConstraintChannel, f32>>,
}

pub(in crate::skeleton) struct PhysicsStep<'a> {
    pub state: &'a mut SkeletalPhysics,
    pub time: f64,
    pub output: &'a mut HashMap<String, BonePhysicsOffset>,
}
impl math::Simulation for PhysicsStep<'_> {
    fn springs(&mut self) -> &mut SkeletalPhysics {
        self.state
    }
}
pub use zipzi_eval::physics::{BonePhysicsOffset, SkeletalPhysics, Spring};
