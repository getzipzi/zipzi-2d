//! Project display colors use a common inspector contract for scene objects.
use super::{PreviewRefresh, PropertyEffect, PropertySpec, PropertyType, PropertyWrite};
use crate::{Document, ObjectKind, ObjectRef};
use zipzi_core::skeleton::BoneDisplay;
use zipzi_core::state::DocumentState;
use zipzi_sdk::Commands;

pub const PATH: &str = "display_color";

pub fn spec(kind: ObjectKind) -> Option<PropertySpec> {
    use ObjectKind::*;
    matches!(
        kind,
        Part | Mesh | Deformer | Bone | Slot | Placeholder | ControlShape | ParameterGroup
    )
    .then(|| {
        PropertySpec::new(kind, PATH, PATH, PropertyType::DisplayColor).preview(
            PropertyWrite::DisplayColor,
            PropertyEffect::Properties,
            PreviewRefresh::DisplayColor,
        )
    })
}

pub(crate) fn read(model: &DocumentState, kind: ObjectKind, id: &str) -> Option<[u8; 3]> {
    if let Some(color) = model.editor_state().get(id).display_color {
        return Some(color);
    }
    if kind == ObjectKind::Bone {
        let color = model.bone_record(id)?.display.as_ref()?.color?;
        let [r, g, b, _] = color.to_be_bytes();
        (color == BoneDisplay::DEFAULT_RGBA || color >> 8 != BoneDisplay::DEFAULT_RGBA >> 8)
            .then_some([r, g, b])
    } else {
        None
    }
}

pub(crate) fn apply(
    edit: &mut Commands<'_>,
    object: &ObjectRef,
    color: Option<[u8; 3]>,
) -> anyhow::Result<()> {
    let model = edit.read_document()?;
    let mut state = model.editor_state().clone();
    state
        .objects
        .entry(object.id.clone())
        .or_default()
        .display_color = color;
    if object.kind == ObjectKind::Bone {
        let record = model
            .bone_record(&object.id)
            .ok_or_else(|| anyhow::anyhow!("Bone no longer exists"))?;
        let mut display = record.display.clone().unwrap_or_default();
        let alpha = display.color.unwrap_or(BoneDisplay::DEFAULT_RGBA) as u8;
        let opacity =
            (alpha != 255).then_some((BoneDisplay::DEFAULT_RGBA & !255) | u32::from(alpha));
        if display.color != opacity {
            display.color = opacity;
            edit.set_bone_properties(record.bone.clone(), Some(display))?;
        }
    }
    edit.replace_editor_state(state)?;
    Ok(())
}

impl Document {
    /// Resolve the authored display hue from the current interactive candidate.
    pub fn display_color(&self, object: &ObjectRef) -> Option<[u8; 3]> {
        read(&self.model(), object.kind, &object.id)
    }
}
