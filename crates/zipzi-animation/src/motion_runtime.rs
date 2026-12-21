//! Motion stage. The owner supplies one clock and frame for all stages.
use crate::eye_blink::{AutoEyeBlink, BlinkStage};
use crate::motion_tracks::apply_motion_tracks;
use crate::parameter_values::{copy_values, set_value};
use crate::replay::elapsed;
use crate::{
    AnimationError, CompiledCurve, MotionEventFired, MotionPlaybackPosition, MotionSnapshot,
};
use std::collections::BTreeMap;
use zipzi_eval::time::{key_time, Lifetime};
pub(super) const MAX_FIRED_EVENTS: usize = 1_000_000;

use zipzi_core::{
    document::{MotionClip, MotionTrack},
    state::DocumentState,
};
#[derive(Clone)]
struct Activation {
    time: f32,
    motion_id: String,
    fades: (f32, f32),
}

#[derive(Clone)]
struct ParameterInput {
    cursor: bool,
    time: f32,
    parameter_id: String,
    value: Option<f32>,
}

#[derive(Clone)]
struct Playing {
    activation: usize,
    id: String,
    start_time: f32,
    lifetime: Lifetime,
    previous_offset: f32,
    preview_event_count: usize,
    loop_index: u64,
}

#[derive(Clone)]
pub(crate) struct MotionRuntime {
    pub(crate) springs: zipzi_core::skeleton::SkeletalPhysics,
    pub(crate) spring_pose:
        std::collections::HashMap<String, zipzi_core::skeleton::BonePhysicsOffset>,
    pub(crate) spring_clock: f64,
    pub(crate) pose_weights: Vec<f32>,
    motion_parameters: BTreeMap<String, f32>,
    activations: Vec<Activation>,
    parameter_inputs: Vec<ParameterInput>,
    next_parameter_input: usize,
    next_activation: usize,
    playing: Vec<Playing>,
    auto_eye_blink: Option<AutoEyeBlink>,
}
impl MotionRuntime {
    pub(crate) fn canonical_motion_output_bytes(&self, document: &DocumentState) -> usize {
        use zipzi_core::binary_wire::WireWrite;
        // Count duplicate activations first: admission must not scan every key
        // or event once per activation on the Runtime owner thread.
        let mut counts = BTreeMap::new();
        for activation in &self.activations {
            *counts
                .entry(activation.motion_id.as_str())
                .or_insert(0usize) += 1;
        }
        counts.into_iter().fold(0usize, |total, (id, count)| {
            let clip = document.motion(id).expect("scheduled motion");
            // Canonical replay uses 60 Hz steps. Twice that interval also covers
            // f32 grid rounding at the one-million-step seek limit and a loop seam.
            let crossings = if clip.looping {
                ((1.0 / 30.0 / f64::from(clip.duration + 1.0 / clip.fps)).ceil() as usize)
                    .saturating_add(1)
            } else {
                1
            };
            let events = clip.preview_events().fold(0usize, |n, event| {
                n.saturating_add(512)
                    .saturating_add(clip.id.expansion_bytes())
                    .saturating_add(event.id.expansion_bytes())
                    .saturating_add(event.value.expansion_bytes())
            });
            // Unresolved/virtual track diagnostics repeat once per playing clip
            // too; their imported runtime labels may be much larger than UUIDs.
            // Reserve the issue record, code and scope, including empty category
            // or reference strings. Target expansion covers any source labels.
            let diagnostics = clip.tracks.iter().fold(0usize, |n, track| {
                n.saturating_add(1536)
                    .saturating_add(clip.id.expansion_bytes())
                    .saturating_add(track.id.expansion_bytes())
                    .saturating_add(track.target.expansion_bytes())
            });
            total.saturating_add(
                events
                    .saturating_mul(crossings)
                    .saturating_add(diagnostics)
                    .saturating_add(1024)
                    .saturating_mul(count),
            )
        })
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        use crate::seek_cache::{map_bytes, vec_bytes};
        self.springs.heap_bytes()
            + self.spring_pose.capacity()
                * std::mem::size_of::<(String, zipzi_core::skeleton::BonePhysicsOffset)>()
            + self.spring_pose.keys().map(String::capacity).sum::<usize>()
            + vec_bytes(&self.pose_weights)
            + map_bytes(&self.motion_parameters)
            + vec_bytes(&self.activations)
            + self
                .activations
                .iter()
                .map(|v| v.motion_id.capacity())
                .sum::<usize>()
            + vec_bytes(&self.parameter_inputs)
            + self
                .parameter_inputs
                .iter()
                .map(|v| v.parameter_id.capacity())
                .sum::<usize>()
            + vec_bytes(&self.playing)
            + self.playing.iter().map(|v| v.id.capacity()).sum::<usize>()
            + self
                .auto_eye_blink
                .as_ref()
                .map_or(0, AutoEyeBlink::heap_bytes)
    }
    pub(crate) fn new(parameters: BTreeMap<String, f32>) -> Self {
        Self {
            springs: Default::default(),
            spring_pose: Default::default(),
            spring_clock: 0.,
            pose_weights: vec![],
            motion_parameters: parameters,
            activations: Vec::new(),
            parameter_inputs: Vec::new(),
            next_parameter_input: 0,
            next_activation: 0,
            playing: Vec::new(),
            auto_eye_blink: None,
        }
    }
    pub(crate) fn enable_auto_eye_blink(
        &mut self,
        seed: u32,
        timing: zipzi_core::function::AutoEyeBlinkDef,
    ) {
        self.auto_eye_blink = Some(AutoEyeBlink::new(seed, timing));
    }
    pub(crate) fn copy_schedule_from(&mut self, other: &Self) {
        self.activations.clone_from(&other.activations);
        self.parameter_inputs.clone_from(&other.parameter_inputs);
        // Fresh replay candidates inherit the setting. Checkpoints already
        // carry their own blink state for the same preview configuration.
        if self.auto_eye_blink.is_none() {
            self.auto_eye_blink.clone_from(&other.auto_eye_blink);
        }
    }
    pub(crate) fn reset(&mut self, parameters: BTreeMap<String, f32>) {
        self.springs = Default::default();
        self.spring_pose.clear();
        self.spring_clock = 0.;
        self.pose_weights.clear();
        self.motion_parameters = parameters;
        self.next_parameter_input = 0;
        self.next_activation = 0;
        self.playing.clear();
        if let Some(blink) = &mut self.auto_eye_blink {
            blink.reset();
        }
    }
    pub(crate) fn schedule_motion(
        &mut self,
        document: &DocumentState,
        now: f32,
        id: &str,
        time: f32,
        fades: (Option<f32>, Option<f32>),
    ) -> Result<(), AnimationError> {
        if !time.is_finite() || time < 0.0 {
            return Err(AnimationError::InvalidTime);
        }
        if time < now {
            return Err(AnimationError::PastActivation);
        }
        let clip = document
            .motion_source(id)
            .ok_or_else(|| AnimationError::MissingMotion(id.into()))?;
        let index = self.activations.partition_point(|item| item.time <= time);
        self.activations.insert(
            index,
            Activation {
                time,
                motion_id: id.into(),
                fades: zipzi_eval::mixing::fades(fades, (clip.fade_in, clip.fade_out)),
            },
        );
        Ok(())
    }

