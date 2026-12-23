use zipzi_core::SceneTrackEvaluation;
pub(crate) mod bones;
pub use bones::{bone_world_at, sample_character_inputs, two_bone_ik_bend_at};
mod appearance;
mod blend_edit;
mod drawing;
pub mod pose_edit;
pub use crate::model_validation::original_authoring::OriginalParentSpace as MeshParentSpace;
pub use blend_edit::resolve_blend_edit_target;
mod evaluator;
pub use bones::{
    sample_bone_base, sample_bone_base_observed, sample_bone_base_with_controls,
    sample_preview_bone_base, sample_template_bones, BoneObserver,
};
mod model;
mod projection;
pub use drawing::DrawingMember;
pub use model::{DeltaRows, EvaluationModel, GlueView, GridAxes, MeshRows, SceneLayout};
pub(crate) use projection::build_scene_projection;
pub(crate) mod function_grid;
mod glue;
mod glue_controls;
mod meshes;
pub(crate) mod table;
mod vertex_trace;
pub use vertex_trace::VertexTrace;
pub(crate) mod parameters;
mod parts;
mod prepared;
mod render;
mod selection;
mod transforms;
mod types;
pub use types::DrawableFrameBounds;

pub use evaluator::{
    evaluate_frame, evaluate_frame_including_hidden, evaluate_observation_frame, mesh_binding_pose,
    warp_binding_pose, EvaluatedRigPose, EvaluationTimings, FrameEvaluator,
};
pub use glue_controls::{
    evaluated_glue_intensity, evaluated_glue_operations, ordinary_glue_intensity, GlueOperation,
};
pub use prepared::PreparedEvaluation;
pub use selection::{evaluate_blend_binding, evaluate_constraint, stored_keyform_slot};
pub use types::{
    parent_origin, parent_positions, Drawable, DrawableFrame, EvaluatedDeformer,
    EvaluatedParameter, OffscreenFrame, PolygonClip, PreviewValues, RenderCommand,
};

/// Native parameter-only edit snapshot, before parent inheritance and Glue.
pub(crate) fn authoring_rotation_pose(
    doc: &impl EvaluationModel,
    id: &str,
    values: &PreviewValues,
) -> crate::RotationPose {
    let t = doc.get_transform(id).unwrap();
    let mut pose = t.rotation().unwrap().pose;
    let values = normalized_authoring_values(doc, values);
    if let Some(b) = doc
        .binding_for_scene(id)
        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
    {
        let mut selection = selection::Selection::default();
        let sel = selection::select(doc, &values, &b.axes, &mut selection);
        let first = b.track.sample(sel.indices[0]).rotation;
        pose = crate::RotationPose {
            origin: crate::PreciseVec2::default(),
            angle: 0.,
            scale: 0.,
            reflect_x: first.reflect_x,
            reflect_y: first.reflect_y,
        };
        // Evaluation accumulates the origins as float32 after parent_origin.
        let mut origin = crate::Vec2::default();
        for (&i, &w) in sel.indices.iter().zip(&sel.weights) {
            let p = b.track.sample(i).rotation;
            origin.x += p.origin.x as f32 * w;
            origin.y += p.origin.y as f32 * w;
            pose.angle += p.angle * w;
            pose.scale += p.scale * w;
        }
        pose.origin = crate::PreciseVec2::new(f64::from(origin.x), f64::from(origin.y));
    }
    let mut blended = false;
    for b in doc.iter_active_blend_bindings_for_target(id) {
        if let crate::DeltaKeyforms::Rotation(forms) = &b.keyforms {
            blended = true;
            let mut origin = crate::Vec2::new(pose.origin.x as f32, pose.origin.y as f32);
            for (i, w) in selection::evaluate_blend_binding(doc, &values, b) {
                if let Some(v) = forms[i].origin {
                    origin.x += v.x * w;
                    origin.y += v.y * w;
                }
                pose.angle += forms[i].angle.unwrap_or(0.) * w;
                pose.scale += forms[i].scale.unwrap_or(0.) * w;
            }
            pose.origin = crate::PreciseVec2::new(f64::from(origin.x), f64::from(origin.y));
        }
    }
    if blended {
        pose.angle = pose.angle.clamp(-3600., 3600.);
        let (minimum, maximum) = doc.get_transform(id).unwrap().rotation_scale_bounds();
        pose.scale = pose.scale.clamp(minimum, maximum);
    }
    pose
}

