//! Expression stage: owns playback cursors, but no document, clock or frame.
use crate::AnimationError;
use std::collections::BTreeMap;
use zipzi_core::{
    document::{ExpressionBlend, ExpressionTarget},
    state::DocumentState,
};
pub use zipzi_eval::executor::ExpressionTransition;
use zipzi_eval::{
    executor::{Expression, Expressions},
    parameters::Components,
};
#[derive(Clone, Default)]
pub(crate) struct ExpressionRuntime {
    queue: Expressions,
    has_links: bool,
    projections: zipzi_eval::executor::Bindings<zipzi_core::state::ExpressionProjection>,
}
impl ExpressionRuntime {
    pub(crate) fn empty_schedule(&self) -> Self {
        Self {
            projections: self.projections.clone(),
            ..Self::default()
        }
    }
    pub(crate) fn has_links(&self) -> bool {
        self.has_links
    }

    pub(crate) fn first_schedule_difference(&self, other: &Self) -> Option<f32> {
        self.queue.first_difference(&other.queue)
    }

    /// Only valid when the applied prefix is unchanged at this runtime's time.
    pub(crate) fn copy_schedule_from(&mut self, other: &Self) {
        self.queue.copy_schedule_from(&other.queue);
        self.has_links = other.has_links;
        self.projections.clone_from(&other.projections);
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        self.queue.heap_bytes() + self.projections.estimated_bytes(|p| p.estimated_bytes())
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
        let expression = document
            .expression(id)
            .ok_or_else(|| AnimationError::MissingExpression(id.into()))?;
        let slot = self.projections.bind(id, || {
            document
                .expression_projection(id)
                .map_err(|e| AnimationError::Evaluation(e.message))
        })?;
        self.has_links |= document.expression_calls(id).next().is_some();
        self.queue.schedule(Expression {
            slot,
            id: id.into(),
            time,
            transition,
            fade_in: expression.fade_in.unwrap_or(1.),
            fade_out: expression.fade_out.unwrap_or(1.),
        });
        Ok(())
    }

    pub(crate) fn reset(&mut self) {
        self.queue.reset();
    }
    pub(crate) fn active_ids(&self) -> Vec<String> {
        self.queue.active_ids()
    }
    pub(crate) fn evaluate(
        &mut self,
        document: &DocumentState,
        time: f32,
        values: &mut BTreeMap<String, f32>,
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<(), AnimationError> {
        let mut components = BTreeMap::<String, Components>::new();
        let expression_weight=self.queue.evaluate(time,|index,owner,playing|{
            let projection=self.projections.block(playing.slot);
            let elapsed=playing.elapsed;
            let weight=playing.weight;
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
                        .or_insert_with(|| Components::new(values[parameter_id]));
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
                        owner,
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
                slot.merge(
                    index,
                    current,
                    entry.map(|e| e.blend.unwrap_or(ExpressionBlend::Add)),
                    value,
                    weight,
                );
            }
            Ok::<_,AnimationError>(())
        })?;
        for (id, slot) in components {
            let base = *values.get(&id).expect("resolved parameter exists");
            let parameter = document.parameter(&id).expect("resolved parameter exists");
            let after = slot.apply(parameter, base, expression_weight);
            if let Some(t) = trace.as_deref_mut() {
                t.expression_result(&id, after, expression_weight);
            }
            values.insert(id, after);
        }
        Ok(())
    }
}
