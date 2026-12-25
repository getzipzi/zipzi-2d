use crate::AnimationError;
use zipzi_core::{function::Arguments, state::DocumentState, DrawableFrame};

/// Infallible constructors and reset expose a sample before the first step.
/// Do not advance a clock or apply the character controls to the player baseline.
pub(crate) fn initial(
    doc: &DocumentState,
    parameters: &Arguments,
) -> (f32, Vec<crate::diagnostics::AnimationIssue>) {
    if !doc.has_character_model_opacity() {
        return (1., vec![]);
    }
    let mut inputs = parameters.clone();
    match doc
        .apply_character_controls(&mut inputs)
        .and_then(|controls| doc.character_model_opacity(&inputs, controls.as_deref()))
    {
        Ok(value) => (value, vec![]),
        Err(error) => (1., vec![crate::diagnostics::control_error(doc.id(), error)]),
    }
}

/// Host Model opacity policy shared with the SDK observer: multiply each
/// drawable once, before masking/Offscreen composition. This is deliberately
/// different from scaling the final flattened image's alpha.
pub fn apply_model_opacity(frame: &mut DrawableFrame, opacity: f32) -> Result<(), AnimationError> {
    if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
        return Err(AnimationError::Evaluation(
            "Model opacity must be finite and between zero and one".into(),
        ));
    }
    for drawable in &mut frame.drawables {
        drawable.opacity *= opacity;
    }
    Ok(())
}
