use crate::evaluation::EvaluationModel;
use crate::function::MixMode;

use crate::geometry::validate_positions;
use crate::types::{DeltaKeyforms, Status, Vec2};

use super::evaluator::EvalContext;
use super::prepared::EvaluationLayout;

pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &EvaluationLayout,
    state: &mut EvalContext<'_>,
    rig: Option<&crate::skeleton::PreparedRig>,
) -> Status {
    // Apply Glues across transformed mesh positions (before canvas Y-reversal, matching PurismCore)
    let glue_order = doc.glue_order();
    if !glue_order.is_empty() {
        let mesh_slots = &prepared.meshes;

        for (glue_slot, gid) in glue_order.iter().enumerate() {
            if !prepared.scene.glue_slots.contains_key(gid) {
                continue;
            }
            if let Some(glue) = doc.glue_view(gid) {
                let mut intensity = if let Some((_, forms)) = glue
                    .binding
                    .filter(|(_, forms)| !forms.is_empty() && state.exclusions.includes_shape(gid))
                {
                    let selection = &state.selections[prepared.scene_selections[gid]];
                    selection
                        .indices
                        .iter()
                        .zip(&selection.weights)
                        .map(|(&i, &w)| forms[i].intensity * w)
                        .sum()
                } else {
                    glue.intensity
                };

                for change in [
                    state.scene.get(gid),
                    state.motion_scene.and_then(|m| m.get(gid)),
                ]
                .into_iter()
                .flatten()
                {
                    intensity = MixMode::Additive
                        .apply(intensity, change.intensity, 1.)
                        .clamp(0., 1.);
                }
                let mut bs_list = prepared.deltas(doc, gid).peekable();
                if bs_list.peek().is_some() {
                    for (_, rows, slot) in bs_list {
                        if let DeltaKeyforms::Glue(forms) = rows {
                            for &(kf_idx, eff_w) in state.blend_selections[slot].as_slice() {
                                if kf_idx < forms.len() {
                                    intensity = MixMode::Additive.apply(
                                        intensity,
                                        forms[kf_idx].intensity,
                                        eff_w,
                                    );
                                }
                            }
                        }
                    }
                    intensity = intensity.clamp(0.0, 1.0);
                }

                if intensity <= 0.0 {
                    continue;
                }
                let slot_a = match mesh_slots.get(glue.mesh_a_id.as_str()) {
                    Some(&s) => s,
                    None => continue,
                };
                let slot_b = match mesh_slots.get(glue.mesh_b_id.as_str()) {
                    Some(&s) => s,
                    None => continue,
                };

                if rig.is_some_and(|rig| {
                    let selected = &state.frame.slot_members;
                    !rig.mesh_is_active(slot_a, selected) || !rig.mesh_is_active(slot_b, selected)
                }) {
                    continue;
                }
                for (pair, slots) in glue.pairs.iter().zip(&prepared.glue_vertices[glue_slot]) {
                    if !prepared.scene.pair_slots.contains_key(&pair.id) {
                        continue;
                    }
                    let Some(slots) = slots else { continue };
                    let (idx_a, idx_b) = (slots.a, slots.b);

                    let len_a = state.frame.drawables[slot_a].positions.len();
                    let len_b = state.frame.drawables[slot_b].positions.len();
                    if idx_a >= len_a || idx_b >= len_b {
                        continue;
                    }

                    if slot_a == slot_b {
                        let p0 = state.frame.drawables[slot_a].positions[idx_a];
                        let p1 = state.frame.drawables[slot_a].positions[idx_b];
                        let d = Vec2::new(p1.x - p0.x, p1.y - p0.y);
                        state.frame.drawables[slot_a].positions[idx_a].x +=
                            d.x * (intensity * pair.weight_a);
                        state.frame.drawables[slot_a].positions[idx_a].y +=
                            d.y * (intensity * pair.weight_a);
                        state.frame.drawables[slot_a].positions[idx_b].x -=
                            d.x * (intensity * pair.weight_b);
                        state.frame.drawables[slot_a].positions[idx_b].y -=
                            d.y * (intensity * pair.weight_b);
                    } else {
                        let p0 = state.frame.drawables[slot_a].positions[idx_a];
                        let p1 = state.frame.drawables[slot_b].positions[idx_b];
                        let d = Vec2::new(p1.x - p0.x, p1.y - p0.y);
                        state.frame.drawables[slot_a].positions[idx_a].x +=
                            d.x * (intensity * pair.weight_a);
                        state.frame.drawables[slot_a].positions[idx_a].y +=
                            d.y * (intensity * pair.weight_a);
                        state.frame.drawables[slot_b].positions[idx_b].x -=
                            d.x * (intensity * pair.weight_b);
                        state.frame.drawables[slot_b].positions[idx_b].y -=
                            d.y * (intensity * pair.weight_b);
                    }
                    if let Some(t) = state.vertex_trace.as_deref_mut() {
                        for (mesh, vertex, amount, slot, index) in [
                            (glue.mesh_a_id, pair.vertex_a, pair.weight_a, slot_a, idx_a),
                            (glue.mesh_b_id, pair.vertex_b, pair.weight_b, slot_b, idx_b),
                        ] {
                            if let Some(vertex) = vertex.filter(|_| mesh.as_str() == t.mesh_id) {
                                if let Err(e) = t.glue_step(
                                    gid,
                                    &pair.id,
                                    vertex,
                                    intensity * amount,
                                    state.frame.drawables[slot].positions[index],
                                ) {
                                    return e;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    for d in &state.frame.drawables {
        if d.enabled || state.include_hidden_geometry {
            let s = validate_positions(&d.positions);
            if !s.is_ok() {
                return Status::error(s.code, format!("{}.evaluated_positions", d.id));
            }
        }
    }
    Status::ok()
}
