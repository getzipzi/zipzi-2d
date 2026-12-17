//! Expression stage: owns playback cursors, but no document, clock or frame.
use crate::AnimationError;
use std::collections::BTreeMap;
use zipzi_core::{
    document::{ExpressionBlend, ExpressionTarget},
    state::DocumentState,
};
/// How an expression enters the runtime queue. Immediate cuts are useful for
/// paused inspection; subsequent faded activations still use authored fades.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExpressionTransition {
    /// Blend using the expression's authored fade-in and fade-out durations.
    #[default]
    Fade,
    /// Replace the current queue at full weight on the activation frame.
    Immediate,
}

#[derive(Debug, Clone, PartialEq)]
struct Activation {
    time: f32,
    expression_id: String,
    transition: ExpressionTransition,
}

#[derive(Debug, Clone)]
struct PlayingExpression {
    activation: usize,
    id: String,
    transition: ExpressionTransition,
    fade_in_start: Option<f32>,
    fade_out_triggered: bool,
    end_time: Option<f32>,
}

#[derive(Debug, Clone, Copy)]
struct Components {
    additive: f32,
    multiply: f32,
    overwrite: f32,
}

#[derive(Clone, Default)]
pub(crate) struct ExpressionRuntime {
    activations: Vec<Activation>,
    has_links: bool,
    next_activation: usize,
    playing: Vec<PlayingExpression>,
    projection_source: Option<zipzi_core::state::ContentId>,
    projections: BTreeMap<String, std::sync::Arc<zipzi_core::state::ExpressionProjection>>,
}
impl ExpressionRuntime {
    pub(crate) fn has_links(&self) -> bool {
        self.has_links
    }

    pub(crate) fn first_schedule_difference(&self, other: &Self) -> Option<f32> {
        let common = self
            .activations
            .iter()
            .zip(&other.activations)
            .take_while(|(a, b)| a == b)
            .count();
        self.activations
            .get(common)
            .into_iter()
            .chain(other.activations.get(common))
            .map(|activation| activation.time)
            .min_by(f32::total_cmp)
    }

    /// Only valid when the applied prefix is unchanged at this runtime's time.
    pub(crate) fn copy_schedule_from(&mut self, other: &Self) {
        self.activations.clone_from(&other.activations);
        self.has_links = other.has_links;
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        use crate::seek_cache::vec_bytes;
        vec_bytes(&self.activations)
            + self
                .activations
                .iter()
                .map(|v| v.expression_id.capacity())
                .sum::<usize>()
            + self
                .projections
                .iter()
                .map(|(id, p)| id.capacity() + p.estimated_bytes())
                .sum::<usize>()
            + vec_bytes(&self.playing)
            + self.playing.iter().map(|v| v.id.capacity()).sum::<usize>()
    }
    /// Schedule a start at a nonnegative preview time. Ties retain call order.
    pub(crate) fn schedule(
        &mut self,
        document: &DocumentState,
        now: f32,
        id: &str,
        time: f32,
    ) -> Result<(), AnimationError> {
        self.schedule_with_transition(document, now, id, time, ExpressionTransition::Fade)
    }

