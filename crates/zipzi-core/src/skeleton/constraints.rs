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
    target: usize,
    bones: Vec<usize>,
    skins: Vec<String>,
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
        tree: &BoneTree,
        ids: &HashMap<&str, usize>,
        slots: &HashMap<String, usize>,
        program: Option<&(std::sync::Arc<crate::function::FunctionProgram>, f32)>,
        functions: Option<&std::sync::Arc<crate::function::FunctionProgram>>,
        doc: &impl crate::evaluation::EvaluationModel,
    ) -> Result<Self, Status> {
        let index = |id: &str| {
            ids.get(id)
                .copied()
                .ok_or_else(|| Status::error("INVALID_CONSTRAINT", id))
        };
        if matches!(c.kind, ConstraintKind::Function { .. }) {
            let step = function::Step::bind(
                c,
                rig,
                ids,
                functions
                    .ok_or_else(|| Status::error("MISSING_FUNCTION", &c.target))?
                    .clone(),
                doc,
            )?;
            return Ok(Self {
                function: Some(Box::new(step)),
                slider: None,
                target: 0,
                data: c.clone(),
                bones: c.bones.iter().map(|b| index(b)).collect::<Result<_, _>>()?,
                skins: rig
                    .skin_constraints
                    .iter()
                    .filter(|(_, v)| v.contains(&c.id))
                    .map(|(k, _)| k.clone())
                    .collect(),
            });
        }
        if let ConstraintKind::Slider { source, .. } = &c.kind {
            let (program, duration) =
                program.ok_or_else(|| Status::error("MISSING_SLIDER_MOTION", &c.name))?;
            let target = match source {
                SliderSource::Manual => 0,
                SliderSource::Bone {
                    bone,
                    from,
                    to,
                    scale,
                    max,
                    ..
                } => {
                    if ![from, to, scale].iter().all(|v| v.is_finite())
                        || max.is_some_and(|v| !v.is_finite())
                    {
                        return Err(Status::error("INVALID_SLIDER_MAPPING", &c.name));
                    }
                    index(bone)?
                }
            };
            if !c.bones.is_empty()
                || c.setup.iter().any(|(ch, v)| {
                    !matches!(ch, ConstraintChannel::Mix | ConstraintChannel::Time)
                        || !v.is_finite()
                })
            {
                return Err(Status::error("INVALID_SLIDER", &c.name));
            }
            let mut data = c.clone();
            let slider =
                slider::Slider::bind(&mut data, rig, ids, slots, program.clone(), *duration, doc)?;
            let bones = data
                .bones
                .iter()
                .map(|b| index(b))
                .collect::<Result<_, _>>()?;
            let skins = rig
                .skin_constraints
                .iter()
                .filter(|(_, v)| v.contains(&c.id))
                .map(|(s, _)| s.clone())
                .collect();
            return Ok(Self {
                function: None,
                slider: Some(Box::new(slider)),
                target,
                data,
                bones,
                skins,
            });
        }
        let target = if matches!(c.kind, ConstraintKind::Path { .. }) {
            *slots
                .get(&c.target)
                .ok_or_else(|| Status::error("INVALID_PATH_SLOT", &c.target))?
        } else {
            index(&c.target)?
        };
        let bones = c
            .bones
            .iter()
            .map(|s| index(s))
            .collect::<Result<Vec<_>, _>>()?;
        if bones.is_empty()
            || c.setup.values().any(|v| !v.is_finite())
            || (matches!(c.kind, ConstraintKind::Ik { .. })
                && (bones.len() > 2
                    || (bones.len() == 2 && tree.parent(bones[1]) != Some(bones[0]))))
        {
            return Err(Status::error("INVALID_CONSTRAINT", &c.name));
        }
        if let ConstraintKind::Physics(cfg) = &c.kind {
            if !(cfg.reference_scale > 0. && cfg.limit >= 0. && cfg.fps > 0. && cfg.fps <= 1000.)
                || ![
                    cfg.reference_scale,
                    cfg.limit,
                    cfg.fps,
                    cfg.translation[0],
                    cfg.translation[1],
                    cfg.rotate,
                    cfg.shear,
                    cfg.scale,
                ]
                .iter()
                .all(|x| x.is_finite())
            {
                return Err(Status::error("INVALID_PHYSICS_CONSTRAINT", &c.name));
            }
        }
        let skins = rig
            .skin_constraints
            .iter()
            .filter(|(_, v)| v.contains(&c.id))
            .map(|(s, _)| s.clone())
            .collect();
        Ok(Self {
            data: c.clone(),
            function: None,
            slider: None,
            target,
            bones,
            skins,
        })
    }
    fn active(&self, pose: RigPoseInput<'_>, rig: &PreparedRig, active: &[bool]) -> bool {
        let source = if matches!(self.data.kind, ConstraintKind::Path { .. }) {
            rig.slot_bone(self.target)
        } else {
            self.target
        };
        (matches!(
            self.data.kind,
            ConstraintKind::Slider {
                source: SliderSource::Manual,
                ..
            }
        ) || self.function.is_some()
            || active[source])
            && (!self.data.skin_required
                || self.skins.iter().any(|v| {
                    (pose.skin_id.is_none()
                        && pose.channels.is_none_or(|c| c.skins.is_empty())
                        && rig.setup_skins().contains(v))
                        || Some(v.as_str()) == pose.skin_id
                        || pose.channels.is_some_and(|ch| ch.skins.contains(v))
                }))
    }

    fn ik_mix(&self, tree: &BoneTree, values: &Values<'_>) -> Option<f64> {
        math::ik_mix(&self.bones, tree, values)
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
                if rig.has_path(self.target, selected[self.target]) =>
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
        for (pos, &i) in self.bones.iter().enumerate() {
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
            || !self.bones.iter().any(|&i| needed[i])
            || !self
                .bone_effect(Default::default(), rig, selected, active, None)
                .active
        {
            return;
        }
        for &bone in &self.bones {
            rig.mark_ancestors(bone, needed);
        }
        if matches!(self.data.kind, ConstraintKind::Path { .. }) {
            rig.mark_path_inputs(self.target, selected, needed);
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
            rig.mark_ancestors(self.target, needed);
        }
    }

    pub(super) fn apply(
        &self,
        pose: RigPoseInput<'_>,
        s: &mut Pose<'_>,
        rig: &PreparedRig,
        selected: &[Option<usize>],
        active: &[bool],
        simulation: Option<&mut PhysicsStep>,
        mut functions: Option<&mut RigFunctionTrace>,
        trace: Option<&mut Vec<zipzi_contract::spatial::AppliedConstraint>>,
        paths: Option<&mut Vec<PosedControlPath>>,
        mut appearance: Option<&mut RigPoseChannels>,
    ) -> Result<(), Status> {
        if !self.active(pose, rig, active) {
            if let Some(t) = functions {
                t.disabled.push(self.data.id.clone());
            }
            if let (Some(step), ConstraintKind::Physics(_)) = (simulation, &self.data.kind) {
                step.state.skip_constraint(&self.data.id);
            }
            return Ok(());
        }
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
        let driven = self.bones.as_slice();
        let before = if capture {
            if driven.len() > 4096 {
                return Err(Status::error(
                    "RESOURCE_LIMIT",
                    "Constraint bone limit exceeded",
                ));
            }
            Some((
                (!self.is_path()).then(|| sample(s, self.target)),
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
                    &self.bones,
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
                let (input, mapped) = slider.time(s, self.target, source, &values, *looping);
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
            ConstraintKind::Physics(config) => {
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
                if mix == 0. {
                    if let Some(step) = simulation {
                        step.state.skip_constraint(&self.data.id);
                    }
                    return Ok(());
                }
                let i = self.target;
                let before = s.kinematics.worlds[i];
                if let Some(step) = simulation {
                    let state = step.state.history.entry(self.data.id.clone()).or_default();
                    let offset = state.advance(
                        &mut s.kinematics.worlds[i],
                        s.kinematics.lengths[i].into(),
                        config,
                        &values,
                        step.time,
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
                    )?;
                    step.output.insert(self.data.id.clone(), offset);
                } else if let Some(offset) =
                    pose.channels.and_then(|c| c.physics.get(&self.data.id))
                {
                    offset.apply(&mut s.kinematics.worlds[i], config, mix);
                } else {
                    return Ok(());
                }
                if s.kinematics.worlds[i] != before {
                    s.kinematics.recover_local(i);
                    s.kinematics.descendants(i);
                }
            }
            ConstraintKind::Path {
                position_percent,
                spacing,
                rotation,
                offset,
            } => {
                applied = false;
                let captured = paths.map(|paths| {
                    let path =
                        rig.path_input(self.target, selected, s.kinematics.worlds, &self.data.id);
                    paths.push_mut(path)
                });
                if let Some((vertices, kind, slot_world)) =
                    rig.control_points(self.target, selected, s.kinematics.worlds, pose.channels)?
                {
                    if let ControlKind::Path {
                        closed,
                        constant_speed,
                        lengths,
                    } = kind
                    {
                        applied = path::apply(
                            &mut s.kinematics,
                            &self.bones,
                            &vertices,
                            *closed,
                            *constant_speed,
                            lengths,
                            *position_percent,
                            *spacing,
                            *rotation,
                            *offset,
                            slot_world,
                            &values,
                        );
                        if let Some(t) = functions.as_deref_mut().filter(|_| applied) {
                            t.path_points += vertices.len();
                            if t.path_points > 100_000 {
                                return Err(Status::error(
                                    "RESOURCE_LIMIT",
                                    "Too many traced path points",
                                ));
                            }
                            path_points.clone_from(&vertices);
                        }
                        if let Some(path) = captured {
                            path.points = vertices;
                        }
                    }
                }
            }
            ConstraintKind::Ik { scale_y } => {
                let mix = self.ik_mix(s.kinematics.tree, &values);
                if let Some(t) = functions.as_deref_mut() {
                    observe(
                        t,
                        ConstraintChannel::Mix,
                        1.,
                        values.get(ConstraintChannel::Mix, 1.) as f32,
                        mix.is_some(),
                        None,
                    );
                }
                let Some(mix) = mix else {
                    return Ok(());
                };
                math::apply_ik(
                    &mut s.kinematics,
                    &self.bones,
                    self.target,
                    mix,
                    &values,
                    *scale_y,
                );
            }
            ConstraintKind::Transform { .. } => {
                applied = math::apply_transform(
                    &mut s.kinematics,
                    &self.bones,
                    self.target,
                    &self.data.kind,
                    self.data.legacy_spine_42,
                    &values,
                );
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
                    if self.bones.len() == 2 {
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
                        selected[self.target].map(|i| rig.member_id(self.target, i).to_owned()),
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
    pub pending: HashMap<String, BTreeMap<ConstraintChannel, f32>>,
}

mod physics;
pub(super) use physics::PhysicsStep;
pub use physics::{BonePhysicsOffset, SkeletalPhysics, Spring};
