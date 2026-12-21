use super::*;
use constraints::{Pose, Values};
use output::Output;
mod layers;
mod timeline;
pub use layers::Layer;
pub use timeline::{Activation, PlaybackEvent, Timeline, TimelineSnapshot};

#[derive(Clone)]
pub struct InstanceSnapshot {
    state: InstanceState,
    frame: Output,
}
#[derive(Clone)]
struct InstanceState {
    model: CompiledModel,
    motion: Option<MotionHandle>,
    skins: Option<Vec<usize>>,
    overrides: Vec<(usize, Option<usize>)>,
    bones: Vec<(usize, BoneChannel, f32)>,
    inputs: controls::Inputs,
    layers: Vec<Layer>,
    time: f32,
    elapsed: Option<f64>,
    physics: Option<Box<History>>,
}
#[derive(Clone, Default)]
struct History {
    springs: crate::physics::SkeletalPhysics,
    controls: Option<Box<controls::History>>,
    control_clock: Option<f64>,
    offsets: Vec<Option<crate::physics::BonePhysicsOffset>>,
    display: bool,
    previous: Option<crate::time::Position<f64>>,
    time: f64,
    tick: u32,
}
impl History {
    fn control_state(&mut self) -> (f64, bool, &mut controls::History) {
        (
            self.control_clock.unwrap_or(self.time),
            self.display,
            self.controls.get_or_insert_with(Default::default),
        )
    }
}
pub struct Instance {
    state: InstanceState,
    active: Vec<bool>,
    custom: Option<(usize, Layout)>,
    workspace: Workspace,
    published: Output,
    events: Vec<(u64, usize)>,
}
#[derive(Default)]
pub(super) struct Workspace {
    locals: Vec<BoneLocal>,
    scratch: Vec<BoneLocal>,
    pub mixed: Option<Box<layers::Mixed>>,
    pub colors: Vec<[f32; 7]>,
    pub slider_images: HashMap<usize, usize>,
    channels: Vec<ConstraintWrites>,
    pub vertices: Vec<Vec2>,
    pub points: Vec<[f64; 2]>,
    pub source: Vec<f32>,
    pub native: Vec<f32>,
    path: constraints::path::Workspace,
    rotations: Option<Box<solver::Scratch>>,
    pub output: Output,
}

