//! Scheduled playback. A checkpoint only contains committed integration steps.
//! Fractional display samples have a separate event delivery boundary.
use super::*;
mod playback;
use crate::{
    executor::{due, Clock, Queue, Scheduler, Timing},
    time::Position,
};
pub use playback::*;

#[derive(Debug, Clone, Copy)]
pub struct Activation {
    /// Local clip seconds. A window loops over its exact length without an extra tail.
    pub range: Option<(f32, f32)>,
    /// Suppress keys beyond this fraction of an outgoing fade.
    pub event_threshold: f32,
    /// Minimum nonzero contribution for discrete attachment writes.
    pub attachment_threshold: f32,
    pub looping: LoopMode,
    pub speed: f64,
    pub motion: MotionHandle,
    pub lane: u32,
    pub mode: MixMode,
    pub weight: f32,
    /// Applies to all fades, including per-track overrides.
    pub fades_enabled: bool,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
}
impl Activation {
    pub fn new(motion: MotionHandle) -> Self {
        Self {
            motion,
            range: None,
            event_threshold: 1.,
            attachment_threshold: 0.5,
            looping: LoopMode::Inherit,
            speed: 1.,
            lane: 0,
            mode: motion.mode,
            fades_enabled: true,
            weight: 1.,
            fade_in: None,
            fade_out: None,
        }
    }
    pub fn immediate(motion: MotionHandle) -> Self {
        Self {
            fades_enabled: false,
            ..Self::new(motion)
        }
    }
}
impl CompiledModel {
    pub fn registration(&self, id: &str) -> Result<Activation, Status> {
        let (_, r) = self
            .registrations()
            .iter()
            .find(|(_, r)| r.id == id)
            .ok_or_else(|| invalid(id))?;
        Ok(Activation {
            fade_in: r.fade_in,
            fade_out: r.fade_out,
            ..Activation::new(self.motion(&r.clip_id)?)
        })
    }
    pub fn interactive_timeline(&self, seed: u32) -> Timeline {
        let mut clock = self.timeline();
        clock.state.seed = Some(seed);
        clock
    }
    pub fn timeline(&self) -> Timeline {
        self.timeline_with_skeletal_physics(true)
    }
    /// Choose whether skeletal springs run for this schedule and its snapshots.
    /// Other constraints and parameter physics keep their normal behavior.
    pub fn timeline_with_skeletal_physics(&self, enabled: bool) -> Timeline {
        Timeline {
            actor: self.instance(),
            state: TimelineSnapshot {
                model: self.clone(),
                queue: Queue::default(),
                transitions: Default::default(),
                seed: None,
                skeletal_physics: enabled,
                changes: vec![],
                before_tail: None,
                display: Default::default(),
                before_display: None,
                frame_events: vec![],
                time: None,
                absolute: false,
            },
            events: vec![],
            lifecycle: vec![],
            current: false,
            interpolation: None,
        }
    }
}
#[derive(Clone)]
enum Change {
    ParameterInput(usize, Option<f32>),
    Parameter(usize, Option<f32>),
    Expression(usize, Option<f32>),
    Switch(Option<usize>, ExpressionTransition),
    Part(usize, Option<f32>),
    Bone(usize, BoneChannel, Option<f32>),
    Skins(Option<Vec<usize>>),
    Attachment(usize, Option<usize>),
    Effects([Option<f32>; 2]),
    Clear,
}
#[derive(Clone, Default)]
struct Settings {
    inputs: controls::Inputs,
    skins: Option<Vec<usize>>,
    bones: Vec<(usize, BoneChannel, f32)>,
    overrides: Vec<(usize, Option<usize>)>,
}
impl Settings {
    fn install(&self, actor: &mut Instance) {
        // A rig-only plan consumes the resolved layer weights directly.
        // There are no parameter or property channels to read these inputs.
        if actor.state.model.0.controls.is_some()
            || !self.inputs.fades.is_empty()
            || !actor.state.inputs.fades.is_empty()
        {
            actor.state.inputs.clone_from(&self.inputs);
        }
        actor.state.overrides.clone_from(&self.overrides);
        actor.state.bones.clone_from(&self.bones);
        if actor.state.skins != self.skins {
            let p = &actor.state.model.0;
            actor.state.skins.clone_from(&self.skins);
            actor.active = p
                .topology
                .skin
                .active(self.skins.as_deref().unwrap_or(&p.topology.setup));
        }
    }
}
#[derive(Clone, Default)]
struct Checkpoint {
    playing: Vec<PlaybackState>,
    change: usize,
    settings: Settings,
    cursors: Vec<(u64, Position<f64>)>,
    time: Option<f64>,
    tick: u32,
    scheduler: Scheduler,
    layers: Vec<Layer>,
    history: Option<Box<History>>,
}
#[derive(Clone)]
pub struct TimelineSnapshot {
    model: CompiledModel,
    queue: Queue<Activation>,
    transitions: crate::executor::Transitions,
    seed: Option<u32>,
    skeletal_physics: bool,
    changes: Vec<(f64, Change)>,
    // On whole ticks the display itself is the committed checkpoint.
    // Only a fractional display needs a separate state for the next advance.
    before_tail: Option<Checkpoint>,
    display: Checkpoint,
    before_display: Option<Box<History>>,
    frame_events: Vec<EventIndex>,
    time: Option<f64>,
    absolute: bool,
}
impl TimelineSnapshot {
    fn has_pending(&self, cp: &Checkpoint, through: f64) -> bool {
        cp.scheduler.pending(&self.queue, through)
            || self
                .changes
                .get(cp.change)
                .is_some_and(|(at, _)| *at <= through)
    }

