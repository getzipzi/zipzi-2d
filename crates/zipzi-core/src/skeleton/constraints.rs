//! Ordered solvers in model space. Propagate each write through its descendants
//! before reading the next target, keeping independent branches untouched.
use super::*;
use crate::Status;
use std::collections::{BTreeMap, HashMap};

mod function;
mod slider;
type V = [f64; 2];
fn len(v: V) -> f64 {
    v[0].hypot(v[1])
}
fn angle(v: V) -> f64 {
    v[1].atan2(v[0]).to_degrees()
}
fn cross(a: V, b: V) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1]]
}
fn turn(v: V, degrees: f64) -> V {
    let (s, c) = degrees.to_radians().sin_cos();
    [c * v[0] - s * v[1], s * v[0] + c * v[1]]
}
fn wrap(a: f64) -> f64 {
    let a = a.rem_euclid(360.);
    if a > 180. {
        a - 360.
    } else {
        a
    }
}
fn inv(m: BoneWorld, v: V) -> V {
    let det = cross(m.x_axis, m.y_axis);
    if det.abs() < 1e-10 {
        [0., 0.]
    } else {
        [cross(v, m.y_axis) / det, cross(m.x_axis, v) / det]
    }
}
const IDENTITY: BoneWorld = BoneWorld {
    origin: [0.; 2],
    x_axis: [1., 0.],
    y_axis: [0., 1.],
};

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
    /// The playback API returns only world matrices. A final, parent-first
    /// path chain can leave its locals stale if later solvers neither read
    /// them nor rebuild their branch by changing an ancestor.
    pub(super) fn terminal_path(solvers: &[Self], tree: &BoneTree) -> Option<usize> {
        let i = solvers.iter().rposition(Self::is_path)?;
        let chain = &solvers[i].bones;
        let root = *chain.first()?;
        if !chain.windows(2).all(|p| tree.parents[p[1]] == Some(p[0])) {
            return None;
        }
        let mut affected = vec![false; tree.parents.len()];
        for &bone in chain {
            affected[bone] = true;
        }
        let mut parent = tree.parents[root];
        while let Some(bone) = parent {
            affected[bone] = true;
            parent = tree.parents[bone];
        }
        for solver in &solvers[i + 1..] {
            if !matches!(
                solver.data.kind,
                ConstraintKind::Transform { .. } | ConstraintKind::Ik { .. }
            ) || affected[solver.target]
                || solver.bones.iter().any(|&bone| affected[bone])
            {
                return None;
            }
        }
        Some(i)
    }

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
                    || (bones.len() == 2 && tree.parents[bones[1]] != Some(bones[0]))))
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
        let mix = values.get(ConstraintChannel::Mix, 1.);
        (mix != 0.
            && (self.bones.len() == 1
                || self
                    .bones
                    .iter()
                    .all(|&bone| tree.inherit[bone] == Inherit::Normal)))
        .then_some(mix)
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
            local: s.locals[i],
            world: s.worlds[i],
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
                let before = s.worlds[i];
                if let Some(step) = simulation {
                    let state = step.state.history.entry(self.data.id.clone()).or_default();
                    let offset = state.advance(
                        &mut s.worlds[i],
                        s.lengths[i].into(),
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
                    offset.apply(&mut s.worlds[i], config, mix);
                } else {
                    return Ok(());
                }
                if s.worlds[i] != before {
                    s.recover_local(i);
                    s.descendants(i);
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
                    let path = rig.path_input(self.target, selected, s.worlds, &self.data.id);
                    paths.push_mut(path)
                });
                if let Some((vertices, kind, slot_world)) =
                    rig.control_points(self.target, selected, s.worlds, pose.channels)?
                {
                    if let ControlKind::Path {
                        closed,
                        constant_speed,
                        lengths,
                    } = kind
                    {
                        applied = path::apply(
                            s,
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
                let target = s.worlds[self.target].origin;
                let mix = self.ik_mix(s.tree, &values);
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
                if self.bones.len() == 1 {
                    ik_one(s, self.bones[0], target, mix, &values, *scale_y);
                } else {
                    ik_two(
                        s,
                        self.bones[0],
                        self.bones[1],
                        target,
                        mix,
                        &values,
                        *scale_y,
                    );
                }
            }
            ConstraintKind::Transform {
                local_source,
                local_target,
                additive,
                clamp,
                offsets,
                mappings,
            } => {
                applied = false;
                for &b in &self.bones {
                    for m in mappings {
                        let mix = values.get(m.to.mix(), 1.);
                        if mix == 0. {
                            continue;
                        }
                        applied = true;
                        let src = s.property(self.target, m.from, *local_source, offsets);
                        let v =
                            f64::from(m.offset) + (src - f64::from(m.origin)) * f64::from(m.scale);
                        let v = if *clamp {
                            v.clamp(
                                f64::from(m.max.min(m.offset)),
                                f64::from(m.max.max(m.offset)),
                            )
                        } else {
                            v
                        };
                        s.write(b, m.to, v, mix, *local_target, *additive);
                    }
                    if !applied {
                        continue;
                    }
                    if *local_target {
                        s.update(b);
                    } else if self.data.legacy_spine_42
                        && matches!(
                            s.tree.inherit[b],
                            Inherit::NoScale | Inherit::NoScaleOrReflection
                        )
                    {
                        s.recover_legacy_no_scale(b);
                    } else {
                        s.recover_local(b);
                    }
                    s.descendants(b);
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
trait PropertyMix {
    fn mix(self) -> ConstraintChannel;
}
impl PropertyMix for TransformProperty {
    fn mix(self) -> ConstraintChannel {
        use ConstraintChannel as C;
        use TransformProperty::*;
        match self {
            Rotate => C::MixRotate,
            X => C::MixX,
            Y => C::MixY,
            ScaleX => C::MixScaleX,
            ScaleY => C::MixScaleY,
            ShearY => C::MixShearY,
        }
    }
}
struct Values<'a> {
    setup: &'a BTreeMap<ConstraintChannel, f32>,
    driven: Option<&'a BTreeMap<ConstraintChannel, f32>>,
    animated: Option<&'a BTreeMap<ConstraintChannel, f32>>,
}
impl Values<'_> {
    fn get(&self, k: ConstraintChannel, default: f64) -> f64 {
        self.animated
            .and_then(|m| m.get(&k))
            .or_else(|| self.driven.and_then(|d| d.get(&k)))
            .or_else(|| self.setup.get(&k))
            .copied()
            .map_or(default, f64::from)
    }
}

pub(super) struct Pose<'a> {
    pub terminal_path: bool,
    pub incoming: Option<&'a RigPoseChannels>,
    pub driven: Option<&'a CharacterInputs>,
    pub pending: HashMap<String, BTreeMap<ConstraintChannel, f32>>,
    pub tree: &'a BoneTree,
    pub lengths: &'a [f32],
    pub authored_locals: &'a [BoneLocal],
    pub locals: &'a mut [BoneLocal],
    pub worlds: &'a mut [BoneWorld],
}
impl Pose<'_> {
    fn parent(&self, i: usize) -> BoneWorld {
        self.tree.parents[i].map_or(IDENTITY, |p| self.worlds[p])
    }
    fn update(&mut self, i: usize) {
        self.worlds[i] = self.tree.world_for_local(i, self.locals[i], self.worlds);
    }
    fn descendants(&mut self, i: usize) {
        for pos in self.tree.subtrees[i].clone() {
            self.update(self.tree.traversal[pos]);
        }
    }
    fn recover_local(&mut self, i: usize) {
        let parent = self.parent(i);
        let w = self.worlds[i];
        let xy = inv(parent, sub(w.origin, parent.origin));
        let rotation = match self.tree.inherit[i] {
            Inherit::NoScale | Inherit::NoScaleOrReflection => angle(inv(parent, w.x_axis)),
            _ => 0.,
        };
        let basis = world(
            BoneLocal {
                rotation: rotation as f32,
                ..Default::default()
            },
            Some(parent),
            self.tree.inherit[i],
        );
        let x = inv(basis, w.x_axis);
        let y = inv(basis, w.y_axis);
        let r = angle(x);
        let reflected = cross(x, y) < 0.;
        self.locals[i] = BoneLocal {
            x: xy[0] as f32,
            y: xy[1] as f32,
            rotation: (rotation + r) as f32,
            scale_x: len(x) as f32,
            scale_y: (if reflected { -len(y) } else { len(y) }) as f32,
            shear_x: 0.,
            shear_y: wrap(angle(y) - r + if reflected { 90. } else { -90. }) as f32,
        };
    }
    fn recover_legacy_no_scale(&mut self, i: usize) {
        let parent = self.parent(i);
        let target = self.worlds[i];
        let xy = inv(parent, sub(target.origin, parent.origin));
        let basis = world(
            BoneLocal {
                rotation: self.authored_locals[i].rotation,
                ..Default::default()
            },
            Some(parent),
            self.tree.inherit[i],
        );
        let x = inv(basis, target.x_axis);
        let y = inv(basis, target.y_axis);
        let scale_x = len(x);
        let det = cross(x, y);
        let (rotation, scale_y, shear_y) = if scale_x > 0.0001 {
            let dot = x[0] * y[0] + x[1] * y[1];
            (angle(x), det / scale_x, -dot.atan2(det).to_degrees())
        } else {
            (90. - angle(y), len(y), 0.)
        };
        self.locals[i] = BoneLocal {
            x: xy[0] as f32,
            y: xy[1] as f32,
            rotation: rotation as f32,
            scale_x: if scale_x > 0.0001 { scale_x as f32 } else { 0. },
            scale_y: scale_y as f32,
            shear_x: 0.,
            shear_y: shear_y as f32,
        };
    }
    fn property(&self, i: usize, k: TransformProperty, local: bool, off: &[f32; 6]) -> f64 {
        use TransformProperty::*;
        let l = self.locals[i];
        let w = self.worlds[i];
        let offset = f64::from(off[k as usize]);
        if local {
            return offset
                + f64::from(match k {
                    Rotate => l.rotation,
                    X => l.x,
                    Y => l.y,
                    ScaleX => l.scale_x,
                    ScaleY => l.scale_y,
                    ShearY => l.shear_y,
                });
        }
        match k {
            X | Y => w.point([off[1] as f64, off[2] as f64])[usize::from(k == Y)],
            Rotate => (angle(w.x_axis)
                + if cross(w.x_axis, w.y_axis) > 0. {
                    offset
                } else {
                    -offset
                })
            .rem_euclid(360.),
            ScaleX => len(w.x_axis) + offset,
            ScaleY => len(w.y_axis) + offset,
            ShearY => angle(w.y_axis) - angle(w.x_axis) - 90. + offset,
        }
    }
    fn write(
        &mut self,
        i: usize,
        k: TransformProperty,
        value: f64,
        mix: f64,
        local: bool,
        add: bool,
    ) {
        use TransformProperty::*;
        let scale = matches!(k, ScaleX | ScaleY);
        let target = |old: f64| {
            if add && scale {
                old * (1. + (value - 1.) * mix)
            } else if add {
                old + value * mix
            } else {
                old + (value - old) * mix
            }
        };
        if local {
            let l = &mut self.locals[i];
            let dst = match k {
                Rotate => &mut l.rotation,
                X => &mut l.x,
                Y => &mut l.y,
                ScaleX => &mut l.scale_x,
                ScaleY => &mut l.scale_y,
                ShearY => &mut l.shear_y,
            };
            if !scale || add || *dst != 0. {
                *dst = target(f64::from(*dst)) as f32;
            }
            return;
        }
        let w = &mut self.worlds[i];
        match k {
            X => w.origin[0] = target(w.origin[0]),
            Y => w.origin[1] = target(w.origin[1]),
            Rotate => {
                let delta = wrap(value - if add { 0. } else { angle(w.x_axis) }) * mix;
                w.x_axis = turn(w.x_axis, delta);
                w.y_axis = turn(w.y_axis, delta);
            }
            ScaleX | ScaleY => {
                let axis = if k == ScaleX {
                    &mut w.x_axis
                } else {
                    &mut w.y_axis
                };
                let l = len(*axis);
                if l > 0. {
                    *axis = scaled(*axis, target(l) / l);
                }
            }
            ShearY => {
                let delta = if add {
                    value
                } else {
                    wrap(value + 90. - angle(w.y_axis) + angle(w.x_axis))
                };
                w.y_axis = turn(w.y_axis, delta * mix);
            }
        }
    }
}
fn stretch(l: &mut BoneLocal, f: f64, mode: ScaleYMode) {
    l.scale_x *= f as f32;
    match mode {
        ScaleYMode::None => {}
        ScaleYMode::Uniform => l.scale_y *= f as f32,
        ScaleYMode::Volume => {
            l.scale_y /= if f < 0.7 {
                0.25 + 0.642857 * f as f32
            } else {
                f as f32
            }
        }
    }
}
fn ik_one(s: &mut Pose<'_>, i: usize, target: V, mix: f64, v: &Values<'_>, mode: ScaleYMode) {
    let parent = s.parent(i);
    let l = s.locals[i];
    let w = s.worlds[i];
    let direction = sub(target, w.origin);
    let basis = world(BoneLocal::default(), Some(parent), s.tree.inherit[i]);
    let desired = match s.tree.inherit[i] {
        Inherit::NoScale | Inherit::NoScaleOrReflection => inv(parent, direction),
        _ => inv(basis, direction),
    };
    let target_angle =
        angle(desired) - f64::from(l.shear_x) + if l.scale_x < 0. { 180. } else { 0. };
    let local = &mut s.locals[i];
    local.rotation += (wrap(target_angle - f64::from(l.rotation)) * mix) as f32;
    let distance = match s.tree.inherit[i] {
        Inherit::NoScale | Inherit::NoScaleOrReflection => len(direction),
        _ => len(desired),
    };
    let length = f64::from(s.lengths[i]) * f64::from(l.scale_x);
    if length > 1e-5
        && ((distance > length && v.get(ConstraintChannel::Stretch, 0.) != 0.)
            || (distance < length && v.get(ConstraintChannel::Compress, 0.) != 0.))
    {
        stretch(local, 1. + (distance / length - 1.) * mix, mode);
    }
    s.update(i);
    s.descendants(i);
}