    pub(crate) fn schedule_with_transition(
        &mut self,
        document: &DocumentState,
        now: f32,
        id: &str,
        time: f32,
        transition: ExpressionTransition,
    ) -> Result<(), AnimationError> {
        if !time.is_finite() || time < 0.0 {
            return Err(AnimationError::InvalidTime);
        }
        if time < now {
            return Err(AnimationError::PastActivation);
        }
        let _expression = document
            .expression(id)
            .ok_or_else(|| AnimationError::MissingExpression(id.into()))?;
        let insertion = self.activations.partition_point(|item| item.time <= time);
        self.has_links |= document.expression_calls(id).next().is_some();
        self.activations.insert(
            insertion,
            Activation {
                time,
                expression_id: id.into(),
                transition,
            },
        );
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.next_activation = 0;
        self.playing.clear();
    }
    pub(crate) fn active_ids(&self) -> Vec<String> {
        self.playing.iter().map(|entry| entry.id.clone()).collect()
    }
    pub(crate) fn evaluate(
        &mut self,
        document: &DocumentState,
        time: f32,
        values: &mut BTreeMap<String, f32>,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        while self.next_activation < self.activations.len()
            && self.activations[self.next_activation].time <= time
        {
            let transition = self.activations[self.next_activation].transition;
            if transition == ExpressionTransition::Immediate {
                self.playing.clear();
            } else {
                for item in &mut self.playing {
                    item.fade_out_triggered = true;
                }
            }
            self.playing.push(PlayingExpression {
                activation: self.next_activation,
                id: self.activations[self.next_activation].expression_id.clone(),
                transition,
                fade_in_start: None,
                fade_out_triggered: false,
                end_time: None,
            });
            self.next_activation += 1;
        }
        self.update_expressions(document, time, values, trace)
    }
    fn update_expressions(
        &mut self,
        document: &DocumentState,
        time: f32,
        values: &mut BTreeMap<String, f32>,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        if self.projection_source != Some(document.content_id()) {
            self.projections.clear();
            self.projection_source = Some(document.content_id());
        }
        for playing in &self.playing {
            let stale = !self.projections.contains_key(&playing.id);
            if stale {
                self.projections.insert(
                    playing.id.clone(),
                    std::sync::Arc::new(
                        document
                            .expression_projection(&playing.id)
                            .map_err(|e| AnimationError::Evaluation(e.message))?,
                    ),
                );
            }
        }
        let mut components = BTreeMap::<String, Components>::new();
        let mut expression_weight = 0.0_f32;
        let mut latest_fade = 0.0_f32;
        for (index, playing) in self.playing.iter_mut().enumerate() {
            let expression = document
                .expression(&playing.id)
                .expect("scheduled expression exists");
            let start = *playing.fade_in_start.get_or_insert(time);
            let fade_in = expression.fade_in.unwrap_or(1.0);
            let fade_out = expression.fade_out.unwrap_or(1.0);
            let in_weight =
                if playing.transition == ExpressionTransition::Immediate || fade_in == 0.0 {
                    1.0
                } else {
                    ease((time - start) / fade_in)
                };
            let out_weight = match playing.end_time {
                Some(end) if fade_out != 0.0 => ease((end - time) / fade_out),
                _ => 1.0,
            };
            let weight = in_weight * out_weight;
            expression_weight += in_weight;
            latest_fade = weight;
            let projection = &self.projections[&playing.id];
            let elapsed = time - self.activations[playing.activation].time;
            // The manager writes values only after the entire queue, so every
            // activation sees the same pre-expression parameter snapshot.
            let linked = projection
                .sample_links(elapsed, values)
                .map_err(|e| AnimationError::Evaluation(e.message))?;
            let entries = &projection.entries;
            for entry in entries {
                if let ExpressionTarget::Resolved { parameter_id } = &entry.target {
                    components
                        .entry(parameter_id.clone())
                        .or_insert_with(|| Components {
                            additive: 0.0,
                            multiply: 1.0,
                            overwrite: *values
                                .get(parameter_id)
                                .expect("resolved parameter exists"),
                        });
                }
            }
            for (id, slot) in &mut components {
                let current = *values.get(id).expect("resolved parameter exists");
                // Framework's manager finds the first matching entry.
                let entry = entries.iter().find(|entry| {
                    matches!(&entry.target, ExpressionTarget::Resolved { parameter_id } if parameter_id == id)
                });
                let entry = entry.filter(|e| {
                    linked
                        .get(&e.id)
                        .is_none_or(|sample| sample.scalar().is_some())
                });
                let value = entry.map_or(0., |e| {
                    linked
                        .get(&e.id)
                        .and_then(|sample| sample.scalar())
                        .unwrap_or_else(|| projection.contribution(e, elapsed))
                });
                if let (Some(t), Some(e)) = (trace.as_deref_mut(), entry) {
                    t.write(
                        zipzi_core::function::SourceKind::Expression,
                        &playing.id,
                        &e.id,
                        crate::Contribution {
                            activation: Some(playing.activation),
                            elapsed: Some(elapsed),
                            before: Some(current),
                            value: Some(value),
                            weight: Some(weight),
                            ..Default::default()
                        },
                    );
                }
                let desired = entry.map_or(
                    Components {
                        additive: 0.0,
                        multiply: 1.0,
                        overwrite: current,
                    },
                    |entry| match entry.blend.unwrap_or(ExpressionBlend::Add) {
                        ExpressionBlend::Add => Components {
                            additive: value,
                            multiply: 1.0,
                            overwrite: current,
                        },
                        ExpressionBlend::Multiply => Components {
                            additive: 0.0,
                            multiply: value,
                            overwrite: current,
                        },
                        ExpressionBlend::Overwrite => Components {
                            additive: 0.0,
                            multiply: 1.0,
                            overwrite: value,
                        },
                    },
                );
                if index == 0 {
                    *slot = desired;
                } else {
                    slot.additive = lerp(slot.additive, desired.additive, weight);
                    slot.multiply = lerp(slot.multiply, desired.multiply, weight);
                    // The Framework refreshes its local OverwriteValue from
                    // the model at each queue entry, so an earlier overwrite
                    // does not carry into a later expression's fade.
                    slot.overwrite = lerp(current, desired.overwrite, weight);
                }
            }
            if playing.fade_out_triggered && playing.end_time.is_none() {
                playing.end_time = Some(time + fade_out);
            }
        }
        if self.playing.len() > 1 && latest_fade >= 1.0 {
            let latest = self.playing.pop().expect("nonempty queue");
            self.playing.clear();
            self.playing.push(latest);
        }
        let expression_weight = expression_weight.min(1.0);
        for (id, slot) in components {
            let base = *values.get(&id).expect("resolved parameter exists");
            let desired = (slot.overwrite + slot.additive) * slot.multiply;
            let parameter = document.parameter(&id).expect("resolved parameter exists");
            let after=
                // CubismModel::SetParameterValue clamps the target before
                // applying the manager's fade weight to the current value.
                lerp(
                    base,
                    desired.clamp(parameter.minimum, parameter.maximum),
                    expression_weight,
                );
            if let Some(t) = trace.as_deref_mut() {
                t.expression_result(&id, after, expression_weight);
            }
            values.insert(id, after);
        }
        Ok(())
    }
}

fn ease(value: f32) -> f32 {
    if value <= 0.0 {
        0.0
    } else if value >= 1.0 {
        1.0
    } else {
        0.5 - 0.5 * (value * std::f32::consts::PI).cos()
    }
}

fn lerp(from: f32, to: f32, weight: f32) -> f32 {
    from * (1.0 - weight) + to * weight
}
