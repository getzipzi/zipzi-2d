use crate::evaluation::EvaluationModel;

use crate::types::{Appearance, DeltaKeyforms, Status, Vec2};

use super::evaluator::EvalContext;
use super::prepared::PreparedEvaluation;
use super::selection::{blend_appearance, blend_positions, default_selection, inherit_appearance};
use crate::draw_order::sampled_order;

pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &PreparedEvaluation,
    bone_worlds: &[crate::skeleton::BoneWorld],
    channels: Option<&crate::skeleton::RigPoseChannels>,
    state: &mut EvalContext<'_>,
) -> Status {
    let layout = &prepared.layout;
    let asset_slots = &layout.assets;
    for (mesh_index, id) in doc.mesh_order().iter().enumerate() {
        let mesh = doc.get_mesh(id).unwrap();
        state.frame.drawables[mesh_index].renderable = layout.scene.drawing_slots.contains_key(id);
        let (part_slot, parent) = layout.mesh_parents[mesh_index];
        let d = &mut state.frame.drawables[mesh_index];
        d.id.clone_from(id);
        d.runtime_id.clone_from(&mesh.runtime_id);
        d.part_id.clone_from(&mesh.part_id);
        d.raw_blend_mode = mesh.raw_blend_mode;
        d.texture_asset_id.clear();
        d.texture_asset_id.push_str(mesh.texture_asset_id.as_str());
        d.blend_mode = mesh.blend_mode;
        d.texture_repeat = mesh.texture_repeat;
        d.double_sided = mesh.double_sided;
        d.inverted_mask = mesh.inverted_mask;
        d.masks.clone_from(&mesh.masks);
        d.multiply_color[3] = 1.0;
        d.screen_color[3] = 1.0;
        d.positions.clear();
        d.uvs = layout.geometry[mesh_index].uvs.clone();
        d.indices = layout.geometry[mesh_index].indices.clone();
        let slot_order = prepared
            .rig
            .as_ref()
            .and_then(|rig| rig.mesh_slot(mesh_index))
            .map(|slot| state.frame.slot_draw_orders[slot]);
        let mut order = mesh.draw_order.unwrap_or(mesh_index as f32);
        let mut appearance = mesh.appearance;

        let slot = asset_slots.get(mesh.texture_asset_id.as_str()).copied();
        match slot {
            Some(s) => d.texture_slot = s as i32,
            None => d.texture_slot = -1,
        }

        d.visible = mesh.enabled
            && part_slot.is_none_or(|slot| state.enabled_parts[slot])
            && parent
                .transform()
                .is_none_or(|slot| state.transforms[slot].enabled);

        let b = doc
            .binding_for_mesh(id)
            .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()));
        let selection = layout.mesh_selections[mesh_index].map(|slot| &state.selections[slot]);
        if let Some(sel) = selection {
            d.visible &= sel.enabled;
        }
        d.enabled = d.visible;

        let mut trace = state
            .vertex_trace
            .as_deref_mut()
            .filter(|trace| trace.mesh_id == *id);
        if let Some(t) = trace.as_deref_mut() {
            if let Err(error) = t.reset(mesh) {
                return error;
            }
            t.stage("base", &mesh.base_positions);
        }
        if d.visible || state.include_hidden_geometry {
            let sel_ref = selection.unwrap_or(default_selection());
            let blended = blend_positions(
                sel_ref,
                |i| {
                    if let Some(b_ref) = b {
                        &b_ref.keyforms[i].positions
                    } else {
                        &mesh.base_positions
                    }
                },
                &mut d.positions,
            );
            match blended {
                Ok(()) => (),
                Err(e) => return Status::error(e.code, format!("{}: {}", id, e.message)),
            }

            if let Some(t) = trace.as_deref_mut() {
                t.stage("ordinary_keyforms", &d.positions);
                if let Some(b) = b {
                    for axis in &b.axes {
                        if let Some(value) = state
                            .frame
                            .parameters
                            .iter()
                            .find(|p| p.id == axis.parameter_id)
                        {
                            t.parameters.insert(value.id.clone(), value.value);
                        }
                    }
                    for (&index, &weight) in sel_ref.indices.iter().zip(&sel_ref.weights) {
                        if let Err(e) =
                            t.form("ordinary", &b.id, &b.keyforms[index].samples, weight)
                        {
                            return e;
                        }
                    }
                }
            }
            if let Some(b_ref) = b {
                appearance = blend_appearance(sel_ref, |i| b_ref.keyforms[i].appearance);
                if slot_order.is_none() {
                    let mut sum = 0.0f32;
                    for k in 0..sel_ref.indices.len() {
                        sum += b_ref.keyforms[sel_ref.indices[k]]
                            .draw_order
                            .unwrap_or(order)
                            * sel_ref.weights[k];
                    }
                    order = sum;
                }
            }

            let mut bs_list = doc.iter_active_blend_bindings_for_target(id).peekable();
            if bs_list.peek().is_some() {
                order = sampled_order(order) as f32;
                for bs in bs_list {
                    if let DeltaKeyforms::Mesh(ref forms) = bs.keyforms {
                        let selection = state.blend_selections
                            [layout.blend_binding_selections[&bs.id]]
                            .as_slice();
                        for &(kf_idx, eff_w) in selection {
                            if kf_idx < forms.len() {
                                let f = &forms[kf_idx];
                                if let Some(t) = trace.as_deref_mut() {
                                    if let Some(table) = doc.get_blend_key_table(&bs.key_table_id) {
                                        if let Some(value) = state
                                            .frame
                                            .parameters
                                            .iter()
                                            .find(|p| p.id == table.parameter_id)
                                        {
                                            t.parameters.insert(value.id.clone(), value.value);
                                        }
                                    }
                                    if let Err(e) = t.form(
                                        "blend_shape",
                                        &bs.id,
                                        std::slice::from_ref(&f.sample_id),
                                        eff_w,
                                    ) {
                                        return e;
                                    }
                                }
                                for (p, dp) in d.positions.iter_mut().zip(&f.positions) {
                                    p.x += dp.x * eff_w;
                                    p.y += dp.y * eff_w;
                                }
                                if let Some(d_do) = f.draw_order.filter(|_| slot_order.is_none()) {
                                    order += d_do * eff_w;
                                }
                                if let Some(d_op) = f.opacity {
                                    appearance.opacity += d_op * eff_w;
                                }
                                if let Some(d_mul) = f.multiply {
                                    for (channel, delta) in
                                        appearance.multiply.iter_mut().zip(d_mul)
                                    {
                                        *channel += delta * eff_w;
                                    }
                                }
                                if let Some(d_scr) = f.screen {
                                    for (channel, delta) in appearance.screen.iter_mut().zip(d_scr)
                                    {
                                        *channel += delta * eff_w;
                                    }
                                }
                            }
                        }
                    }
                }

                order = sampled_order(order.clamp(0.0, 1000.0)) as f32;
                appearance.opacity = appearance.opacity.clamp(0.0, 1.0);
                for c in 0..3 {
                    appearance.multiply[c] = appearance.multiply[c].clamp(0.0, 1.0);
                    appearance.screen[c] = appearance.screen[c].clamp(0.0, 1.0);
                }
            }

            if let Some(t) = trace.as_deref_mut() {
                t.stage("after_blend_shapes", &d.positions);
            }
            if let Some(rig) = &prepared.rig {
                if let Err(status) = rig.evaluate_mesh_geometry(
                    mesh_index,
                    mesh,
                    bone_worlds,
                    &mut d.positions,
                    channels,
                ) {
                    return status;
                }
            }
            if mesh.skinning.is_none() {
                if let Some(offsets) = channels.and_then(|channels| channels.deforms.get(id)) {
                    if offsets.len() != d.positions.len() * 2 {
                        return Status::error("INVALID_MESH_DEFORM_SIZE", id);
                    }
                    for (point, offset) in d.positions.iter_mut().zip(offsets.chunks_exact(2)) {
                        point.x += offset[0];
                        point.y += offset[1];
                    }
                }
            }
            if let Some(t) = trace.as_deref_mut() {
                t.stage("after_skinning_and_deform", &d.positions);
            }
            if let super::prepared::SpaceParent::Bone(slot) = parent {
                bone_worlds[slot].apply_points(&mut d.positions);
            }
            if let Some(parent) = parent.transform() {
                let parent = &state.transforms[parent];
                inherit_appearance(&mut appearance, &parent.appearance);
                parent.apply(&mut d.positions);
            }
            if let Some(t) = trace {
                t.stage("after_space_parent", &d.positions);
            }
        } else {
            d.positions.resize(mesh.vertex_ids.len(), Vec2::default());
            appearance = Appearance::default();
            order = 0.0;
        }

        d.draw_order = slot_order
            .or_else(|| {
                state
                    .frame
                    .mesh_draw_orders
                    .get(mesh_index)
                    .copied()
                    .flatten()
            })
            .unwrap_or_else(|| sampled_order(order));
        d.opacity = appearance.opacity;
        d.visible &= d.opacity != 0.0;
        for c in 0..3 {
            d.multiply_color[c] = appearance.multiply[c];
            d.screen_color[c] = appearance.screen[c];
        }
    }
    Status::ok()
}