// In the grandparent's coordinates the tip of a bent lower link describes an
// ellipse around the elbow. Its intersections with a circle give the two IK poses.
fn ik_two(
    s: &mut Pose<'_>,
    upper: usize,
    lower: usize,
    target: V,
    mix: f64,
    v: &Values<'_>,
    mode: ScaleYMode,
) {
    let p = s.locals[upper];
    let sx = f64::from(p.scale_x.abs());
    let sy = f64::from(p.scale_y.abs());
    let stretch_enabled = v.get(ConstraintChannel::Stretch, 0.) != 0.;
    let bend = if v.get(ConstraintChannel::BendPositive, 1.) != 0. {
        1.
    } else {
        -1.
    };
    let uniform = (sx - sy).abs() <= 1e-5;
    if !uniform || stretch_enabled {
        s.locals[lower].y = 0.;
    }
    let c = s.locals[lower];
    let grandparent = s.parent(upper);
    let elbow = s.worlds[upper].vector([c.x.into(), c.y.into()]);
    let first = len(inv(grandparent, elbow));
    let direction = inv(grandparent, sub(target, s.worlds[upper].origin));
    if first < 1e-5 {
        s.locals[lower].rotation = 0.;
        ik_one(s, upper, target, mix, v, ScaleYMode::None);
        return;
    }
    let second = f64::from(s.lengths[lower]) * f64::from(c.scale_x.abs());
    let a = second * sx;
    let b = second * sy;
    let mut radius = len(direction);
    let soft =
        v.get(ConstraintChannel::Softness, 0.) * sx * (1. + f64::from(c.scale_x.abs())) * 0.5;
    if soft > 0. {
        let excess = radius - first - a + soft;
        if excess > 0. {
            radius -= excess - soft * (1. - (1. - (excess / (2. * soft)).min(1.)).powi(2));
        }
    }
    let quadratic = a * a - b * b;
    let linear = 2. * first * a;
    let constant = first * first + b * b - radius * radius;
    let mut candidates = vec![-1., 1.];
    if uniform {
        if stretch_enabled && radius > first + a {
            stretch(
                &mut s.locals[upper],
                1. + mix * (radius / (first + a) - 1.),
                mode,
            );
        }
        if linear != 0. {
            candidates.push((-constant / linear).clamp(-1., 1.));
        }
    } else {
        candidates.push((-linear / (2. * quadratic)).clamp(-1., 1.));
        let disc = linear * linear - 4. * quadratic * constant;
        if disc >= 0. {
            for root in [
                (-linear - disc.sqrt()) / (2. * quadratic),
                (-linear + disc.sqrt()) / (2. * quadratic),
            ] {
                if (-1. ..=1.).contains(&root) {
                    candidates.push(root);
                }
            }
        }
    }
    let error = |u: f64| (quadratic * u * u + linear * u + constant).abs();
    let cos = candidates
        .into_iter()
        .min_by(|u, v| {
            let d = error(*u) - error(*v);
            if d.abs() < 1e-9 {
                (first + a * u).abs().total_cmp(&(first + a * v).abs())
            } else {
                d.total_cmp(&0.)
            }
        })
        .unwrap_or(1.);
    let elbow_angle = bend * cos.acos();
    let base = angle(direction) - angle([first + a * cos, b * elbow_angle.sin()]);
    let mirror = if p.scale_x * p.scale_y < 0. { -1. } else { 1. };
    let offset = angle([c.x.into(), c.y.into()]) * mirror;
    let rotation = base - offset + if p.scale_x < 0. { 180. } else { 0. };
    // Convert the elbow direction back into the upper bone's local basis
    // before removing the lower bone's local X-axis shear.
    let flex = (elbow_angle.to_degrees() + offset) * mirror - f64::from(c.shear_x)
        + if c.scale_x < 0. { 180. } else { 0. };
    s.locals[upper].rotation += (wrap(rotation - f64::from(p.rotation)) * mix) as f32;
    s.locals[lower].rotation += (wrap(flex - f64::from(c.rotation)) * mix) as f32;
    s.update(upper);
    s.descendants(upper);
}

mod path;
pub use path::EvaluatedPath;

mod physics;
pub(super) use physics::PhysicsStep;
pub use physics::{BonePhysicsOffset, SkeletalPhysics, Spring};
