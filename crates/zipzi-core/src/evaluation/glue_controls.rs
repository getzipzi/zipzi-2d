//! The ordered linear operations used by Glue, for authoring inverses.
use super::{PreviewValues, selection};
use crate::evaluation::EvaluationModel;
use crate::{DeltaKeyforms, Vec2};

#[derive(Clone, Debug)]
pub struct GlueOperation {
    pub mesh_a: String,
    pub vertex_a: u32,
    pub mesh_b: String,
    pub vertex_b: u32,
    pub amount_a: f32,
    pub amount_b: f32,
}

impl GlueOperation {
    pub fn apply(&self, a: Vec2, b: Vec2) -> (Vec2, Vec2) {
        let d = Vec2::new(b.x - a.x, b.y - a.y);
        (
            Vec2::new(a.x + d.x * self.amount_a, a.y + d.y * self.amount_a),
            Vec2::new(b.x - d.x * self.amount_b, b.y - d.y * self.amount_b),
        )
    }
}

/// Evaluate the base or ordinary keyform grid before adding BlendShape deltas.
pub fn ordinary_glue_intensity(
    doc: &impl EvaluationModel,
    values: &PreviewValues,
    glue: &crate::Glue,
) -> f32 {
    let mut intensity = glue.intensity;
    if let Some(b) = glue
        .binding
        .as_ref()
        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
    {
        let mut scratch = selection::Selection::default();
        let sel = selection::select(doc, values, &b.axes, &mut scratch);
        intensity = sel
            .indices
            .iter()
            .zip(&sel.weights)
            .map(|(&i, &w)| b.keyforms[i].intensity * w)
            .sum();
    }
    intensity
}

/// Evaluate strength independently of endpoint visibility or pair completeness.
pub fn evaluated_glue_intensity(
    doc: &impl EvaluationModel,
    values: &PreviewValues,
    glue: &crate::Glue,
) -> f32 {
    let mut intensity = ordinary_glue_intensity(doc, values, glue);
    let mut blends = doc
        .iter_active_blend_bindings_for_target(&glue.id)
        .peekable();
    if blends.peek().is_some() {
        for binding in blends {
            if let DeltaKeyforms::Glue(forms) = &binding.keyforms {
                for (i, weight) in selection::evaluate_blend_binding(doc, values, binding) {
                    intensity += forms[i].intensity * weight;
                }
            }
        }
        intensity = intensity.clamp(0., 1.);
    }
    intensity
}

/// Pass the displayed frame parameters, or None to use base strengths. Disabled scene
/// relationships and inactive Slot endpoints are excluded as in forward evaluation.
/// Pass the displayed frame's Slot members, or None for a parameter-only authoring pose.
pub fn evaluated_glue_operations(
    doc: &crate::state::DocumentState,
    values: Option<&PreviewValues>,
    slot_members: Option<&[Option<usize>]>,
) -> Result<Vec<GlueOperation>, crate::Status> {
    if doc.glue_order().is_empty() {
        return Ok(Vec::new());
    }
    let prepared = doc.prepared_evaluation().map_err(Clone::clone)?;
    let layout = &prepared.layout;
    let setup;
    let selected = match (&prepared.rig, slot_members) {
        (Some(rig), None) => {
            setup = rig.slot_members(None, &[])?;
            &setup
        }
        (_, Some(selected)) => selected,
        (None, None) => &[][..],
    };
    if doc
        .rig()
        .is_some_and(|rig| rig.slots.len() != selected.len())
    {
        return Err(crate::Status::error(
            "INVALID_SLOT_SELECTION",
            "Slot count differs from the evaluated rig",
        ));
    }
    let projection = &layout.scene;
    let mut result = Vec::new();
    for id in doc.glue_order() {
        if !projection.glue_slots.contains_key(id) {
            continue;
        }
        let glue = doc.get_glue(id).unwrap();
        if prepared.rig.as_ref().is_some_and(|rig| {
            [&glue.mesh_a_id, &glue.mesh_b_id]
                .iter()
                .any(|id| !rig.mesh_is_active(layout.meshes[id.as_str()], selected))
        }) {
            continue;
        }
        let intensity = values.map_or(glue.intensity, |v| evaluated_glue_intensity(doc, v, glue));
        if intensity <= 0. {
            continue;
        }
        for pair in &glue.pairs {
            let (Some(a), Some(b)) = (pair.vertex_a, pair.vertex_b) else {
                continue;
            };
            if !projection.pair_slots.contains_key(&pair.id) {
                continue;
            }
            result.push(GlueOperation {
                mesh_a: glue.mesh_a_id.as_str().into(),
                vertex_a: a,
                mesh_b: glue.mesh_b_id.as_str().into(),
                vertex_b: b,
                amount_a: intensity * pair.weight_a,
                amount_b: intensity * pair.weight_b,
            });
        }
    }
    Ok(result)
}
