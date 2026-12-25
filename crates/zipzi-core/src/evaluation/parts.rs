use crate::evaluation::EvaluationModel;
use crate::function::MixMode;

use super::evaluator::EvalContext;
use super::prepared::EvaluationLayout;
use crate::draw_order::sampled_order;
use crate::types::DeltaKeyforms;

pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    state: &mut EvalContext<'_>,
) {
    state.enabled_parts.resize(prepared.parts.len(), false);
    state.frame.part_draw_orders.resize(prepared.parts.len(), 0);
    for (slot, id) in prepared.parts.iter().enumerate() {
        let p = doc.get_part(id).unwrap();
        let mut enabled = p.enabled
            && prepared.part_parents[slot].is_none_or(|parent| state.enabled_parts[parent]);
        let mut order = p.draw_order;
        if let Some(crate::SceneSamples::Part(forms)) = doc
            .scene_samples(id)
            .filter(|_| state.exclusions.includes_shape(id))
        {
            let s = &state.selections[prepared.scene_selections[id]];
            enabled &= s.enabled;
            if s.enabled {
                order = 0.0;
                for k in 0..s.indices.len() {
                    order += forms[s.indices[k]].draw_order * s.weights[k];
                }
            }
        }
        for change in [
            state.scene.get(id),
            state.motion_scene.and_then(|m| m.get(id)),
        ]
        .into_iter()
        .flatten()
        {
            order = MixMode::Additive.apply(order, change.order, 1.);
        }
        let mut bs_list = prepared.deltas(doc, id).peekable();
        if bs_list.peek().is_some() {
            order = sampled_order(order) as f32;
            for (_, rows, slot) in bs_list {
                if let DeltaKeyforms::Part(forms) = rows {
                    for &(kf_idx, eff_w) in state.blend_selections[slot].as_slice() {
                        if kf_idx < forms.len() {
                            order = MixMode::Additive.apply(order, forms[kf_idx].draw_order, eff_w);
                        }
                    }
                }
            }
            order = sampled_order(order.clamp(0.0, 1000.0)) as f32;
        }
        state.enabled_parts[slot] = enabled;
        state.frame.part_draw_orders[slot] = sampled_order(order);
    }
}
