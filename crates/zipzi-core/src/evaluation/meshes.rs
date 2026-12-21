use crate::evaluation::EvaluationModel;
use crate::function::MixMode;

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
    slot_appearance: Option<&crate::skeleton::RigPoseChannels>,
    controls: Option<&crate::function::ControlFrame>,
    motion: Option<&std::collections::BTreeMap<String, [f32; 7]>>,
    mut functions: Option<&mut crate::skeleton::RigFunctionTrace>,
    state: &mut EvalContext<'_>,
) -> Status {
    let layout = &prepared.layout;
    let asset_slots = &layout.assets;
    // Identical grids normally share a selector. A call can change coordinates
    // for just one mesh, so keep overrides outside the interned selection.
    state.frame.local_appearance.clear();
    let mut deforms = std::collections::HashMap::new();
    let mut offsets = std::collections::HashMap::<&str, [Option<f32>; 7]>::new();
    let mut coordinates = std::collections::HashMap::new();
    let mut absolute = std::collections::HashMap::<&str, [Option<f32>; 7]>::new();
    let mut positions = std::collections::HashMap::new();
    let mut orders = std::collections::HashMap::new();
    if let Some(model) = doc.character_calls() {
        use crate::function::{SampleValue, Target, CHARACTER_INSTANCE};
        let is_mesh = |a: &crate::function::Application| {
            if !state.exclusions.includes(a) {
                return false;
            }
            matches!(a.target, Target::MeshDomain { .. })
                || a.target.mesh_absolute().is_some()
                || a.mesh_appearance().is_some()
                || a.mesh_deform().is_some()
        };
        if model.function_applications(CHARACTER_INSTANCE).any(is_mesh) {
            let args = state
                .frame
                .parameters
                .iter()
                .map(|v| (v.id.clone(), v.value))
                .collect();
            let samples = match model.sample_calls_with_controls(
                CHARACTER_INSTANCE,
                &args,
                controls,
                is_mesh,
            ) {
                Ok(s) => s,
                Err(e) => return e,
            };
            for (a, sample) in samples {
                use crate::function::{Column, FunctionDef, PropertyKey as K};
                if let Some(key) = a.target.mesh_absolute() {
                    if sample.value == SampleValue::Inactive {
                        continue;
                    }
                    if let K::MeshAppearance { mesh, channel } = key {
                        absolute.entry(mesh).or_default()[*channel as usize] = sample.scalar();
                        continue;
                    }
                    let Some(sel) = sample.selection else {
                        continue;
                    };
                    let program = model.function_program().unwrap();
                    let (_, _, port) = match program.output_source(CHARACTER_INSTANCE, &a.output_id)
                    {
                        Ok(route) => route,
                        Err(e) => return e,
                    };
                    let Some(FunctionDef::Table(t)) = program.definition(&sample.definition) else {
                        unreachable!()
                    };
                    match (key, &t.outputs[port]) {
                        (K::MeshGeometry { mesh }, Column::Positions { values, .. }) => {
                            positions.insert(mesh, (values, sel));
                        }
                        (K::MeshOrder { mesh }, Column::OptionalOrder { values }) => {
                            orders.insert(mesh, (values, sel));
                        }
                        _ => unreachable!(),
                    }
                    continue;
                }
                if let (Some((mesh, channel)), Some(value)) = (a.mesh_appearance(), sample.scalar())
                {
                    offsets.entry(mesh).or_default()[channel as usize] = Some(value);
                }
                if let (Some(mesh), SampleValue::Shape) = (a.mesh_deform(), &sample.value) {
                    let program = model.function_program().unwrap();
                    let (_, _, port) = match program.output_source(CHARACTER_INSTANCE, &a.output_id)
                    {
                        Ok(route) => route,
                        Err(e) => return e,
                    };
                    if let (Some(FunctionDef::Table(grid)), Some(sel)) =
                        (program.definition(&sample.definition), sample.selection)
                    {
                        deforms.insert(mesh, (&a.id, grid, port, sel));
                    }
                    continue;
                }
                if let (Target::MeshDomain { mesh_id }, SampleValue::Shape) =
                    (&a.target, sample.value)
                {
                    coordinates.insert(mesh_id, sample.selection);
                }
            }
        }
    }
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
        let selection = layout.mesh_selections[mesh_index]
            .filter(|_| b.is_some())
            .map(|slot| {
                coordinates
                    .get(id)
                    .and_then(|s| s.as_deref())
                    .unwrap_or(&state.selections[slot])
            });
        if coordinates.get(id).is_some_and(Option::is_none) {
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
            let (geometry, geometry_selection) =
                positions.get(id).map_or((None, sel_ref), |(values, sel)| {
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

            if let Some(values) = absolute.get(id.as_str()) {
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
                if let Some((values, sel)) = orders.get(id) {
                    let base = mesh.draw_order.unwrap_or(mesh_index as f32);
                    order = sel
                        .indices
                        .iter()
                        .zip(&sel.weights)
                        .map(|(&i, w)| values[i].unwrap_or(base) * w)
                        .sum();
                }
            }
            if let Some((application, grid, port, sel)) = deforms.get(id.as_str()) {
                if sel.enabled {
                    if let Err(e) =
                        apply_deform(mesh, grid.offsets(port).unwrap(), sel, &mut d.positions)
                    {
                        return e;
                    }
                    for (&index, &w) in sel.indices.iter().zip(&sel.weights) {
                        if let Some(t) = trace.as_deref_mut() {
                            let samples = crate::function::GridLayout::new(&grid.axes)
                                .coordinates_at(index)
                                .map(|(_, s)| s.id.clone())
                                .collect::<Vec<_>>();
                            if let Err(e) = t.form("parameter_deform", application, &samples, w) {
                                return e;
                            }
                        }
                    }
                    if let Some(t) = trace.as_deref_mut() {
                        t.stage("parameter_deform", &d.positions);
                    }
                }
            }
            if let Some(t) = functions.as_deref_mut() {
                let channels = crate::document::MeshAppearanceChannel::ALL.map(|ch| {
                    let i = ch as usize;
                    let from_group = sel_ref.enabled
                        && !sel_ref.indices.is_empty()
                        && b.is_some_and(|r| r.columns.components[i].is_some());
                    let from_private = absolute.get(id.as_str()).is_some_and(|v| v[i].is_some());
                    (from_group || from_private).then(|| ch.get(appearance))
                });
                if channels.iter().any(Option::is_some) {
                    t.mesh_scalars.insert(id.clone(), channels);
                }
            }
            let character_offsets = offsets.get(id.as_str());
            let values = character_offsets.map(|a| a.map(Option::unwrap_or_default));
            let inputs = [values.as_ref(), motion.and_then(|m| m.get(id))];
            if inputs.iter().any(Option::is_some) {
                use crate::document::MeshAppearanceChannel as C;
                let mut stages = [appearance; 3];
                for (i, input) in inputs.into_iter().enumerate() {
                    if let Some(values) = input {
                        for channel in C::ALL {
                            let delta = values[channel as usize];
                            if delta != 0. {
                                let value =
                                    MixMode::Additive.apply(channel.get(appearance), delta, 1.);
                                if !value.is_finite() {
                                    return Status::error("INVALID_MESH_OFFSET", id);
                                }
                                channel.set(
                                    &mut appearance,
                                    if channel == C::Opacity {
                                        value.max(0.)
                                    } else {
                                        value.clamp(0., 1.)
                                    },
                                );
                            }
                        }
                    }
                    stages[i + 1] = appearance;
                }
                state.frame.local_appearance.insert(
                    id.clone(),
                    zipzi_contract::evaluation::LocalMeshAppearance {
                        ordinary: stages[0],
                        character: stages[1],
                        motion: stages[2],
                        offsets: character_offsets.copied().unwrap_or_default(),
                    },
                );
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
                            if kf_idx < forms.len() {
                                let f = &forms[kf_idx];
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
                                if let Some(d_op) = f.opacity {
                                    appearance.opacity =
                                        MixMode::Additive.apply(appearance.opacity, d_op, eff_w);
                                }
                                if let Some(d_mul) = f.multiply {
                                    for (channel, delta) in
                                        appearance.multiply.iter_mut().zip(d_mul)
                                    {
                                        *channel = MixMode::Additive.apply(*channel, delta, eff_w);
                                    }
                                }
                                if let Some(d_scr) = f.screen {
                                    for (channel, delta) in appearance.screen.iter_mut().zip(d_scr)
                                    {
                                        *channel = MixMode::Additive.apply(*channel, delta, eff_w);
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

        let authored = slot_order.or_else(|| {
            state
                .frame
                .mesh_draw_orders
                .get(mesh_index)
                .copied()
                .flatten()
        });
        d.draw_order =
            zipzi_eval::model::DrawPriority::mesh(authored, sampled_order(order)).resolve(None);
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
    mesh: &crate::Mesh,
    rows: &[std::sync::Arc<Vec<crate::skeleton::MeshVertexOffset>>],
    sel: &super::selection::Selection,
    positions: &mut [Vec2],
) -> Result<(), Status> {
    let vertices = mesh
        .vertex_ids
        .iter()
        .copied()
        .enumerate()
        .map(|(i, v)| (v, i))
        .collect::<std::collections::HashMap<_, _>>();
    for (&index, &w) in sel.indices.iter().zip(&sel.weights) {
        for o in rows[index].iter() {
            let slot = vertices
                .get(&o.vertex_id)
                .ok_or_else(|| Status::error("MISSING_VERTEX", &mesh.id))?;
            let p = &mut positions[*slot];
            p.x = MixMode::Additive.apply(p.x, o.offset.x, w);
            p.y = MixMode::Additive.apply(p.y, o.offset.y, w);
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err(Status::error("INVALID_DEFORM_OFFSET", &mesh.id));
            }
        }
    }
    Ok(())
}