    fn render_into(&self, actor: &mut Instance) -> Result<(), Status> {
        self.display.settings.install(actor);
        actor.evaluate_layers(
            &self.display.layers,
            self.before_display.clone().as_deref_mut(),
            true,
        )
    }
}
pub struct Timeline {
    actor: Instance,
    state: TimelineSnapshot,
    events: Vec<EventIndex>,
    lifecycle: Vec<LifecycleEvent>,
    current: bool,
    // Presentation only. Snapshots and physics never depend on this buffer.
    interpolation: Option<Box<Interpolation>>,
}
#[derive(Default)]
struct Interpolation {
    tick: u64,
    presentation: Presentation,
    output: Output,
    exact: Option<Box<Instance>>,
}
#[derive(Default)]
enum Presentation {
    #[default]
    Endpoint,
    Midpoint,
    Reconstructed,
}
enum FrameMode<'a> {
    Full,
    Hidden,
    Interpolate(&'a mut Interpolation),
}
type EventIndex = (u64, u32, usize, u64, usize);
pub struct PlaybackEvent<'a> {
    pub lane: u32,
    pub activation: u64,
    pub motion: MotionHandle,
    pub cycle: u64,
    pub event: &'a MotionEvent,
}
impl Timeline {
    pub fn time(&self) -> f64 {
        self.state.time.unwrap_or(0.)
    }
    /// Change the fields requested for the next render. Re-reading the same
    /// time rebuilds the display without consuming inputs or delivering events.
    pub fn capture_motion_fields(&mut self, enabled: bool) {
        if self.actor.observe != enabled {
            self.actor.capture_motion_fields(enabled);
            self.current = false;
            self.interpolation = None;
        }
    }
    pub fn layer_envelope(&self, index: usize) -> Option<crate::mixing::Envelope> {
        self.state
            .display
            .settings
            .inputs
            .fades
            .get(index)
            .map(|p| p.fade)
    }
    pub fn layers(&self) -> &[Layer] {
        &self.state.display.layers
    }
    /// Whether the last published geometry and observations match the clock.
    pub fn has_current_frame(&self) -> bool {
        self.current
    }
    /// Last rendered sample, preserved during hidden updates.
    pub fn frame(&self) -> RenderFrameView<'_> {
        self.actor.frame()
    }
    /// Hidden updates have no display pose until the next visible evaluation.
    pub fn pose(&self) -> Option<PoseSnapshot> {
        self.current.then(|| self.actor.pose()).flatten()
    }
    pub fn worlds(&self) -> &[BoneWorld] {
        self.actor.worlds()
    }
    /// Activations remaining after sampling and releasing the display step.
    pub fn active_motions(&self) -> impl Iterator<Item = MotionHandle> + '_ {
        self.state
            .display
            .scheduler
            .active(&self.state.queue)
            .map(|a| a.motion)
    }
    /// Sample coordinates for each layer, including the held loop tail.
    pub fn positions(&self) -> impl Iterator<Item = crate::time::Position<f64>> + '_ {
        self.state
            .display
            .cursors
            .iter()
            .map(|(_, position)| *position)
    }
    /// Newly crossed events for the host. A seek or restore never delivers
    /// historical side effects.
    pub fn events(&self) -> impl Iterator<Item = PlaybackEvent<'_>> {
        self.resolve_events(&self.events)
    }
    /// Events in the last logical step of the displayed frame, even after
    /// seeking or restoring. Reading these records leaves delivery unchanged.
    pub fn frame_events(&self) -> impl Iterator<Item = PlaybackEvent<'_>> {
        self.resolve_events(&self.state.frame_events)
    }
    fn resolve_events<'a>(
        &'a self,
        events: &'a [EventIndex],
    ) -> impl Iterator<Item = PlaybackEvent<'a>> {
        let p = &self.state.model.0;
        events
            .iter()
            .map(|&(activation, lane, index, cycle, i)| PlaybackEvent {
                lane,
                activation,
                cycle,
                motion: self.state.model.motion_handle(index),
                event: &p.motions[index].input.events[i],
            })
    }
    /// Ports of the last rendered layer, preserved across hidden updates.
    pub fn motion_ports(&self, layer: usize) -> impl Iterator<Item = (&str, Option<f32>)> {
        self.actor.motion_ports(layer)
    }
    pub fn parameter(&self, id: &str) -> Option<f32> {
        self.actor.parameter(id)
    }
    fn change(&mut self, at: f64, change: Change) -> Result<(), Status> {
        if !at.is_finite() || at < self.time() {
            return Err(Status::error("INVALID_TIME", "Cannot enqueue in the past"));
        }
        if self.state.changes.len() >= 100_000 {
            return Err(invalid("Input limit exceeded"));
        }
        let index = self.state.changes.partition_point(|(t, _)| *t <= at);
        self.state.changes.insert(index, (at, change));
        Ok(())
    }
    fn parameter_index(&self, id: &str, value: Option<f32>) -> Result<usize, Status> {
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(invalid(id));
        }
        self.state
            .model
            .0
            .controls
            .as_ref()
            .ok_or_else(|| invalid(id))?
            .parameter(id)
    }
    /// Set the baseline before motion mixing on the first due update. The
    /// input suppresses automatic blink for this parameter until released.
    pub fn schedule_parameter_input(
        &mut self,
        at: f64,
        id: &str,
        value: f32,
    ) -> Result<(), Status> {
        let i = self.parameter_index(id, Some(value))?;
        self.change(at, Change::ParameterInput(i, Some(value)))
    }
    /// Restore the authored default before motion mixing and resume automatic blink.
    pub fn release_parameter_input(&mut self, at: f64, id: &str) -> Result<(), Status> {
        let i = self.parameter_index(id, None)?;
        self.change(at, Change::ParameterInput(i, None))
    }
    /// Persistent manual override after motion mixing. None removes the override.
    pub fn set_parameter(&mut self, at: f64, id: &str, value: Option<f32>) -> Result<(), Status> {
        let i = self.parameter_index(id, value)?;
        self.change(at, Change::Parameter(i, value))
    }
    pub fn set_expression(&mut self, at: f64, id: &str, weight: Option<f32>) -> Result<(), Status> {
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
        self.change(at, Change::Expression(i, weight))
    }
    pub fn switch_expression(
        &mut self,
        at: f64,
        expression: Option<Binding>,
        transition: ExpressionTransition,
    ) -> Result<(), Status> {
        let i = expression
            .map(|b| self.state.model.binding_index(b, ObjectKind::Expression))
            .transpose()?;
        let asset = i.map(|i| self.state.model.expression_registrations()[i].asset);
        self.change(at, Change::Switch(asset, transition))
    }
    pub fn set_part_opacity(
        &mut self,
        at: f64,
        part: Binding,
        value: Option<f32>,
    ) -> Result<(), Status> {
        let i = self.state.model.part_index(part, value)?;
        self.change(at, Change::Part(i, value))
    }
    pub fn set_bound_parameter(
        &mut self,
        at: f64,
        parameter: Binding,
        value: Option<f32>,
    ) -> Result<(), Status> {
        let i = self
            .state
            .model
            .binding_index(parameter, ObjectKind::Parameter)?;
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(invalid("Invalid parameter"));
        }
        self.change(at, Change::Parameter(i, value))
    }
    pub fn set_bone(
        &mut self,
        at: f64,
        id: &str,
        ch: BoneChannel,
        value: Option<f32>,
    ) -> Result<(), Status> {
        let i = self
            .state
            .model
            .bones()
            .iter()
            .position(|v| v.id == id)
            .ok_or_else(|| invalid(id))?;
        if value.is_some_and(|v| !v.is_finite()) {
            return Err(invalid(id));
        }
        self.change(at, Change::Bone(i, ch, value))
    }
    pub fn set_skins(&mut self, at: f64, layers: Option<&[SkinHandle]>) -> Result<(), Status> {
        let mut validate = self.state.model.instance();
        if let Some(layers) = layers {
            validate.set_skins(layers)?;
        }
        self.change(at, Change::Skins(validate.state.skins))
    }
    pub fn set_attachment(
        &mut self,
        at: f64,
        slot: &str,
        choice: Option<&str>,
    ) -> Result<(), Status> {
        let mut validate = self.state.model.instance();
        validate.set_attachment(slot, choice)?;
        let (i, key) = validate.state.overrides[0];
        self.change(at, Change::Attachment(i, key))
    }
    pub fn set_effects(
        &mut self,
        at: f64,
        blink: Option<f32>,
        lip: Option<f32>,
    ) -> Result<(), Status> {
        if [blink, lip].into_iter().flatten().any(|v| !v.is_finite()) {
            return Err(invalid("Invalid effect"));
        }
        self.change(at, Change::Effects([blink, lip]))
    }
    pub fn clear_overrides(&mut self, at: f64) -> Result<(), Status> {
        self.change(at, Change::Clear)
    }
    pub fn schedule(&mut self, at: f64, input: Activation) -> Result<u64, Status> {
        self.start(at, input, None)
    }
    /// Start on the next boundary of this playback, optionally overlapping it by local seconds.
    pub fn queue_after(
        &mut self,
        predecessor: u64,
        overlap: f64,
        mut input: Activation,
    ) -> Result<u64, Status> {
        self.check_control(self.time(), predecessor)?;
        let (_, parent, timing) = self.state.queue.playback(predecessor).unwrap();
        if !(0. ..=crate::time::key_time(timing.period)).contains(&overlap) {
            return Err(invalid("Invalid queue overlap"));
        }
        input.lane = parent.lane;
        self.start(self.time(), input, Some((predecessor, overlap)))
    }
    /// Applied to subsequently scheduled starts, including relative starts.
    pub fn set_transition(
        &mut self,
        from: MotionHandle,
        to: MotionHandle,
        span: Option<f32>,
    ) -> Result<(), Status> {
        self.state.model.plan(from)?;
        self.state.model.plan(to)?;
        if span.is_some_and(|v| !v.is_finite() || v < 0.) {
            return Err(invalid("Invalid transition duration"));
        }
        let table = Arc::make_mut(&mut self.state.transitions);
        let pair = (from.index, to.index);
        if let Some(value) = span {
            table.insert(pair, value);
        } else {
            table.remove(&pair);
        }
        Ok(())
    }
    fn start(
        &mut self,
        at: f64,
        input: Activation,
        after: Option<(u64, f64)>,
    ) -> Result<u64, Status> {
        let motion = self.state.model.plan(input.motion)?;
        if input
            .range
            .is_some_and(|(start, end)| !(0. <= start && start < end && end <= motion.duration()))
            || ![input.event_threshold, input.attachment_threshold]
                .into_iter()
                .all(|v| (0. ..=1.).contains(&v))
        {
            return Err(invalid("Invalid playback range or mix threshold"));
        }
        if !input.speed.is_finite() || input.speed <= 0. {
            return Err(Status::error(
                "INVALID_SPEED",
                "Expected a positive finite speed",
            ));
        }
        if !(0. ..=1.).contains(&input.weight)
            || [input.fade_in, input.fade_out]
                .into_iter()
                .flatten()
                .any(|t| !t.is_finite() || t < 0.)
        {
            return Err(invalid("Invalid weight or fade"));
        }
        self.enqueue(at, input, after)
    }
    pub fn stop(&mut self, at: f64, lane: u32) -> Result<(), Status> {
        self.validate_enqueue(at)?;
        self.state.queue.push(at, lane, None);
        Ok(())
    }
    fn validate_enqueue(&self, at: f64) -> Result<(), Status> {
        if !at.is_finite() || at < self.time() {
            return Err(Status::error("INVALID_TIME", "Cannot enqueue in the past"));
        }
        if self.state.queue.len() >= 100_000 {
            return Err(invalid("Queue limit exceeded"));
        }
        Ok(())
    }
    fn enqueue(
        &mut self,
        at: f64,
        input: Activation,
        after: Option<(u64, f64)>,
    ) -> Result<u64, Status> {
        self.validate_enqueue(at)?;
        let start = {
            let m = &self.state.model.0.motions[input.motion.index];
            let looping = m.duration() > 0.
                && match input.looping {
                    LoopMode::Inherit => m.looping(),
                    LoopMode::Once => false,
                    LoopMode::Loop => true,
                };
            let fades = crate::mixing::fades(
                (input.fade_in, input.fade_out),
                (m.input.fade_in, m.input.fade_out),
            );
            let window = input.range.map(|(a, b)| crate::time::elapsed(a, b));
            (
                input,
                Timing {
                    duration: window.unwrap_or_else(|| m.duration()),
                    speed: input.speed,
                    period: window.unwrap_or_else(|| m.period(looping)),
                    looping,
                    fades,
                    enabled: input.fades_enabled,
                    weight: input.weight,
                },
            )
        };
        Ok(self.state.queue.schedule(
            at,
            input.lane,
            start,
            input.motion.index,
            after,
            &self.state.transitions,
        ))
    }
    pub fn snapshot(&self) -> TimelineSnapshot {
        self.state.clone()
    }
    pub fn restore(&mut self, snapshot: &TimelineSnapshot) -> Result<(), Status> {
        if !Arc::ptr_eq(&snapshot.model.0, &self.state.model.0) {
            return Err(invalid("Foreign timeline snapshot"));
        }
        let mut next = snapshot.model.instance();
        next.observe = self.actor.observe;
        if snapshot.time.is_some() {
            snapshot.render_into(&mut next)?;
        }
        self.actor = next;
        self.state = snapshot.clone();
        self.current = snapshot.time.is_some();
        self.interpolation = None;
        self.lifecycle.clear();
        self.events.clear();
        Ok(())
    }
    pub fn fork(&self) -> Result<Self, Status> {
        let mut timeline = self.state.model.timeline();
        timeline.actor.observe = self.actor.observe;
        timeline.restore(&self.state)?;
        Ok(timeline)
    }
    pub fn advance(&mut self, dt: f64) -> Result<RenderFrameView<'_>, Status> {
        if !dt.is_finite() || dt < 0. {
            return Err(Status::error("INVALID_TIME", "Invalid delta"));
        }
        let t = crate::time::game_advance(self.time(), dt);
        self.run(t, false, false, FrameMode::Full, |_, _| true)
    }
    pub fn advance_to(&mut self, t: f64) -> Result<RenderFrameView<'_>, Status> {
        self.advance_to_with_progress(t, |_, _| true)
    }
    /// Present a 60 Hz stream with one full geometry evaluation every two
    /// consecutive ticks. The tick is absolute, in units of 1/60 second.
    /// Physics and events run at the requested tick. The returned render
    /// view trails by one tick after startup. Use it for drawing only.
    /// `frame()` refers to the last full evaluation. Check `has_current_frame()`
    /// before reading the pose or world matrices.
    ///
    /// Jumps and ordinary advances restart the pair. Startup, large stepped parameter
    /// changes and incompatible draw layouts use an exact middle sample.
    /// Use `advance_to` for exact sampling or abrupt inputs.
    pub fn advance_interpolated_tick(&mut self, tick: u64) -> Result<RenderFrameView<'_>, Status> {
        let t = tick as f64 / 60.;
        let previous = self.interpolation.as_ref().map(|cache| cache.tick);
        if previous == Some(tick) && !self.state.has_pending(&self.state.display, t) {
            self.events.clear();
            self.lifecycle.clear();
            return Ok(self.presentation());
        }
        let consecutive = tick > 0
            && previous == Some(tick - 1)
            && !self.state.has_pending(&self.state.display, self.time());
        let mut next = self.interpolation.take().unwrap_or_default();
        let between = consecutive && !self.current;
        let mode = if between {
            FrameMode::Interpolate(&mut next)
        } else if consecutive {
            FrameMode::Hidden
        } else {
            FrameMode::Full
        };
        let result = self
            .run(t, true, t < self.time(), mode, |_, _| true)
            .map(drop);
        if let Err(error) = result {
            self.interpolation = previous.map(|_| next);
            return Err(error);
        }
        if consecutive && !between {
            // History ticks evaluate controls without publishing geometry.
            // Preserve their actual values before the next solve overwrites them.
            if let Some(v) = &self.actor.workspace.output.controls {
                next.output
                    .controls
                    .get_or_insert_with(Default::default)
                    .parameters
                    .clone_from(&v.parameters);
            }
        }
        next.tick = tick;
        if !between {
            next.presentation = Presentation::Endpoint;
        }
        self.interpolation = Some(next);
        Ok(self.presentation())
    }
    fn presentation(&self) -> RenderFrameView<'_> {
        let cache = self.interpolation.as_ref().unwrap();
        match cache.presentation {
            Presentation::Endpoint => self.frame(),
            Presentation::Midpoint => RenderFrameView {
                model: &self.state.model,
                output: &cache.output,
            },
            Presentation::Reconstructed => cache.exact.as_ref().unwrap().frame(),
        }
    }
    /// Check cancellation before each canonical step, including the display
    /// sample. Cancelling discards pending integration and event delivery.
    pub fn advance_to_with_progress(
        &mut self,
        t: f64,
        progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<RenderFrameView<'_>, Status> {
        self.run(t, true, t < self.time(), FrameMode::Full, progress)
    }
    /// Advance a culled actor on the same canonical clock. Time, layers and
    /// events update normally. Geometry, world matrices and parameter reads
    /// remain at the last rendered sample. Calling advance_to at the same
    /// time makes the actor visible without any additional event delivery.
    pub fn advance_hidden_to(&mut self, t: f64) -> Result<(), Status> {
        self.run(t, true, t < self.time(), FrameMode::Hidden, |_, _| true)
            .map(drop)
    }
    pub fn seek(&mut self, t: f64) -> Result<RenderFrameView<'_>, Status> {
        self.run(t, true, true, FrameMode::Full, |_, _| true)
    }
    fn run(
        &mut self,
        t: f64,
        absolute: bool,
        seek: bool,
        mode: FrameMode<'_>,
        mut progress: impl FnMut(u32, u32) -> bool,
    ) -> Result<RenderFrameView<'_>, Status> {
        let render = !matches!(mode, FrameMode::Hidden);
        let steps = crate::time::ReplaySteps::new(t)
            .ok_or_else(|| Status::error("INVALID_TIME", "Time outside playback budget"))?;
        let state = &self.state;
        let p = &state.model.0;
        // The host counts absolute ticks, including zero. Preview
        // progress instead counts the work remaining after its checkpoint.
        let total = if t == 0. { 0 } else { steps.total() };
        let repeated = absolute && state.absolute && state.time == Some(t);
        if repeated && !seek && !state.has_pending(&state.display, t) {
            if !progress(total, total) {
                return Err(Status::error("PLAYBACK_CANCELLED", "Cancelled playback"));
            }
            if render && !self.current {
                state.render_into(&mut self.actor)?;
                self.current = true;
            }
            self.lifecycle.clear();
            self.events.clear();
            self.interpolation = None;
            return Ok(self.frame());
        }
        // An input inserted at an already committed tick replaces that step.
        // Replaying from the origin avoids integrating the same tick twice.
        let checkpoint = state.before_tail.as_ref().unwrap_or(&state.display);
        let stale = checkpoint
            .time
            .is_some_and(|time| state.has_pending(checkpoint, time));
        let mut cp = if seek || absolute && (!state.absolute || stale) {
            Checkpoint::default()
        } else if absolute {
            checkpoint.clone()
        } else {
            state.display.clone()
        };
        let stateful = p.physics || p.controls.is_some() || state.seed.is_some();
        if stateful && cp.history.is_none() {
            cp.history = Some(Box::new(History {
                bypass_springs: !state.skeletal_physics,
                ..Default::default()
            }));
        }
        let mut pending = vec![];
        let mut lifecycle = vec![];
        let mut frame_events = vec![];
        let mut before = None;
        let mut step =
            |cp: &mut Checkpoint, next: f64, last: bool, delta: f32| -> Result<(), Status> {
                if !progress(if last { total } else { cp.tick }, total) {
                    return Err(Status::error("PLAYBACK_CANCELLED", "Cancelled playback"));
                }
                let emitter = Delivery {
                    lifecycle: (!seek && state.time.is_none_or(|through| next >= through))
                        .then_some(&mut lifecycle),
                    // Replaying old ticks can revisit activations no longer in display.cursors.
                    // Only newly crossed ticks may produce host side effects.
                    pending: (!seek && state.time.is_none_or(|through| next > through))
                        .then_some(&mut pending),
                    frame: last.then_some(&mut frame_events),
                    delivered: &state.display,
                };
                for (at, change) in due(&state.changes, &mut cp.change, next, |c| c.0) {
                    cp.apply(change, *at, &state.model);
                }
                cp.settings.inputs.interactive = state.seed;
                cp.step(p, &state.queue, next, delta, emitter)?;
                if last {
                    before = cp.history.clone();
                }
                let publish = last && render;
                if publish || stateful {
                    cp.settings.install(&mut self.actor);
                    self.actor
                        .evaluate_layers(&cp.layers, cp.history.as_deref_mut(), publish)?;
                }
                Ok(())
            };
        let mut before_tail = None;
        if absolute {
            let completed = cp.tick;
            crate::executor::replay(
                &mut cp,
                steps,
                completed,
                |cp, _| cp.clone(),
                |cp, update| {
                    if update.whole {
                        cp.tick = update.index;
                    }
                    let delta = update.delta(cp.time.unwrap_or(0.) as f32);
                    step(cp, update.time, update.last, delta)
                },
                |_, _, tail| {
                    before_tail = tail;
                    Ok(())
                },
            )?;
        } else {
            let delta = (t - cp.time.unwrap_or(0.)) as f32;
            step(&mut cp, t, true, delta)?;
        }
        if let FrameMode::Interpolate(cache) = mode {
            // Publishing swapped the old endpoint into the workspace. The
            // last hidden step is still available until we commit this step.
            // Startup can include a sharp initial physics impulse. Also keep
            // one-tick skin and attachment overrides between equal endpoints.
            let stable = cache.tick > 2
                && self.lifecycle.is_empty()
                && lifecycle.is_empty()
                && state.display.settings.skins == cp.settings.skins
                && state.display.settings.overrides == cp.settings.overrides;
            if stable
                && cache.output.midpoint(
                    &state.model,
                    &self.actor.workspace.output,
                    &self.actor.published,
                )
            {
                cache.presentation = Presentation::Midpoint;
            } else {
                // Rebuild only the skipped sample. Its private actor cannot
                // advance the main simulation or redeliver events.
                let exact = cache
                    .exact
                    .get_or_insert_with(|| Box::new(state.model.instance()));
                if let Err(error) = state.render_into(exact) {
                    std::mem::swap(&mut self.actor.published, &mut self.actor.workspace.output);
                    return Err(error);
                }
                cache.presentation = Presentation::Reconstructed;
            }
        }
        self.state.before_tail = before_tail;
        self.state.queue.published(t, &cp.scheduler);
        self.state.display = cp;
        self.state.before_display = before;
        self.state.time = Some(t);
        self.state.absolute = absolute;
        self.state.frame_events = frame_events;
        self.current = render;
        self.interpolation = None;
        self.events = pending;
        self.lifecycle = lifecycle;
        Ok(self.frame())
    }
}

