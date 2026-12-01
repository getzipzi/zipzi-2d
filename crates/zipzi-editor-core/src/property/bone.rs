use super::PreviewRefresh;
use super::PropertyWrite::{BoneKeyformPose, FromBaseline};
use super::{
    PropertyEffect, PropertyPatch, PropertyScope, PropertySpec, PropertyType, PropertyValues,
};
use crate::ObjectKind;
use anyhow::{Result, anyhow, ensure};
use serde_json::{Value, json};
use zipzi_core::skeleton::{Bone, BoneDisplay, BoneLocal, BoneRecord};
use zipzi_core::state::DocumentState;
use zipzi_core::{BoneKeyform, SceneKeyform, SceneTrack};
pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "name", "name", PropertyType::Text);
pub const PARENT: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "parent_id",
    "parent_id",
    PropertyType::Text,
)
.allow_empty();
pub const LENGTH: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "length", "length", PropertyType::Float).preview(
        FromBaseline,
        PropertyEffect::Properties,
        PreviewRefresh::Bone,
    );
pub const X: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "x", "setup.x", PropertyType::Float)
        .keyframed()
        .preview(
            BoneKeyformPose,
            PropertyEffect::Properties,
            PreviewRefresh::Bone,
        );
pub const Y: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "y", "setup.y", PropertyType::Float)
        .keyframed()
        .preview(
            BoneKeyformPose,
            PropertyEffect::Properties,
            PreviewRefresh::Bone,
        );
pub const ROTATION: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "rotation",
    "setup.rotation",
    PropertyType::Float,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const SCALE_X: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "scale_x",
    "setup.scale_x",
    PropertyType::Float,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const SCALE_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "scale_y",
    "setup.scale_y",
    PropertyType::Float,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const SHEAR_X: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "shear_x",
    "setup.shear_x",
    PropertyType::Float,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const SHEAR_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "shear_y",
    "setup.shear_y",
    PropertyType::Float,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const FIELDS: &[PropertySpec] = &[
    NAME,
    PARENT,
    LENGTH,
    X,
    Y,
    ROTATION,
    SCALE_X,
    SCALE_Y,
    SHEAR_X,
    SHEAR_Y,
    INHERIT,
    VISIBLE,
    COLOR,
    OPACITY,
    ICON,
    ICON_SIZE,
    ICON_ROTATION,
];

pub const INHERIT: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "inherit", "inherit", PropertyType::Text);
pub const VISIBLE: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "visible",
    "display.visible",
    PropertyType::Bool,
)
.affects(PropertyEffect::Properties);
pub const COLOR: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "color",
    "display.rgb",
    PropertyType::Color,
)
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const OPACITY: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "opacity",
    "display.opacity",
    PropertyType::Float,
)
.range(0., 1., 0.01)
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const ICON: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "icon", "display.icon", PropertyType::Text)
        .allow_empty()
        .affects(PropertyEffect::Properties);
pub const ICON_SIZE: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "icon_size",
    "display.icon_size",
    PropertyType::Float,
)
.range(0., f32::MAX as f64, 0.1)
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const ICON_ROTATION: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "icon_rotation",
    "display.icon_rotation",
    PropertyType::Float,
)
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);

pub(super) fn payload(record: Option<&BoneRecord>) -> Result<Value> {
    let record = record.ok_or_else(|| anyhow!("Bone no longer exists"))?;
    let mut payload = json!(record.bone);
    let display = record.display.clone().unwrap_or_default();
    let [r, g, b, a] = display
        .color
        .unwrap_or(BoneDisplay::DEFAULT_RGBA)
        .to_be_bytes()
        .map(|v| f32::from(v) / 255.);
    payload["display"] = json!(display);
    payload["display"]["rgb"] = json!([r, g, b]);
    payload["display"]["opacity"] = json!(a);
    payload["display"]["visible"] = json!(!display.hidden);
    Ok(payload)
}

pub(crate) fn scoped_payload(
    model: &DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<Value> {
    let mut payload = payload(model.bone_record(id))?;
    if let PropertyScope::BoneKeyform { binding, samples } = scope {
        let Some(SceneTrack::Bone {
            target_id,
            keyforms,
        }) = model.scene_binding(binding).map(|binding| &binding.track)
        else {
            return Err(anyhow!("Bone binding no longer exists"));
        };
        ensure!(target_id == id, "Bone binding target changed");
        let form = keyforms
            .iter()
            .find(|form| form.samples == *samples)
            .ok_or_else(|| anyhow!("Bone keyform no longer exists"))?;
        payload["setup"] = json!(form.local);
    }
    Ok(payload)
}

pub(crate) fn values(mut payload: Value, pose: Option<BoneLocal>) -> Result<PropertyValues> {
    if payload[PARENT.path].is_null() {
        payload[PARENT.path] = Value::String(String::new());
    }
    if let Some(pose) = pose {
        payload["setup"] = json!(pose);
    }
    FIELDS
        .iter()
        .map(|spec| Ok((spec.key, spec.read(&payload)?)))
        .collect()
}

pub(crate) fn apply(
    edit: &mut zipzi_sdk::Commands<'_>,
    patch: &PropertyPatch,
    mut payload: Value,
) -> Result<()> {
    let fields = payload["display"].take();
    let [r, g, b]: [f32; 3] = serde_json::from_value(fields["rgb"].clone())?;
    let alpha: f32 = serde_json::from_value(fields["opacity"].clone())?;
    let color = u32::from_be_bytes([r, g, b, alpha].map(|v| (v * 255.).round() as u8));
    let hidden = !serde_json::from_value::<bool>(fields["visible"].clone())?;
    let mut display: BoneDisplay = serde_json::from_value(fields)?;
    if color != display.color.unwrap_or(BoneDisplay::DEFAULT_RGBA) {
        display.color = (color != BoneDisplay::DEFAULT_RGBA).then_some(color);
    }
    display.hidden = hidden;
    let mut bone: Bone = serde_json::from_value(payload)?;
    let edit_setup = matches!(patch.scope, PropertyScope::Object);
    let edit_record = edit_setup
        || FIELDS
            .iter()
            .any(|spec| !spec.keyframed && patch.changes.contains_key(&spec.key));
    if let PropertyScope::BoneKeyform { binding, samples } = &patch.scope {
        if FIELDS
            .iter()
            .any(|spec| spec.keyframed && patch.changes.contains_key(&spec.key))
        {
            edit.set_scene_keyform(
                binding,
                SceneKeyform::Bone(BoneKeyform {
                    samples: samples.clone(),
                    local: bone.setup,
                    ..Default::default()
                }),
            )?;
        }
    }
    if edit_record {
        if !edit_setup {
            bone.setup = edit
                .read_document()?
                .bone(&bone.id)
                .ok_or_else(|| anyhow!("Bone no longer exists"))?
                .setup;
        }
        edit.set_bone_properties(bone, Some(display))?;
    }
    Ok(())
}