/// Native Warp lattice at fixed parameter inputs, before parent inheritance.
pub(crate) fn authoring_warp_positions(
    doc: &impl EvaluationModel,
    id: &str,
    values: &PreviewValues,
) -> Result<Vec<crate::Vec2>, crate::Status> {
    let transform = doc.get_transform(id).unwrap();
    let values = normalized_authoring_values(doc, values);
    let mut positions = transform.warp().unwrap().points.clone();
    if let Some(binding) = doc
        .binding_for_scene(id)
        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
    {
        let mut out = selection::Selection::default();
        let sel = selection::select(doc, &values, &binding.axes, &mut out);
        doc.geometry_parent_space(transform.parent_id.as_ref())?;
        selection::blend_positions(sel, |i| binding.track.sample(i).positions, &mut positions)?;
    }
    for binding in doc.iter_active_blend_bindings_for_target(id) {
        if let crate::DeltaKeyforms::Warp(forms) = &binding.keyforms {
            for (i, w) in selection::evaluate_blend_binding(doc, &values, binding) {
                for (p, d) in positions.iter_mut().zip(&forms[i].points) {
                    p.x += d.x * w;
                    p.y += d.y * w;
                }
            }
        }
    }
    Ok(positions)
}

/// Normalize an authoring input for a document parameter using runtime clamp and repeat.
/// Non-finite preview inputs use the parameter's default.
pub fn normalize_authoring_parameter(parameter: &crate::Parameter, value: f32) -> f32 {
    let value = if value.is_finite() {
        value
    } else {
        parameter.default_value
    };
    parameters::normalize(&parameter.into(), value).0
}
/// Complete a parameter pose with document defaults, using frame evaluation's
/// clamping and repeat semantics. Unknown parameters fail before evaluation.
pub fn authoring_parameter_values(
    doc: &impl EvaluationModel,
    requested: &PreviewValues,
) -> Result<PreviewValues, crate::Status> {
    parameters::validate_preview(doc, requested).into_result()?;
    Ok(doc
        .parameter_order()
        .iter()
        .map(|id| {
            let p = doc.control_domain(id).unwrap();
            (
                id.clone(),
                parameters::normalize(p, requested.get(id).copied().unwrap_or(p.default_value)).0,
            )
        })
        .collect())
}
fn normalized_authoring_values(
    doc: &impl EvaluationModel,
    values: &PreviewValues,
) -> PreviewValues {
    values
        .iter()
        .map(|(id, &v)| {
            (
                id.clone(),
                parameters::normalize(doc.control_domain(id).unwrap(), v).0,
            )
        })
        .collect()
}
/// Geometry inspection does not require texture content or renderability.
pub fn authoring_mesh_positions(
    doc: &impl EvaluationModel,
    id: &str,
    values: &PreviewValues,
) -> Result<Vec<crate::Vec2>, crate::Status> {
    let m = doc.get_mesh(id).unwrap();
    let values = authoring_parameter_values(doc, values)?;
    let mut positions = Vec::new();
    if let Some(b) = doc
        .binding_for_mesh(id)
        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
    {
        let mut out = selection::Selection::default();
        let sel = selection::select(doc, &values, &b.axes, &mut out);
        doc.geometry_parent_space(m.parent_id.as_ref())?;
        let columns = doc.mesh_rows(id).unwrap();
        selection::blend_positions(sel, |i| columns.positions(i, m), &mut positions)?;
    } else {
        positions.clone_from(&m.base_positions);
    }
    if let Some(model) = doc.character_calls() {
        use crate::function::{Column, FunctionDef, PropertyKey, SampleValue, CHARACTER_INSTANCE};
        let matches = |a: &crate::function::Application| matches!(a.target.property_key(), Some(PropertyKey::MeshGeometry{ mesh }) if mesh == id);
        if model.function_applications(CHARACTER_INSTANCE).any(matches) {
            let args = values.iter().map(|(k, v)| (k.clone(), *v)).collect();
            let program = model.function_program().unwrap();
            let mut offset = None;
            for (app, sample) in
                model.sample_calls_with_controls(CHARACTER_INSTANCE, &args, None, matches)?
            {
                if !matches!(sample.value, SampleValue::Shape) {
                    continue;
                }
                let (_, port) = program.output_leaf(CHARACTER_INSTANCE, &app.output_id)?;
                if let (Some(FunctionDef::Table(grid)), Some(sel)) =
                    (program.definition(&sample.definition), sample.selection)
                {
                    match &grid.outputs[port] {
                        Column::Positions { values, .. } => {
                            selection::blend_positions(&sel, |i| &values[i], &mut positions)?
                        }
                        Column::VertexOffsets { values } => offset = Some((values, sel)),
                        _ => {
                            return Err(crate::Status::error(
                                "INCOMPATIBLE_FUNCTION_TARGET",
                                &app.id,
                            ))
                        }
                    }
                }
            }
            if let Some((values, sel)) = offset {
                // Inspection can run without a prepared renderer or rig.
                let slots = prepared::index_vertices(m);
                meshes::apply_deform(id, &slots, values, &sel, &mut positions)?;
            }
        }
    }
    for b in doc.iter_active_blend_bindings_for_target(id) {
        if let crate::DeltaKeyforms::Mesh(forms) = &b.keyforms {
            for (i, w) in selection::evaluate_blend_binding(doc, &values, b) {
                for (p, d) in positions.iter_mut().zip(&forms[i].positions) {
                    p.x += d.x * w;
                    p.y += d.y * w;
                }
            }
        }
    }
    Ok(positions)
}
