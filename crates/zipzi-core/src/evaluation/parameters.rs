use crate::evaluation::EvaluationModel;

use crate::types::Status;

use super::evaluator::EvalContext;
use super::types::{Drawable, EvaluatedParameter};

pub(super) fn evaluate(
    doc: &impl EvaluationModel,
    preview: &super::types::PreviewValues,
    state: &mut EvalContext<'_>,
) -> Status {
    state.frame.source_revision = doc.evaluation_revision();
    state
        .frame
        .parameters
        .resize_with(doc.parameter_order().len(), EvaluatedParameter::default);
    state.frame.offscreens.clear();

    state
        .frame
        .drawables
        .resize_with(doc.mesh_order().len(), Drawable::default);

    for (parameter_slot, id) in doc.parameter_order().iter().enumerate() {
        let p = doc.control_domain(id).unwrap();
        let requested = preview.get(id).copied().unwrap_or(p.default_value);
        if !requested.is_finite() {
            return Status::error("NON_FINITE", format!("{}.preview_value", id));
        }
        let range_length = p.maximum - p.minimum;
        if !range_length.is_finite() || range_length <= 0.0 {
            return Status::error(
                "INVALID_PARAMETER_RANGE",
                format!("{}: range length must be positive", id),
            );
        }
        let (v, clamped) = normalize(p, requested);
        let sample = &mut state.frame.parameters[parameter_slot];
        sample.id.clone_from(id);
        sample.requested = requested;
        sample.value = v;
        sample.clamped = clamped;
    }
    Status::ok()
}

pub(super) fn validate_preview(
    doc: &impl EvaluationModel,
    preview: &super::types::PreviewValues,
) -> Status {
    for (id, &v) in preview {
        if doc.control_domain(id).is_none() {
            return Status::error("MISSING_PARAMETER", id);
        }
        if !v.is_finite() {
            return Status::error("NON_FINITE", format!("{}.preview_value", id));
        }
    }
    Status::ok()
}

pub(crate) use zipzi_eval::parameters::normalize;

pub(super) fn control_program(
    doc: &impl EvaluationModel,
) -> Option<&crate::function::FunctionProgram> {
    doc.character_calls()?
        .function_program()
        .filter(|p| p.drives_controls())
}