struct Delivery<'a> {
    lifecycle: Option<&'a mut Vec<LifecycleEvent>>,
    pending: Option<&'a mut Vec<EventIndex>>,
    frame: Option<&'a mut Vec<EventIndex>>,
    delivered: &'a Checkpoint,
}
fn append_event<T>(events: &mut Vec<T>, event: T) -> Result<(), Status> {
    if events.len() >= 100_000 {
        return Err(invalid("Event capacity"));
    }
    events.push(event);
    Ok(())
}
impl Checkpoint {
    fn apply(&mut self, change: &Change, at: f64, model: &CompiledModel) {
        match *change {
            Change::ParameterInput(i, value) => {
                // A scheduled input writes the baseline once. Keep it in the
                // checkpoint so a hidden or restored frame replays that write.
                self.history
                    .get_or_insert_with(Default::default)
                    .control_state()
                    .2
                    .pending_inputs
                    .push((i, value));
            }
            Change::Part(i, value) => self.settings.inputs.part(i, value),
            Change::Switch(slot, transition) => {
                self.settings
                    .inputs
                    .expressions
                    .switch(slot, at, transition, model.expressions())
            }
            Change::Expression(i, value) => self.settings.inputs.expressions.set(i, value, at),
            Change::Parameter(i, value) => {
                let list = &mut self.settings.inputs.overrides;
                list.retain(|v| v.0 != i);
                if let Some(v) = value {
                    list.push((i, v));
                }
            }
            Change::Bone(i, c, value) => {
                self.settings.bones.retain(|v| v.0 != i || v.1 != c);
                if let Some(v) = value {
                    self.settings.bones.push((i, c, v));
                }
            }
            Change::Attachment(i, key) => {
                self.settings.overrides.retain(|v| v.0 != i);
                self.settings.overrides.push((i, key));
            }
            Change::Skins(ref layers) => self.settings.skins.clone_from(layers),
            Change::Effects(v) => self.settings.inputs.effects = v,
            Change::Clear => {
                self.settings.inputs = Default::default();
                self.settings.bones.clear();
                self.settings.overrides.clear();
            }
        }
    }
    fn step(
        &mut self,
        p: &Program,
        commands: &Queue<Activation>,
        time: f64,
        delta: f32,
        mut delivery: Delivery<'_>,
    ) -> Result<(), Status> {
        if let Some(history) = &mut self.history {
            history.control_clock = Some(time);
            history.time += f64::from(delta);
        }
        self.time = Some(time);
        self.layers.clear();
        self.settings.inputs.fades.clear();
        self.cursors.clear();
        self.playing.clear();
        self.scheduler.step(
            commands,
            Clock::Host(time),
            std::convert::identity,
            |input, mut sample| {
                let i = input.motion.index;
                let m = &p.motions[i];
                if let Some((start, end)) = input.range {
                    sample.position.local = sample.interval.window(start, end);
                    sample.period = end;
                }
                let interval = sample.interval;
                let playing = PlaybackState::sample(input, &sample);
                playing.report(&sample, &mut delivery)?;
                self.playing.push(playing);
                if playing.fade_out <= input.event_threshold
                    && !m.input.events.is_empty()
                    && (delivery.pending.is_some() || delivery.frame.is_some())
                {
                    let prior = delivery
                        .delivered
                        .cursors
                        .iter()
                        .find(|v| v.0 == sample.serial)
                        .map(|v| v.1);
                    if interval.cycles() > 100_000 {
                        return Err(invalid("Event cycle limit"));
                    }
                    for (cycle, j) in sample.events(&m.input.events) {
                        let record = (sample.serial, input.lane, i, cycle, j);
                        if let Some(frame) = &mut delivery.frame {
                            append_event(frame, record)?;
                        }
                        if let Some(pending) = &mut delivery.pending {
                            if prior.is_none_or(|q| {
                                cycle > q.cycle
                                    || cycle == q.cycle
                                        && crate::time::key_time(m.input.events[j].time) > q.local
                            }) {
                                append_event(pending, record)?;
                            }
                        }
                    }
                }
                if let Some(h) = self.history.as_mut().filter(|h| !h.bypass_springs) {
                    sample.reset(&m.input.channels.physics_resets, &mut h.springs, |_| {});
                }
                self.layers.push(Layer {
                    motion: input.motion,
                    mode: input.mode,
                    weight: sample.envelope.contribution(),
                    time: sample.position.sample(sample.period),
                });
                self.settings.inputs.fades.push(controls::LayerPolicy {
                    fade: sample.envelope,
                    looping: sample.looping && input.range.is_none(),
                    attachments: input.attachment_threshold,
                });
                self.cursors.push((sample.serial, sample.position));
                Ok(())
            },
        )?;
        if let Some(out) = delivery.lifecycle {
            for &activation in &self.scheduler.cancellations {
                if !delivery.delivered.scheduler.cancelled(activation) {
                    let (_, a, _) = commands.playback(activation).unwrap();
                    append_event(
                        out,
                        LifecycleEvent {
                            activation,
                            lane: a.lane,
                            motion: a.motion,
                            cycle: 0,
                            kind: LifecycleKind::Cancelled,
                        },
                    )?;
                }
            }
        }
        Ok(())
    }
}
