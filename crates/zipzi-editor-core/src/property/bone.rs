use super::{PropertySpec, PropertyType};
use crate::ObjectKind;
use anyhow::{Result, anyhow};
use serde_json::{Value, json};
use zipzi_core::skeleton::{BoneDisplay, Rig};
pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "name", "name", PropertyType::Text);
pub const LENGTH: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "length", "length", PropertyType::Float).preview();
pub const X: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "x", "setup.x", PropertyType::Float).preview();
pub const Y: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "y", "setup.y", PropertyType::Float).preview();
pub const ROTATION: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "rotation",
    "setup.rotation",
    PropertyType::Float,
)
.preview();
pub const SCALE_X: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "scale_x",
    "setup.scale_x",
    PropertyType::Float,
)
.preview();
pub const SCALE_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "scale_y",
    "setup.scale_y",
    PropertyType::Float,
)
.preview();
pub const SHEAR_X: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "shear_x",
    "setup.shear_x",
    PropertyType::Float,
)
.preview();
pub const SHEAR_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "shear_y",
    "setup.shear_y",
    PropertyType::Float,
)
.preview();
pub const FIELDS: &[PropertySpec] = &[
    NAME,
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
);
pub const COLOR: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "color",
    "display.rgb",
    PropertyType::Color,
)
.preview();
pub const OPACITY: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "opacity",
    "display.opacity",
    PropertyType::Float,
)
.range(0., 1., 0.01)
.preview();
pub const ICON: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "icon", "display.icon", PropertyType::Text).allow_empty();
pub const ICON_SIZE: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "icon_size",
    "display.icon_size",
    PropertyType::Float,
)
.range(0., f32::MAX as f64, 0.1)
.preview();
pub const ICON_ROTATION: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "icon_rotation",
    "display.icon_rotation",
    PropertyType::Float,
)
.preview();

pub(super) fn payload(rig: Option<&Rig>, id: &str) -> Result<Value> {
    let rig = rig.ok_or_else(|| anyhow!("Bone no longer exists"))?;
    let mut payload = json!(
        rig.bone(id)
            .ok_or_else(|| anyhow!("Bone no longer exists"))?
    );
    let display = rig.bone_display.get(id).cloned().unwrap_or_default();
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

pub(crate) fn apply(edit: &mut zipzi_sdk::Commands<'_>, mut payload: Value) -> Result<()> {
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
    Ok(edit.set_bone_properties(serde_json::from_value(payload)?, Some(display))?)
}
