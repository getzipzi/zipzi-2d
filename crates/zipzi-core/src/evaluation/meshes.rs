mod samples;
use crate::evaluation::EvaluationModel;
use crate::function::MixMode;

use crate::types::{Appearance, DeltaKeyforms, Status, Vec2};

use super::appearance::{self, blend_appearance, inherit_appearance};
use super::evaluator::EvalContext;
use super::prepared::PreparedEvaluation;
use super::selection::{blend_positions, default_selection};
use crate::draw_order::sampled_order;

pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    prepared: &PreparedEvaluation,
    bone_worlds: &[crate::skeleton::BoneWorld],
    channels: Option<&crate::skeleton::RigPoseChannels>,
    slot_appearance: Option<&crate::skeleton::RigPoseChannels>,
    controls: Option<&crate::function::ControlFrame>,
    motion: Option<&std::collections::BTreeMap<String, [f32; 7]>>,
    mut functions: Option<&mut crate::skeleton::RigFunctionTrace>,
    state: &mut EvalContext<'_>,
) -> Status {
    let layout = &prepared.layout;
    let asset_slots = &layout.assets;
    state.frame.local_appearance.clear();
    let samples = match samples::MeshSamples::collect(doc, controls, state) {
        Ok(samples) => samples,
        Err(error) => return error,
    };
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
        let source = prepared
            .rig
            .as_ref()
            .and_then(|r| r.mesh_timeline(mesh_index))
            .unwrap_or(id);
        let index = mesh.sequence_index(
            slot_appearance
                .and_then(|c| c.sequences.get(source))
                .copied(),
        );
        let geometry = &layout.geometry[mesh_index];
        if let Some(i) = index {
            let (slot, uvs) = &geometry.frames[i];
            d.texture_asset_id.push_str(&doc.asset_order()[*slot]);
            d.texture_slot = *slot as i32;
            d.uvs = uvs.clone();
        } else {
            d.texture_asset_id.push_str(mesh.texture_asset_id.as_str());
            d.texture_slot = asset_slots
                .get(mesh.texture_asset_id.as_str())
                .map_or(-1, |s| *s as i32);
            d.uvs = geometry.uvs.clone();
        }
        d.blend_mode = mesh.blend_mode;
        d.texture_repeat = mesh.texture_repeat;
        d.double_sided = mesh.double_sided;
        d.inverted_mask = mesh.inverted_mask;
        d.masks.clone_from(&mesh.masks);
        d.multiply_color[3] = 1.0;
        d.screen_color[3] = 1.0;
        d.dark_color = [0.0; 3];
        d.positions.clear();
        d.indices = layout.geometry[mesh_index].indices.clone();
        let slot_order = prepared
            .rig
            .as_ref()
            .and_then(|rig| rig.mesh_slot(mesh_index))
            .map(|slot| state.frame.slot_draw_orders[slot]);
        let mut order = mesh.draw_order.unwrap_or(mesh_index as f32);
        let mut appearance = mesh.appearance;

        d.visible = mesh.enabled
            && part_slot.is_none_or(|slot| state.enabled_parts[slot])
            && parent
                .transform()
                .is_none_or(|slot| state.transforms[slot].enabled);

        let b = doc
            .mesh_rows(id)
            .filter(|_| state.exclusions.includes_shape(id));
        let coordinates = samples.coordinates.get(id.as_str());
        let selection = layout.mesh_selections[mesh_index]
            .filter(|_| b.is_some())
            .map(|slot| {
                coordinates
                    .and_then(|s| s.as_deref())
                    .unwrap_or(&state.selections[slot])
            });
        if coordinates.is_some_and(Option::is_none) {
            d.visible = false;
        }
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
            let (geometry, geometry_selection) = samples
                .positions
                .get(id.as_str())
                .map_or((None, sel_ref), |(values, sel)| {
                    (Some(values), sel.as_ref())
                });
            let blended = blend_positions(
                geometry_selection,
                |i| {
                    if let Some(values) = geometry {
                        &values[i]
                    } else if let Some(b_ref) = b {
                        b_ref.positions(i, mesh)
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
                    b.axes.visit_parameters(|parameter_id| {
                        if let Some(value) =
                            state.frame.parameters.iter().find(|p| p.id == parameter_id)
                        {
                            t.parameters.insert(value.id.clone(), value.value);
                        }
                    });
                    for (&index, &weight) in sel_ref.indices.iter().zip(&sel_ref.weights) {
                        if let Err(e) = t.form("ordinary", b.id, &b.samples(index), weight) {
                            return e;
                        }
                    }
                }
            }
            if let Some(b_ref) = b {
                appearance = blend_appearance(sel_ref, |i| b_ref.appearance(i, mesh));
                if slot_order.is_none() {
                    let mut sum = 0.0f32;
                    for k in 0..sel_ref.indices.len() {
                        sum +=
                            b_ref.order(sel_ref.indices[k]).unwrap_or(order) * sel_ref.weights[k];
                    }
                    order = sum;
                }
            }

            if let Some(values) = samples.absolute.get(id.as_str()) {
                for (ch, value) in crate::document::MeshAppearanceChannel::ALL
                    .into_iter()
                    .zip(values)
                {
                    if let Some(v) = value {
                        ch.set(&mut appearance, *v);
                    }
                }
            }
            if slot_order.is_none() {
                if let Some((values, sel)) = samples.orders.get(id.as_str()) {
                    let base = mesh.draw_order.unwrap_or(mesh_index as f32);
                    order = sel
                        .indices
                        .iter()
                        .zip(&sel.weights)
                        .map(|(&i, w)| values[i].unwrap_or(base) * w)
                        .sum();
                }
            }
            if let Some(deform) = samples.deforms.get(id.as_str()) {
                if let Err(error) = deform.apply(
                    mesh,
                    &layout.geometry[mesh_index],
                    &mut d.positions,
                    trace.as_deref_mut(),
                ) {
                    return error;
                }
            }
            if let Some(t) = functions.as_deref_mut() {
                let channels = crate::document::MeshAppearanceChannel::ALL.map(|ch| {
                    let i = ch as usize;
                    let from_group = sel_ref.enabled
                        && !sel_ref.indices.is_empty()
                        && b.is_some_and(|r| r.columns.components[i].is_some());
                    let from_private = samples
                        .absolute
                        .get(id.as_str())
                        .is_some_and(|v| v[i].is_some());
                    (from_group || from_private).then(|| ch.get(appearance))
                });
                if channels.iter().any(Option::is_some) {
                    t.mesh_scalars.insert(id.clone(), channels);
                }
            }
            let character_offsets = samples.offsets.get(id.as_str());
            let motion_offsets = motion.and_then(|m| m.get(id));
            if character_offsets.is_some() || motion_offsets.is_some() {
                let stages = match appearance::mesh_offsets(
                    id,
                    appearance,
                    character_offsets,
                    motion_offsets,
                ) {
                    Ok(stages) => stages,
                    Err(status) => return status,
                };
                appearance = stages.motion;
                state.frame.local_appearance.insert(id.clone(), stages);
            }
            let mut bs_list = layout.deltas(doc, id).peekable();
            if bs_list.peek().is_some() {
                order = sampled_order(order) as f32;
                for (binding_id, rows, slot) in bs_list {
                    if let DeltaKeyforms::Mesh(forms) = rows {
                        if let Some(t) = trace.as_deref_mut() {
                            let input = &layout.blend_selections[slot];
                            for index in std::iter::once(input.parameter)
                                .chain(input.constraints.iter().map(|(index, _)| *index))
                            {
                                let p = &state.frame.parameters[index];
                                t.parameters.insert(p.id.clone(), p.value);
                            }
                        }
                        let selection = state.blend_selections[slot].as_slice();
                        for &(kf_idx, eff_w) in selection {
                            let Some(f) = forms.get(kf_idx) else { continue };
                            if let Some(t) = trace.as_deref_mut() {
                                if let Err(e) = t.form(
                                    "blend_shape",
                                    binding_id,
                                    std::slice::from_ref(&f.sample_id),
                                    eff_w,
                                ) {
                                    return e;
                                }
                            }
                            for (p, dp) in d.positions.iter_mut().zip(&f.positions) {
                                p.x = MixMode::Additive.apply(p.x, dp.x, eff_w);
                                p.y = MixMode::Additive.apply(p.y, dp.y, eff_w);
                            }
                            if let Some(d_do) = f.draw_order.filter(|_| slot_order.is_none()) {
                                order = MixMode::Additive.apply(order, d_do, eff_w);
                            }
                            appearance::add_delta(
                                &mut appearance,
                                f.opacity,
                                f.multiply,
                                f.screen,
                                eff_w,
                            );
                        }
                    }
                }

                order = sampled_order(order.clamp(0.0, 1000.0)) as f32;
                appearance::clamp_blend(&mut appearance);
            }

            if let Some(t) = trace.as_deref_mut() {
                t.stage("after_blend_shapes", &d.positions);
            }
            match crate::skeleton::RigidMeshGeometry::resolve(mesh, source, index, channels) {
                Ok(frame) => frame.apply(mesh, &mut d.positions),
                Err(status) => return status,
            }
            if let Some(rig) = &prepared.rig {
                if let Err(status) =
                    rig.skin_mesh(mesh_index, mesh, bone_worlds, &mut d.positions, channels)
                {
                    return status;
                }
            }
            if mesh.skinning.is_none() {
                if let Some(offsets) = channels.and_then(|channels| channels.deforms.get(id)) {
                    if offsets.len() != d.positions.len() * 2 {
                        return Status::error("INVALID_MESH_DEFORM_SIZE", id);
                    }
                    for (point, offset) in d.positions.iter_mut().zip(offsets.chunks_exact(2)) {
                        point.x = MixMode::Additive.apply(point.x, offset[0], 1.);
                        point.y = MixMode::Additive.apply(point.y, offset[1], 1.);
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

pub(super) fn apply_deform(
    mesh_id: &str,
    vertices: &std::collections::HashMap<crate::VertexId, usize>,
    rows: &[std::sync::Arc<Vec<crate::skeleton::MeshVertexOffset>>],
    sel: &super::selection::Selection,
    positions: &mut [Vec2],
) -> Result<(), Status> {
    for (&index, &w) in sel.indices.iter().zip(&sel.weights) {
        for o in rows[index].iter() {
            let slot = vertices
                .get(&o.vertex_id)
                .ok_or_else(|| Status::error("MISSING_VERTEX", mesh_id))?;
            let p = &mut positions[*slot];
            p.x = MixMode::Additive.apply(p.x, o.offset.x, w);
            p.y = MixMode::Additive.apply(p.y, o.offset.y, w);
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err(Status::error("INVALID_DEFORM_OFFSET", mesh_id));
            }
        }
    }
    Ok(())
}