impl Instance {
    pub(super) fn new(model: CompiledModel) -> Self {
        let active = model.0.topology.skin.active(&model.0.topology.setup);
        Self {
            state: InstanceState {
                model,
                bones: vec![],
                inputs: Default::default(),
                layers: vec![],
                motion: None,
                time: 0.,
                elapsed: None,
                physics: None,
                skins: None,
                overrides: vec![],
            },
            active,
            custom: None,
            workspace: Workspace::default(),
            published: Default::default(),
            events: vec![],
        }
    }
    pub fn set_parameter(&mut self, id: &str, value: Option<f32>) -> Result<(), Status> {
        let i = self
            .state
            .model
            .0
            .controls
            .as_ref()
            .ok_or_else(|| invalid(id))?
            .parameter(id)?;
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(invalid(id));
        }
        self.state.inputs.overrides.retain(|v| v.0 != i);
        if let Some(v) = value {
            self.state.inputs.overrides.push((i, v));
        }
        Ok(())
    }
    pub fn parameter(&self, id: &str) -> Option<f32> {
        let i = self.state.model.0.controls.as_ref()?.parameter(id).ok()?;
        self.published.controls.as_ref()?.parameters.get(i).copied()
    }
    pub fn set_expression(&mut self, id: &str, weight: Option<f32>) -> Result<(), Status> {
        let i = self
            .state
            .model
            .0
            .controls
            .as_ref()
            .ok_or_else(|| invalid(id))?
            .expression(id)?;
        if weight.is_some_and(|v| !(0. ..=1.).contains(&v)) {
            return Err(invalid(id));
        }
        self.state.inputs.expressions.retain(|v| v.0 != i);
        if let Some(v) = weight {
            self.state.inputs.expressions.push((i, v));
        }
        Ok(())
    }
    pub fn set_effects(&mut self, blink: Option<f32>, lip: Option<f32>) -> Result<(), Status> {
        if [blink, lip].into_iter().flatten().any(|v| !v.is_finite()) {
            return Err(invalid("Invalid effect"));
        }
        self.state.inputs.effects = [blink, lip];
        Ok(())
    }
    pub fn model(&self) -> &CompiledModel {
        &self.state.model
    }
    pub fn time(&self) -> f32 {
        self.state.time
    }
    pub fn worlds(&self) -> &[BoneWorld] {
        &self.published.worlds
    }
    pub fn frame(&self) -> RenderFrameView<'_> {
        RenderFrameView {
            model: &self.state.model,
            output: &self.published,
        }
    }
    pub fn plan(&self) -> &MotionPlan {
        self.state.plan()
    }
    pub fn select(&mut self, handle: MotionHandle) -> Result<(), Status> {
        self.state.model.plan(handle)?;
        self.state.layers.clear();
        self.state.motion = Some(handle);
        self.state.time = 0.;
        self.state.elapsed = None;
        self.state.physics = None;
        self.events.clear();
        self.custom = None;
        Ok(())
    }
    pub fn set_skins(&mut self, layers: &[SkinHandle]) -> Result<(), Status> {
        let p = &self.state.model.0;
        if layers.iter().any(|h| h.generation != p.generation) {
            return Err(invalid("Foreign skin handle"));
        }
        let skins: Vec<_> = layers.iter().map(|h| h.index).collect();
        self.active = p.topology.skin.active(&skins);
        self.state.skins = Some(skins);
        self.custom = None;
        Ok(())
    }
    pub fn setup_skins(&mut self) {
        let p = &self.state.model.0;
        self.active = p.topology.skin.active(&p.topology.setup);
        self.state.skins = None;
        self.custom = None;
    }
    pub fn set_attachment(&mut self, slot: &str, choice: Option<&str>) -> Result<(), Status> {
        let p = &self.state.model.0;
        let i = p
            .rig
            .slots
            .iter()
            .position(|s| s.id == slot)
            .ok_or_else(|| invalid(slot))?;
        let key = choice
            .map(|id| {
                p.topology.slots[i]
                    .choices
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid(id))
            })
            .transpose()?;
        self.state.overrides.retain(|v| v.0 != i);
        self.state.overrides.push((i, key));
        self.custom = None;
        Ok(())
    }
    pub fn clear_overrides(&mut self) {
        self.state.inputs = Default::default();
        self.state.bones.clear();
        self.state.overrides.clear();
        self.custom = None;
    }
    pub fn snapshot(&self) -> InstanceSnapshot {
        InstanceSnapshot {
            state: self.state.clone(),
            frame: self.published.clone(),
        }
    }
    pub fn restore(&mut self, snapshot: &InstanceSnapshot) -> Result<(), Status> {
        if !Arc::ptr_eq(&self.state.model.0, &snapshot.state.model.0) {
            return Err(invalid("Foreign snapshot"));
        }
        self.state.clone_from(&snapshot.state);
        let p = &self.state.model.0;
        self.active = p
            .topology
            .skin
            .active(self.state.skins.as_deref().unwrap_or(&p.topology.setup));
        self.custom = None;
        self.events.clear();
        self.published.clone_from(&snapshot.frame);
        Ok(())
    }
    pub fn fork(&self) -> Result<Self, Status> {
        Ok(Self {
            state: self.state.clone(),
            active: self.active.clone(),
            custom: None,
            workspace: Workspace::default(),
            published: self.published.clone(),
            events: vec![],
        })
    }
    /// Raw looping has no held frame or event dispatch.
    pub fn advance_looping(&mut self, dt: f32) -> Result<RenderFrameView<'_>, Status> {
        if !dt.is_finite() || dt < 0. {
            return Err(Status::error("INVALID_TIME", "Invalid delta"));
        }
        let duration = self.plan().duration();
        let t = if duration > 0. {
            ((f64::from(self.time()) + f64::from(dt)) % f64::from(duration)) as f32
        } else {
            0.
        };
        self.sample(if t < duration { t } else { 0. })
    }
    pub fn sample(&mut self, time: f32) -> Result<RenderFrameView<'_>, Status> {
        if !(0. ..=self.plan().duration()).contains(&time) {
            return Err(Status::error("INVALID_TIME", "Outside motion"));
        }
        self.sample_local(time)
    }
    fn sample_local(&mut self, time: f32) -> Result<RenderFrameView<'_>, Status> {
        self.evaluate(time, None, true)?;
        self.state.elapsed = None;
        self.state.physics = None;
        self.events.clear();
        Ok(self.frame())
    }
    /// Editing preview from setup. The caller's playback checkpoint is discarded.
    pub fn sample_editing(&mut self, time: f32) -> Result<RenderFrameView<'_>, Status> {
        self.sample_editing_with_progress(time, |_, _| true)
    }
    /// Cancellable replay of local skeletal physics, with transactional output.
    pub fn sample_editing_with_progress(
        &mut self,
        time: f32,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<RenderFrameView<'_>, Status> {
        if !progress(0, (time * 60.).ceil() as u32) {
            return Err(Status::error("PLAYBACK_CANCELLED", "Cancelled playback"));
        }
        if !self.state.model.0.physics {
            return self.sample(time);
        }
        if !(0. ..=self.plan().duration()).contains(&time) || time * 60. > 1_000_000. {
            return Err(Status::error("INVALID_TIME", "Outside editing range"));
        }
        let mut history = History::default();
        if self.state.model.0.controls.is_some() {
            history.control_state().2.editing = true;
            if !self
                .state
                .model
                .0
                .rig
                .constraints
                .iter()
                .any(|c| matches!(c.kind, ConstraintKind::Physics(_)))
            {
                // Local editing samples the current pose, with no model physics
                // or faded state inherited from previous motion ticks.
                history.time = f64::from(time);
                self.evaluate(time, Some(&mut history), true)?;
                self.state.elapsed = None;
                self.state.physics = None;
                self.events.clear();
                return Ok(self.frame());
            }
        }
        let plan = self.plan();
        let duration = plan
            .input
            .events
            .iter()
            .filter(|e| e.skeletal.is_some())
            .map(|e| e.time)
            .fold(plan.input.channels.duration(), f32::max);
        let end = f64::from(if self.state.model.0.controls.is_some() {
            time
        } else {
            time.min(duration)
        });
        let mut previous = None;
        loop {
            let next = crate::time::editing_tick(previous).min(end);
            if !progress((next * 60.).ceil() as u32, (end * 60.).ceil() as u32) {
                return Err(Status::error("PLAYBACK_CANCELLED", "Cancelled playback"));
            }
            for (id, track) in &self.plan().input.channels.physics_resets {
                if crate::physics::reset_in_range(
                    &track.keys,
                    previous.map(|p| p as f32),
                    next as f32,
                ) {
                    history.springs.reset_constraint(id);
                }
            }
            history.time = crate::time::integration_clock(history.time, previous, next);
            self.evaluate(next as f32, Some(&mut history), false)?;
            if next == end {
                break;
            }
            previous = Some(next);
        }
        history.display = true;
        self.evaluate(time, Some(&mut history), true)?;
        self.state.elapsed = None;
        self.state.physics = None;
        self.events.clear();
        Ok(self.frame())
    }
    fn evaluate(
        &mut self,
        time: f32,
        mut history: Option<&mut History>,
        publish: bool,
    ) -> Result<(), Status> {
        let p = &self.state.model.0;
        let plan = self.state.plan();
        let local = time;
        let time = local.min(plan.duration());
        let index = plan.discrete.partition_point(|d| d.time <= time) - 1;
        let d = &plan.discrete[index];
        let layers = self.state.skins.as_deref().unwrap_or(&p.topology.setup);
        let layout = if self.state.skins.is_none() && self.state.overrides.is_empty() {
            &d.layout
        } else {
            if self.custom.as_ref().is_none_or(|v| v.0 != index) {
                self.custom = Some((index, p.layout(d, layers, &self.state.overrides)?));
            }
            &self.custom.as_ref().unwrap().1
        };
        let w = &mut self.workspace;
        w.mixed = None;
        w.sample(p, plan, time);
        if let Some(c) = &p.controls {
            let selected = self.state.motion.map(|motion| Layer {
                motion,
                time: local,
                weight: 1.,
                mode: motion.mode,
            });
            w.output
                .controls
                .get_or_insert_with(Default::default)
                .evaluate(
                    p,
                    c,
                    &self.state.inputs,
                    selected.as_slice(),
                    history.as_deref_mut().map(History::control_state),
                )?;
        }
        w.override_bones(&self.state);
        w.solve(p, plan, layout, layers, &self.active, time, history)?;
        if !publish {
            return Ok(());
        }
        w.draw(p, plan, layout, time)?;
        std::mem::swap(&mut self.published, &mut w.output);
        self.state.layers.clear();
        self.state.time = time;
        Ok(())
    }
    pub fn sample_playback(&mut self, elapsed: f64) -> Result<RenderFrameView<'_>, Status> {
        let plan = self.plan();
        let position =
            crate::time::playback_position(elapsed, plan.playback_period(), plan.looping())?;
        self.sample_local(position.sample(plan.playback_period()))
    }
    pub fn events(&self) -> impl Iterator<Item = (u64, &MotionEvent)> {
        self.events
            .iter()
            .map(|&(cycle, i)| (cycle, &self.plan().input.events[i]))
    }
    pub fn advance(&mut self, dt: f64) -> Result<RenderFrameView<'_>, Status> {
        if !dt.is_finite() || dt < 0. {
            return Err(Status::error("INVALID_TIME", "Invalid delta"));
        }
        self.advance_to(crate::time::game_advance(
            self.state.elapsed.unwrap_or(0.),
            dt,
        ))
    }
    pub fn seek(&mut self, t: f64) -> Result<RenderFrameView<'_>, Status> {
        self.play_to(t, false)?;
        self.events.clear();
        Ok(self.frame())
    }
    fn play_to(&mut self, t: f64, resume: bool) -> Result<(), Status> {
        let plan = self.plan();
        let end = crate::time::playback_position(t, plan.playback_period(), plan.looping())?;
        if !self.state.model.0.physics {
            self.evaluate(end.sample(plan.playback_period()), None, true)?;
        } else {
            if t * 60. > 1_000_000. {
                return Err(Status::error(
                    "RESOURCE_LIMIT",
                    "Physics replay exceeds seek limit",
                ));
            }
            // Integrate only whole steps into the next checkpoint. A displayed
            // fractional tail is evaluated on a private copy of that checkpoint.
            let mut h = if resume {
                self.state.physics.clone()
            } else {
                None
            }
            .unwrap_or_default();
            if h.previous.is_none() {
                self.integrate(0., &mut h, false)?;
            }
            while f64::from(h.tick + 1) / 60. < t {
                h.tick += 1;
                self.integrate(f64::from(h.tick) / 60., &mut h, false)?;
            }
            if f64::from(h.tick + 1) / 60. == t {
                h.tick += 1;
                self.integrate(t, &mut h, true)?;
            } else {
                self.integrate(t, &mut h.clone(), true)?;
            }
            self.state.physics = Some(h);
        }
        self.state.elapsed = Some(t);
        Ok(())
    }
    fn integrate(&mut self, t: f64, h: &mut History, publish: bool) -> Result<(), Status> {
        let plan = self.plan();
        let pos = crate::time::playback_position(t, plan.playback_period(), plan.looping())?;
        let previous = h.previous.map(|p| p.local as f32);
        let cycles = pos.cycle - h.previous.map_or(0, |p| p.cycle);
        for (id, track) in &plan.input.channels.physics_resets {
            if crate::physics::reset_crossed(
                &track.keys,
                previous,
                pos.local as f32,
                cycles,
                plan.playback_period(),
            ) {
                h.springs.reset_constraint(id);
            }
        }
        h.previous = Some(pos);
        h.time = t;
        self.evaluate(pos.sample(plan.playback_period()), Some(h), publish)
    }
    pub fn advance_to(&mut self, t: f64) -> Result<RenderFrameView<'_>, Status> {
        if self.state.elapsed.is_some_and(|prev| t < prev) {
            return self.seek(t);
        }
        let plan = self.plan();
        let position =
            |t| crate::time::playback_position(t, plan.playback_period(), plan.looping());
        let previous = self.state.elapsed.map(position).transpose()?;
        let end = position(t)?;
        let mut pending = vec![];
        let start = previous.map_or(0, |p| p.cycle);
        if plan
            .input
            .events
            .iter()
            .any(MotionEvent::fires_in_motion_preview)
        {
            if end.cycle - start > 100_000 {
                return Err(Status::error("RESOURCE_LIMIT", "Too many event cycles"));
            }
            for cycle in start..=end.cycle {
                for (i, e) in plan.input.events.iter().enumerate() {
                    if e.fires_in_motion_preview()
                        && previous.is_none_or(|p| {
                            cycle > p.cycle || crate::time::key_time(e.time) > p.local
                        })
                        && (cycle < end.cycle || crate::time::key_time(e.time) <= end.local)
                    {
                        if pending.len() >= 100_000 {
                            return Err(Status::error("RESOURCE_LIMIT", "Too many events"));
                        }
                        pending.push((cycle, i));
                    }
                }
            }
        }
        self.play_to(t, true)?;
        self.events = pending;
        self.state.elapsed = Some(t);
        Ok(self.frame())
    }
}
impl InstanceState {
    fn plan(&self) -> &MotionPlan {
        let p = &self.model.0;
        self.motion.map_or(&p.rest, |h| &p.motions[h.index])
    }
}
impl Workspace {
    fn sample(&mut self, p: &Program, plan: &MotionPlan, time: f32) {
        let setup = p.topology.tree.setup();
        self.locals.clear();
        self.locals.extend_from_slice(setup);
        self.slider_images.clear();
        if p.sliders || plan.animated_colors {
            self.colors.clone_from(&p.topology.colors);
        }
        self.channels.clear();
        self.channels.resize_with(p.steps.len(), Default::default);
        for t in &plan.tracks {
            let i = t.target;
            let Some(v) = curve::sample_scalar(t.initial, &t.segments, time) else {
                continue;
            };
            match t.channel {
                Channel::Bone(c) => c.set(&mut self.locals[i], c.compose(c.value(setup[i]), v)),
                Channel::Constraint(c) => self.channels[i].set(c, Some(v)),
                c => {
                    self.colors[i][SlotColorChannel::from_channel(c).unwrap() as usize] =
                        v.clamp(0., 1.)
                }
            }
        }
    }
    fn solve(
        &mut self,
        p: &Program,
        plan: &MotionPlan,
        layout: &Layout,
        layers: &[usize],
        active: &[bool],
        time: f32,
        mut history: Option<&mut History>,
    ) -> Result<(), Status> {
        p.topology
            .tree
            .evaluate_into(&self.locals, &mut self.output.worlds)?;
        if p.steps.is_empty() {
            return Ok(());
        }
        self.scratch.clone_from(&self.locals);
        let mut pose = Pose {
            tree: &p.topology.tree,
            locals: &mut self.scratch,
            worlds: &mut self.output.worlds,
            lengths: &p.topology.lengths,
            authored_locals: &self.locals,
            terminal_path: false,
        };
        if let Some(h) = history.as_deref_mut().filter(|h| !h.display) {
            h.offsets.clear();
            h.offsets.resize(p.steps.len(), None);
        }
        for (i, (c, step)) in p.rig.constraints.iter().zip(&p.steps).enumerate() {
            if let Some(plan) = &step.solver {
                if !c.skin_required || step.skins.iter().any(|s| layers.contains(s)) {
                    plan.apply(
                        &mut pose,
                        active,
                        self.output
                            .controls
                            .as_ref()
                            .map_or(&[], |v| v.parameters.as_slice()),
                        self.rotations.get_or_insert_with(Default::default),
                    )?;
                }
                continue;
            }
            let b = if matches!(c.kind, ConstraintKind::Path { .. }) {
                p.topology.slots[step.target].bone
            } else {
                step.target
            };
            if !active[b] || c.skin_required && !step.skins.iter().any(|s| layers.contains(s)) {
                if let Some(h) = history.as_deref_mut() {
                    h.springs.skip_constraint(&c.id);
                }
                continue;
            }
            let values = Values {
                setup: &c.setup,
                animated: None,
                driven: None,
                indexed: Some(&self.channels[i]),
            };
            match &c.kind {
                ConstraintKind::Slider {
                    source,
                    looping,
                    additive,
                } => {
                    let mix = values.get(ConstraintChannel::Mix, 0.) as f32;
                    if mix == 0. {
                        continue;
                    }
                    let motion = &p.motions[step.slider.unwrap()];
                    let duration = motion.duration() as f64;
                    let (_, mapped) =
                        crate::slider::time(&pose, b, source, &values, *looping, duration);
                    if !mapped.is_finite() {
                        return Err(invalid(&c.id));
                    }
                    let time = crate::slider::local(mapped, *looping, duration) as f32;
                    if time < 0. {
                        continue;
                    }
                    for t in &motion.tracks {
                        let Some(value) = curve::sample_scalar(t.initial, &t.segments, time) else {
                            continue;
                        };
                        let j = t.target;
                        match t.channel {
                            Channel::Bone(ch) => {
                                if active[j] {
                                    let v = crate::slider::bone(
                                        ch,
                                        ch.value(p.topology.tree.setup()[j]),
                                        ch.value(pose.locals[j]),
                                        value,
                                        mix,
                                        *additive,
                                    );
                                    ch.set(&mut pose.locals[j], v);
                                }
                            }
                            Channel::Constraint(ch) => {
                                let current = self.channels[j]
                                    .get(ch)
                                    .or_else(|| p.rig.constraints[j].setup.get(&ch).copied())
                                    .unwrap_or_default();
                                let v = crate::slider::control(current, value, mix, *additive);
                                if !v.is_finite() {
                                    return Err(invalid(&c.id));
                                }
                                self.channels[j].set(ch, Some(v));
                            }
                            color => {
                                let dst = &mut self.colors[j]
                                    [SlotColorChannel::from_channel(color).unwrap() as usize];
                                *dst = (*dst + (value - *dst) * mix).clamp(0., 1.);
                            }
                        }
                    }
                    for (&i, keys) in &motion.sequences {
                        if let Some(frame) =
                            curve::sequence_frame(p.meshes[i].images.len(), keys, time)
                        {
                            self.slider_images.insert(i, frame);
                        }
                    }
                    for &j in &step.bones {
                        if active[j] {
                            pose.update(j);
                            pose.descendants(j);
                        }
                    }
                }
                ConstraintKind::Ik { scale_y } => {
                    if let Some(mix) = constraints::ik_mix(&step.bones, &p.topology.tree, &values) {
                        constraints::apply_ik(
                            &mut pose,
                            &step.bones,
                            step.target,
                            mix,
                            &values,
                            *scale_y,
                        );
                    }
                }
                ConstraintKind::Transform { .. } => {
                    constraints::apply_transform(
                        &mut pose,
                        &step.bones,
                        step.target,
                        &c.kind,
                        c.legacy_spine_42,
                        &values,
                    );
                }
                ConstraintKind::Path {
                    position_percent,
                    spacing,
                    rotation,
                    offset,
                } => {
                    let Some(j) = layout.selected[step.target] else {
                        continue;
                    };
                    let Some(shape) = p.rig.slots[step.target].members[j].control() else {
                        continue;
                    };
                    let ControlKind::Path {
                        closed,
                        constant_speed,
                        lengths,
                    } = &shape.kind
                    else {
                        continue;
                    };
                    p.points(
                        plan,
                        self.mixed.as_deref(),
                        step.target,
                        j,
                        time,
                        pose.worlds,
                        &mut self.vertices,
                        &mut self.points,
                        &mut self.source,
                    )?;
                    pose.terminal_path = p.terminal == Some(i);
                    let slot = pose.worlds[b];
                    constraints::path::apply(
                        &mut self.path,
                        &mut pose,
                        &step.bones,
                        &self.points,
                        *closed,
                        *constant_speed,
                        lengths,
                        *position_percent,
                        *spacing,
                        *rotation,
                        *offset,
                        slot,
                        &values,
                    );
                }
                ConstraintKind::Physics(config) => {
                    let Some(h) = history.as_deref_mut() else {
                        continue;
                    };
                    if values.get(ConstraintChannel::Mix, 1.) == 0. {
                        h.springs.skip_constraint(&c.id);
                        continue;
                    }
                    let before = pose.worlds[b];
                    if h.display {
                        if let Some(offset) = h.offsets[i] {
                            offset.apply(
                                &mut pose.worlds[b],
                                config,
                                values.get(ConstraintChannel::Mix, 1.),
                            );
                        }
                    } else {
                        h.offsets[i] = Some(h.springs.spring(&c.id).advance(
                            &mut pose.worlds[b],
                            pose.lengths[b].into(),
                            config,
                            &values,
                            h.time,
                            |_, _| {},
                        )?);
                    }
                    if before != pose.worlds[b] {
                        pose.recover_local(b);
                        pose.descendants(b);
                    }
                }
                _ => unreachable!(),
            }
        }
        if pose.worlds.iter().any(|w| {
            w.origin
                .iter()
                .chain(&w.x_axis)
                .chain(&w.y_axis)
                .any(|v| !v.is_finite())
        }) {
            return Err(invalid("Nonfinite pose"));
        }
        Ok(())
    }
}
impl Program {
    pub(super) fn points(
        &self,
        plan: &MotionPlan,
        mixed: Option<&layers::Mixed>,
        i: usize,
        j: usize,
        time: f32,
        worlds: &[BoneWorld],
        vertices: &mut Vec<Vec2>,
        points: &mut Vec<[f64; 2]>,
        offsets: &mut Vec<f32>,
    ) -> Result<(), Status> {
        let slot = &self.topology.slots[i];
        let Attachment::Control { skin, .. } = &slot.members[j] else {
            return Err(invalid("Control shape"));
        };
        let shape = self.rig.slots[i].members[j].control().unwrap();
        let deform = if let Some(m) = mixed {
            m.controls.get(&(i, j)).map(Vec::as_slice)
        } else if let Some(keys) = plan.controls.get(&(i, j)) {
            crate::deformation::sample_packed_into(keys, time, shape.deform_point_count(), offsets)?
                .then_some(offsets.as_slice())
        } else {
            None
        };
        vertices.clone_from(&shape.vertices);
        points.clear();
        if let Some(skin) = skin {
            skin.apply(
                shape.skinning.as_ref().unwrap(),
                worlds,
                vertices,
                [deform, None],
                None,
            )?;
            points.extend(vertices.iter().map(|p| [p.x as f64, p.y as f64]));
        } else {
            points.extend(vertices.iter().enumerate().map(|(i, p)| {
                worlds[slot.bone].point([
                    (p.x + deform.map_or(0., |v| v[2 * i])) as f64,
                    (p.y + deform.map_or(0., |v| v[2 * i + 1])) as f64,
                ])
            }));
        }
        Ok(())
    }
}
