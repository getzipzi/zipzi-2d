use super::*;
use constraints::Values;
use output::Output;
mod layers;
mod timeline;
pub use layers::Layer;
pub use timeline::{
    Activation, Interruption, LifecycleEvent, LifecycleKind, LoopMode, PlaybackEvent,
    PlaybackPhase, PlaybackState, Timeline, TimelineSnapshot,
};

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
    bypass_springs: bool,
    previous: Option<crate::time::Position<f64>>,
    time: f64,
    tick: u32,
}
impl constraints::Simulation for History {
    fn springs(&mut self) -> &mut crate::physics::SkeletalPhysics {
        &mut self.springs
    }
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
/// A fixed selection and fixed input set. Only complete local integration
/// ticks may seed a later edit. The actor cannot be mutated behind the cursor.
pub struct EditingSession {
    actor: Instance,
    last: Option<(f64, Box<History>)>,
}
impl EditingSession {
    pub fn actor(&self) -> &Instance {
        &self.actor
    }
    pub fn capture_motion_fields(&mut self, enabled: bool) {
        self.actor.capture_motion_fields(enabled);
    }
    pub fn sample_editing_with_progress(
        &mut self,
        time: f32,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<RenderFrameView<'_>, Status> {
        self.actor
            .sample_editing_from(time, progress, Some(&mut self.last))
    }
}
pub struct Instance {
    state: InstanceState,
    active: Vec<bool>,
    custom: Option<(usize, Layout)>,
    workspace: Workspace,
    published: Output,
    observe: bool,
    events: Vec<(u64, usize)>,
}
#[derive(Default)]
pub(super) struct Workspace {
    pub(super) locals: Vec<BoneLocal>,
    direct_bones: Vec<usize>,
    pub scratch: constraints::Workspace,
    pub skin_worlds: Vec<BoneWorld>,
    pub mixed: Option<Box<layers::Mixed>>,
    pub colors: Vec<[f32; 7]>,
    color_weights: Vec<[f32; 7]>,
    pub slider_images: HashMap<usize, usize>,
    channels: Vec<ConstraintWrites>,
    pub source: Vec<f32>,
    pub native: Vec<f32>,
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
            observe: false,
            events: vec![],
        }
    }
    pub fn capture_motion_fields(&mut self, enabled: bool) {
        self.observe = enabled;
    }
    pub fn set_bound_parameter(
        &mut self,
        binding: Binding,
        value: Option<f32>,
    ) -> Result<(), Status> {
        let i = self
            .state
            .model
            .binding_index(binding, ObjectKind::Parameter)?;
        self.override_parameter(i, value)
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
        self.override_parameter(i, value)
    }
    fn override_parameter(&mut self, i: usize, value: Option<f32>) -> Result<(), Status> {
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(invalid("Non-finite parameter"));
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
    /// Numeric Function ports of one layer of the last published frame, in
    /// execution order. Paths distinguish calls to the same definition.
    /// An inactive port has no value. Reading does not evaluate the graph.
    pub fn motion_ports(&self, layer: usize) -> impl Iterator<Item = (&str, Option<f32>)> {
        use zipzi_contract::function::playback::Statement;
        let p = &self.state.model.0;
        let writes = self
            .published
            .controls
            .as_ref()
            .and_then(|c| c.layer_calls.get(layer));
        writes.into_iter().flat_map(move |w| {
            let script = w.motion.and_then(|i| {
                p.controls
                    .as_ref()?
                    .input
                    .functions
                    .get(&p.motions[i].input.id)
            });
            script
                .into_iter()
                .flat_map(|s| &s.statements)
                .filter_map(|s| match s {
                    Statement::Read(port) => Some(port.id.as_str()),
                    _ => None,
                })
                .zip(w.ports.iter().copied())
        })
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
        self.state.inputs.expressions.set(i, weight, 0.);
        Ok(())
    }
    /// Override the local opacity after automatic pose fades. None releases it.
    pub fn set_part_opacity(&mut self, part: Binding, value: Option<f32>) -> Result<(), Status> {
        let i = self.state.model.part_index(part, value)?;
        self.state.inputs.part(i, value);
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
        for h in layers {
            p.check_handle(h.generation, h.namespace)?;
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
        let (i, key) = p
            .topology
            .attachment(slot, choice)
            .map_err(|e| invalid(e.message))?;
        if let Some((_, current)) = self.state.overrides.iter_mut().find(|v| v.0 == i) {
            if *current == key {
                return Ok(());
            }
            *current = key;
        } else {
            self.state.overrides.push((i, key));
        }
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
            observe: self.observe,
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
    pub fn into_editing(self) -> EditingSession {
        EditingSession {
            actor: self,
            last: None,
        }
    }
    /// Editing preview from setup. The caller's playback checkpoint is discarded.
    pub fn sample_editing(&mut self, time: f32) -> Result<RenderFrameView<'_>, Status> {
        self.sample_editing_with_progress(time, |_, _| true)
    }
    /// Cancellable replay of local skeletal physics, with transactional output.
    pub fn sample_editing_with_progress(
        &mut self,
        time: f32,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<RenderFrameView<'_>, Status> {
        self.sample_editing_from(time, progress, None)
    }

    fn sample_editing_from(
        &mut self,
        time: f32,
        mut progress: impl FnMut(u32, u32) -> bool,
        retained: Option<&mut Option<(f64, Box<History>)>>,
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
        use crate::time::{editing_steps, EditingTail};
        let start = retained
            .as_deref()
            .and_then(|saved| saved.as_ref())
            .filter(|(t, _)| *t <= end)
            .map(|(t, state)| {
                history.clone_from(state);
                *t
            });
        let mut checkpoint = None;
        for (previous, next) in editing_steps(start, end, EditingTail::Include) {
            if retained.is_some() && next < crate::time::editing_tick(previous) {
                checkpoint = previous.map(|t| (t, Box::new(history.clone())));
            }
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
        }
        if retained.is_some() && checkpoint.is_none() {
            checkpoint = Some((end, Box::new(history.clone())));
        }
        history.display = true;
        self.evaluate(time, Some(&mut history), true)?;
        if let Some(saved) = retained {
            *saved = checkpoint;
        }
        self.state.elapsed = None;
        self.state.physics = None;
        self.events.clear();
        Ok(self.frame())
    }
    fn evaluate(
        &mut self,
        time: f32,
        history: Option<&mut History>,
        publish: bool,
    ) -> Result<(), Status> {
        let selected = self.state.motion.map(|motion| Layer {
            motion,
            time,
            weight: 1.,
            mode: motion.mode,
        });
        self.evaluate_frame(selected.as_slice(), Some(time), history, publish)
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
            let steps = crate::time::ReplaySteps::new(t).ok_or_else(|| {
                Status::error("RESOURCE_LIMIT", "Physics replay exceeds seek limit")
            })?;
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
            if steps.target_tick() == Some(h.tick) {
                // Re-read the current pose with any changed manual overrides.
                self.integrate(t, &mut h.clone(), true)?;
            }
            let completed = h.tick;
            crate::executor::replay(
                &mut h,
                steps,
                completed,
                |h, _| h.clone(),
                |h, update| {
                    if update.whole {
                        h.tick = update.index;
                    }
                    self.integrate(update.time, h, update.last)
                },
                |h, _, base| {
                    if let Some(base) = base {
                        *h = base;
                    }
                    Ok(())
                },
            )?;
            self.state.physics = Some(h);
        }
        self.state.elapsed = Some(t);
        Ok(())
    }
    fn integrate(&mut self, t: f64, h: &mut History, publish: bool) -> Result<(), Status> {
        let plan = self.plan();
        let pos = crate::time::playback_position(t, plan.playback_period(), plan.looping())?;
        let interval = crate::time::Interval::new(h.previous, pos, plan.playback_period());
        for (id, track) in &plan.input.channels.physics_resets {
            if interval.resets(&track.keys) {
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
        let interval = crate::time::Interval::new(previous, end, plan.playback_period());
        if plan
            .input
            .events
            .iter()
            .any(MotionEvent::fires_in_motion_preview)
        {
            if interval.cycles() > 100_000 {
                return Err(Status::error("RESOURCE_LIMIT", "Too many event cycles"));
            }
            for (cycle, i) in interval.events(&plan.input.events, crate::time::EventOrigin::Raw) {
                if pending.len() >= 100_000 {
                    return Err(Status::error("RESOURCE_LIMIT", "Too many events"));
                }
                pending.push((cycle, i));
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
impl MotionPlan {
    fn samples<'a>(
        &'a self,
        time: f32,
        calls: Option<&'a calls::Writes>,
    ) -> impl Iterator<Item = (Channel, usize, f32)> + 'a {
        let nested = calls.map_or(&[][..], |writes| writes.scalars.as_slice());
        self.tracks
            .samples(time, self.input.restricted, |_| true)
            .filter(move |&(_, c, i, _)| !nested.iter().any(|&(key, j, _)| key == c && i == j))
            .map(|(_, c, i, v)| (c, i, v))
            .chain(nested.iter().copied())
    }
}
impl Workspace {
    /// Character writes sit below authored motion keys and manual choices.
    /// Keep using the interval layout if a character only changes a sequence.
    fn character_discrete(&self, p: &Program, d: &Discrete) -> Option<Discrete> {
        let values = self.output.controls.as_ref()?;
        let steps = &values.character.steps;
        let nested = values.layer_calls.first().filter(|_| self.mixed.is_none());
        if steps.attachments.is_empty()
            && steps.priorities.is_empty()
            && nested.is_none_or(|v| v.attachments.is_empty() && !v.order_written)
        {
            return None;
        }
        let mut choices = d.choices.clone();
        for &(slot, key) in &steps.attachments {
            if !d.written.contains(&slot) {
                choices[slot] = key;
            }
        }
        if let Some(writes) = nested {
            for &(slot, key) in &writes.attachments {
                choices[slot] = key;
            }
        }
        let mut orders = d.orders.clone();
        if let Some(writes) = nested.filter(|w| w.order_written) {
            writes.replace_order(p, &mut orders);
        }
        for &(item, value) in steps.priorities.iter().rev() {
            if matches!(orders[item], DrawPriority::Setup(_)) {
                orders[item] = DrawPriority::Authored(value);
            }
        }
        Some(Discrete {
            time: d.time,
            choices,
            orders,
            written: vec![],
            order_written: false,
            layout: Layout::default(),
        })
    }

    fn sample(&mut self, p: &Program, plan: &MotionPlan, time: f32) {
        let setup = p.topology.tree.setup();
        self.direct_bones.clear();
        self.locals.clear();
        self.locals.extend_from_slice(setup);
        if let Some(values) = &self.output.controls {
            for &(i, local) in &values.scene.locals {
                self.locals[i] = local;
            }
        }
        self.slider_images.clear();
        let driven = p.controls.as_ref().is_some_and(|c| c.character_colors);
        if driven {
            self.color_weights.clear();
            self.color_weights.resize(p.topology.colors.len(), [0.; 7]);
        }
        let calls = self
            .output
            .controls
            .as_ref()
            .and_then(|v| v.layer_calls.first())
            .filter(|_| !plan.id().is_empty());
        if p.sliders
            || driven
            || !plan.tracks.color_slots.is_empty()
            || calls.is_some_and(|v| !v.scalars.is_empty())
        {
            self.colors.clone_from(&p.topology.colors);
        }
        self.channels.clear();
        self.channels.resize_with(p.steps.len(), Default::default);
        for (channel, i, v) in plan.samples(time, calls) {
            match channel {
                Channel::Bone(c) => {
                    c.apply(&mut self.locals[i], v);
                    if p.rig.bones[i].inherit == crate::Inherit::Direction
                        || c.appearance().is_some()
                    {
                        self.direct_bones.push(i);
                    }
                }
                Channel::Constraint(c) => self.channels[i].set(c, Some(v)),
                c => {
                    let j = SlotColorChannel::from_channel(c).unwrap() as usize;
                    self.colors[i][j] = v.clamp(0., 1.);
                    if driven {
                        self.color_weights[i][j] = 1.;
                    }
                }
            }
        }
    }
    fn finish_direct_bones(&mut self, p: &Program) {
        for i in self.direct_bones.drain(..) {
            crate::shape::finish_motion(&p.rig.bones[i], &mut self.locals[i], || {
                self.output
                    .controls
                    .as_ref()
                    .and_then(|v| v.scene.local_base(i))
                    .unwrap_or(p.topology.tree.setup()[i])
            });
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
        history: Option<&mut History>,
    ) -> Result<(), Status> {
        let mut history = history.filter(|h| !h.bypass_springs);
        if let Some(h) = history.as_deref_mut().filter(|h| !h.display) {
            h.offsets.clear();
            h.offsets.resize(p.steps.len(), None);
        }
        if p.topology.tree.has_motion_spaces() && p.steps.is_empty() {
            self.scratch.locals.clone_from(&self.locals);
        }
        constraints::solve(
            &p.topology.tree,
            &p.topology.lengths,
            &self.locals,
            &mut self.scratch.locals,
            &mut self.output.worlds,
            p.rig
                .constraints
                .iter()
                .zip(&p.steps)
                .map(|(c, s)| (c, &s.binding)),
            active,
            layers,
            p.terminal,
            history,
            |i, pose, history| {
                let Some(mut pose) = pose else { return Ok(()) };
                let c = &p.rig.constraints[i];
                let step = &p.steps[i];
                let b = step.binding.source;
                if let Some(plan) = &step.solver {
                    plan.apply(
                        &mut pose,
                        active,
                        self.output
                            .controls
                            .as_ref()
                            .map_or(&[], |v| v.parameters.as_slice()),
                        self.rotations.get_or_insert_with(Default::default),
                    )?;
                    return Ok(());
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
                            return Ok(());
                        }
                        let (index, selected) = step.slider.as_ref().unwrap();
                        let motion = &p.motions[*index];
                        let duration = motion.duration() as f64;
                        let (_, mapped) =
                            crate::slider::time(&pose, b, source, &values, *looping, duration);
                        if !mapped.is_finite() {
                            return Err(invalid(&c.id));
                        }
                        let time = crate::slider::local(mapped, *looping, duration) as f32;
                        if time < 0. {
                            return Ok(());
                        }
                        let nested = if let (Some(controls), Some(values), Some(mask)) =
                            (&p.controls, &mut self.output.controls, selected)
                        {
                            Some(controls.slider_outputs(motion, time, values, mask)?)
                        } else {
                            None
                        };
                        let calls = nested.into_iter().flat_map(|w| w.scalars.iter().copied());
                        let samples = motion
                            .tracks
                            .samples(time, motion.input.restricted, |_| true)
                            .map(|(_, channel, j, value)| (channel, j, value));
                        for (channel, j, value) in samples.chain(calls) {
                            match channel {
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
                        for (&i, (len, keys)) in &motion.sequences {
                            if let Some(frame) = curve::sequence_frame(*len, keys, time) {
                                self.slider_images.insert(i, frame);
                            }
                        }
                        if let Some(outputs) = nested {
                            self.slider_images.extend(outputs.images.iter().copied());
                        }
                        pose.propagate(step.binding.bones.iter().copied().filter(|&j| active[j]));
                    }
                    ConstraintKind::Ik { .. } | ConstraintKind::Transform { .. } => {
                        step.binding.spatial(c, &mut pose, &values);
                    }
                    ConstraintKind::Path { .. } => {
                        let Some(j) = layout.selected[step.binding.target] else {
                            return Ok(());
                        };
                        let Some(shape) = p.rig.slots[step.binding.target].members[j].control()
                        else {
                            return Ok(());
                        };
                        if !matches!(shape.kind, ControlKind::Path { .. }) {
                            return Ok(());
                        }
                        p.points(
                            plan,
                            self.mixed.as_deref(),
                            self.output
                                .controls
                                .as_ref()
                                .and_then(|v| v.layer_calls.first()),
                            step.binding.target,
                            j,
                            time,
                            pose.worlds,
                            &mut self.scratch.control,
                            &mut self.source,
                        )?;
                        step.binding.path(
                            c,
                            &mut pose,
                            &values,
                            &shape.kind,
                            &self.scratch.control.points,
                            &mut self.scratch.path,
                        );
                    }
                    ConstraintKind::Physics(_) => {
                        let Some(h) = history else {
                            return Ok(());
                        };
                        let input = if h.display {
                            constraints::PhysicsInput::Display(h.offsets[i])
                        } else {
                            constraints::PhysicsInput::Advance(&mut h.springs, h.time)
                        };
                        let offset =
                            step.binding
                                .physics(c, &mut pose, &values, input, |_, _| {})?;
                        if !h.display {
                            h.offsets[i] = offset;
                        }
                    }
                    _ => unreachable!(),
                }
                Ok(())
            },
        )
    }
}
impl Program {
    pub(super) fn points(
        &self,
        plan: &MotionPlan,
        mixed: Option<&layers::Mixed>,
        nested: Option<&calls::Writes>,
        i: usize,
        j: usize,
        time: f32,
        worlds: &[BoneWorld],
        control: &mut crate::skinning::ControlPoints,
        offsets: &mut Vec<f32>,
    ) -> Result<(), Status> {
        let slot = &self.topology.slots[i];
        let deform = if let Some(m) = mixed {
            m.controls.get(&(i, j)).map(Vec::as_slice)
        } else if let Some(values) = nested.and_then(|w| w.offset(calls::Offset::Control(i, j))) {
            Some(values)
        } else if let Some((n, source)) = plan.controls.get(&(i, j)) {
            source
                .sample_into(time, *n, offsets)?
                .then_some(offsets.as_slice())
        } else {
            None
        };
        control.evaluate(
            &self.rig.slots[i].members[j],
            slot.members[j].skinning(),
            slot.bone,
            worlds,
            deform,
        )
    }
}