    /// Schedule an editor input override. The schedule is retained by reset
    /// and replayed by seek, including the Physics input cache history.
    pub(crate) fn schedule_parameter_input(
        &mut self,
        document: &DocumentState,
        now: f32,
        id: &str,
        time: f32,
        value: Option<f32>,
        cursor: bool,
    ) -> Result<(), AnimationError> {
        if !time.is_finite() || time < 0.0 || value.is_some_and(|value| !value.is_finite()) {
            return Err(AnimationError::InvalidTime);
        }
        if time < now {
            return Err(AnimationError::PastActivation);
        }
        let parameter = document
            .parameter(id)
            .ok_or_else(|| AnimationError::Evaluation(format!("missing parameter {id}")))?;
        let index = self
            .parameter_inputs
            .partition_point(|input| input.time <= time);
        self.parameter_inputs.insert(
            index,
            ParameterInput {
                cursor,
                time,
                parameter_id: id.into(),
                value: value.map(|value| value.clamp(parameter.minimum, parameter.maximum)),
            },
        );
        Ok(())
    }

    pub(crate) fn evaluate(
        &mut self,
        document: &DocumentState,
        curves: &BTreeMap<String, CompiledCurve>,
        time: f32,
        apply_skeletal_resets: bool,
        fades_enabled: bool,
        snapshot: &mut MotionSnapshot,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<bool, AnimationError> {
        let mut model_written = false;
        // Bound event expansion before mutating state. Empty-event loops can
        // still sample arbitrarily large deltas in constant time.
        let mut event_bound = 0.0f64;
        for playing in &self.playing {
            let clip = document
                .motion_source(&playing.id)
                .expect("scheduled motion");
            if clip.looping() && playing.preview_event_count != 0 {
                let cycle = f64::from(clip.duration() + 1.0 / clip.fps());
                event_bound += ((f64::from(elapsed(playing.start_time, time)) / cycle).ceil()
                    + 1.0)
                    * playing.preview_event_count as f64;
            }
        }
        if event_bound > MAX_FIRED_EVENTS as f64 {
            return Err(AnimationError::EventLimit);
        }
        while self.next_parameter_input < self.parameter_inputs.len()
            && self.parameter_inputs[self.next_parameter_input].time <= time
        {
            let input = &self.parameter_inputs[self.next_parameter_input];
            let value = input.value.unwrap_or_else(|| {
                document
                    .parameter(&input.parameter_id)
                    .expect("input parameter")
                    .default_value
            });
            if input.cursor {
                if let Some(t) = trace.as_deref_mut() {
                    t.write(
                        zipzi_core::function::SourceKind::Cursor,
                        &format!("interactive/cursor/{}", input.parameter_id),
                        &input.parameter_id,
                        crate::Contribution {
                            before: self.motion_parameters.get(&input.parameter_id).copied(),
                            value: input.value,
                            after: Some(value),
                            ..Default::default()
                        },
                    );
                }
            }
            set_value(&mut self.motion_parameters, &input.parameter_id, value);
            if let Some(blink) = &mut self.auto_eye_blink {
                blink.set_input_override(&input.parameter_id, input.value.is_some());
            }
            self.next_parameter_input += 1;
        }
        copy_values(&mut snapshot.parameters, &self.motion_parameters);
        snapshot.fired_events.clear();
        snapshot.diagnostics.clear();
        snapshot.motion_positions.clear();
        self.pose_weights.clear();
        let previously_playing = self.playing.len();
        while self.next_activation < self.activations.len()
            && self.activations[self.next_activation].time <= time
        {
            for old in &mut self.playing {
                old.lifetime.interrupt(key_time(time), fades_enabled, true);
            }
            let clip = document
                .motion_source(&self.activations[self.next_activation].motion_id)
                .expect("scheduled motion");
            self.playing.push(Playing {
                activation: self.next_activation,
                id: self.activations[self.next_activation].motion_id.clone(),
                start_time: time,
                lifetime: Lifetime::start(
                    key_time(time),
                    clip.duration(),
                    clip.looping(),
                    self.activations[self.next_activation].fades,
                ),
                previous_offset: 0.0,
                preview_event_count: clip.preview_events().count(),
                loop_index: 0,
            });
            self.next_activation += 1;
        }
        let motion_updated = !self.playing.is_empty();
        for (index, playing) in self.playing.iter_mut().enumerate() {
            let clip = document.motion(&playing.id).expect("scheduled motion");
            let cycle = clip.playback_period();
            let position =
                zipzi_eval::time::preview_position(playing.start_time, time, cycle, clip.looping);
            let (completed, cycle_origin, offset) =
                (position.cycle, position.origin, position.local);
            snapshot.motion_positions.push(MotionPlaybackPosition {
                motion_id: clip.id.clone(),
                local_time: offset,
                period: cycle,
                loop_index: playing.loop_index.saturating_add(completed),
                cycle_origin,
            });
            let envelope = playing.lifetime.envelope(
                key_time(time),
                elapsed(playing.start_time, time),
                fades_enabled,
                1.,
            );
            let weight = envelope.contribution();
            self.pose_weights.push(weight);
            if let Some(t) = trace.as_deref_mut() {
                t.pose_activations.push(playing.activation);
            }
            model_written |= apply_motion_tracks(
                document,
                clip,
                offset,
                None,
                None,
                |track| sample_track(track, &curves[&track.id], offset, clip),
                weight,
                |track| envelope.track(track, weight),
                snapshot,
                Some(&mut self.motion_parameters),
                trace.as_deref_mut().map(|t| (t, playing.activation)),
            )?;
            let source = document
                .motion_source(&playing.id)
                .expect("scheduled motion");
            let previous = (index < previously_playing).then_some(playing.previous_offset);
            let interval = zipzi_eval::time::Interval::preview(previous, position, cycle);
            if playing.preview_event_count != 0 {
                for (_, i) in
                    interval.events(source.events(), zipzi_eval::time::EventOrigin::Scheduled)
                {
                    let event = &source.events()[i];
                    snapshot.fired_events.push(MotionEventFired {
                        motion_id: source.id.clone(),
                        event_id: event.id.clone(),
                        value: event.value.clone(),
                    });
                }
            }
            if let Some(skeletal) = source.skeletal.as_ref().filter(|_| apply_skeletal_resets) {
                for (id, track) in &skeletal.timelines.channels().physics_resets {
                    let crossed = interval.resets(&track.keys);
                    if crossed {
                        self.springs.reset_constraint(id);
                        if let Some(t) = trace.as_deref_mut() {
                            t.write(
                                zipzi_core::function::SourceKind::Motion,
                                &playing.id,
                                &track.id,
                                crate::Contribution {
                                    activation: Some(playing.activation),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }
            playing.previous_offset = offset;
            if completed != 0 {
                playing.loop_index = playing.loop_index.saturating_add(completed);
                playing.start_time = cycle_origin;
            }
        }
        self.playing
            .retain(|item| item.lifetime.continues(key_time(time)));
        if let Some(blink) = self.auto_eye_blink.as_mut().filter(|_| !motion_updated) {
            blink.apply(
                document,
                &mut snapshot.parameters,
                time - snapshot.time,
                trace,
            );
        }
        snapshot.active_motions = self.playing.iter().map(|item| item.id.clone()).collect();
        Ok(model_written)
    }
}

fn sample_track(track: &MotionTrack, curve: &CompiledCurve, time: f32, clip: &MotionClip) -> f32 {
    zipzi_eval::motion::sample_track(
        track,
        curve,
        time,
        clip.looping,
        clip.duration,
        clip.fps,
        clip.restricted_beziers,
    )
}
