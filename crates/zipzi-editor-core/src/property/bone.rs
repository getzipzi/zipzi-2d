use super::PreviewRefresh;
use super::PropertyValue as V;
use super::PropertyWrite::{BoneKeyformPose, FromBaseline};
use super::{
    PropertyEffect, PropertyPatch, PropertyScope, PropertySpec, PropertyType, PropertyValues,
};
use crate::ObjectKind;
use anyhow::{Result, anyhow, bail, ensure};
use zipzi_core::skeleton::{Bone, BoneDisplay, BoneLocal, Inherit};
use zipzi_core::state::DocumentState;
use zipzi_core::{SceneKeyform, skeleton::BoneChannel as C};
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
const TRANSLATION_PREVIEW: super::PropertyKey = super::PropertyKey::new(ObjectKind::Bone, "x");
pub const X: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "x", "setup.x", PropertyType::Double)
        .motion_channel(super::PropertyMotionChannel::Bone(
            zipzi_core::skeleton::BoneChannel::X,
        ))
        .keyframed()
        .preview_group(TRANSLATION_PREVIEW)
        .preview(
            BoneKeyformPose,
            PropertyEffect::Properties,
            PreviewRefresh::Bone,
        );
pub const Y: PropertySpec =
    PropertySpec::new(ObjectKind::Bone, "y", "setup.y", PropertyType::Double)
        .motion_channel(super::PropertyMotionChannel::Bone(
            zipzi_core::skeleton::BoneChannel::Y,
        ))
        .keyframed()
        .preview_group(TRANSLATION_PREVIEW)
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
.motion_channel(super::PropertyMotionChannel::Bone(
    zipzi_core::skeleton::BoneChannel::Rotation,
))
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
.motion_channel(super::PropertyMotionChannel::Bone(
    zipzi_core::skeleton::BoneChannel::ScaleX,
))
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
.motion_channel(super::PropertyMotionChannel::Bone(
    zipzi_core::skeleton::BoneChannel::ScaleY,
))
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
.motion_channel(super::PropertyMotionChannel::Bone(
    zipzi_core::skeleton::BoneChannel::ShearX,
))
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
.motion_channel(super::PropertyMotionChannel::Bone(
    zipzi_core::skeleton::BoneChannel::ShearY,
))
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const BASE_ANGLE: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "base_angle",
    "base_angle",
    PropertyType::Float,
)
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const REFLECT_X: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "reflect_x",
    "setup.reflect_x",
    PropertyType::Bool,
)
.motion_channel(super::PropertyMotionChannel::Bone(C::ReflectX))
.keyframed();
pub const REFLECT_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "reflect_y",
    "setup.reflect_y",
    PropertyType::Bool,
)
.motion_channel(super::PropertyMotionChannel::Bone(C::ReflectY))
.keyframed();
pub const MODEL_OPACITY: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "model_opacity",
    "setup.appearance.opacity",
    PropertyType::Float,
)
.motion_channel(super::PropertyMotionChannel::Bone(C::Opacity))
.range(0., f32::MAX as f64, 0.01)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const MULTIPLY: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "multiply",
    "setup.appearance.multiply",
    PropertyType::Color,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const SCREEN: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "screen",
    "setup.appearance.screen",
    PropertyType::Color,
)
.keyframed()
.preview(
    BoneKeyformPose,
    PropertyEffect::Properties,
    PreviewRefresh::Bone,
);
pub const ORIGINAL_AUTO: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "original_auto_update",
    "original_shape.auto_update",
    PropertyType::Bool,
);
pub const FIELDS: &[PropertySpec] = &[
    NAME,
    PARENT,
    LENGTH,
    ORIGINAL_AUTO,
    X,
    Y,
    ROTATION,
    SCALE_X,
    SCALE_Y,
    SHEAR_X,
    SHEAR_Y,
    BASE_ANGLE,
    REFLECT_X,
    REFLECT_Y,
    MODEL_OPACITY,
    MULTIPLY,
    SCREEN,
    INHERIT,
    MOTION_SPACE,
    SURFACE,
    ANCHOR_X,
    ANCHOR_Y,
    ORIENT,
    VISIBLE,
    COLOR,
    OPACITY,
    ICON,
    ICON_SIZE,
    ICON_ROTATION,
];

pub const SURFACE: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "surface",
    "surface_anchor.source",
    PropertyType::Text,
)
.allow_empty();
pub const ANCHOR_X: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "anchor_x",
    "surface_anchor.point.0",
    PropertyType::Float,
);
pub const ANCHOR_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "anchor_y",
    "surface_anchor.point.1",
    PropertyType::Float,
);
pub const ORIENT: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "orient",
    "surface_anchor.orient",
    PropertyType::Bool,
);
pub const MOTION_SPACE: PropertySpec = PropertySpec::new(
    ObjectKind::Bone,
    "motion_space",
    "motion_space",
    PropertyType::Bool,
);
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

fn local(
    model: &DocumentState,
    id: &str,
    scope: &PropertyScope,
    mut local: BoneLocal,
) -> Result<BoneLocal> {
    scope.read_groups(model, id, |s, i| {
        local = s.bone_local(i, local)?;
        Ok(())
    })?;
    Ok(local)
}
const INHERIT_MODES: &[(Inherit, &str)] = &[
    (Inherit::Normal, "Normal"),
    (Inherit::Direction, "Direction"),
    (Inherit::OnlyTranslation, "OnlyTranslation"),
    (Inherit::NoRotationOrReflection, "NoRotationOrReflection"),
    (Inherit::NoScale, "NoScale"),
    (Inherit::NoScaleOrReflection, "NoScaleOrReflection"),
];

pub(crate) fn values(
    model: &DocumentState,
    id: &str,
    scope: &PropertyScope,
    pose: Option<BoneLocal>,
) -> Result<PropertyValues> {
    let record = model
        .bone_record(id)
        .ok_or_else(|| anyhow!("Bone no longer exists"))?;
    let bone = &record.bone;
    let display = record.display.as_ref().cloned().unwrap_or_default();
    let [r, g, b, a] = display
        .color
        .unwrap_or(BoneDisplay::DEFAULT_RGBA)
        .to_be_bytes()
        .map(|v| f32::from(v) / 255.);
    let pose = local(model, id, scope, pose.unwrap_or(bone.setup))?;
    let inherit = match bone.inherit {
        Inherit::Normal => "Normal",
        Inherit::Direction => "Direction",
        Inherit::OnlyTranslation => "OnlyTranslation",
        Inherit::NoRotationOrReflection => "NoRotationOrReflection",
        Inherit::NoScale => "NoScale",
        Inherit::NoScaleOrReflection => "NoScaleOrReflection",
    };
    Ok([
        (NAME.key, V::Text(bone.name.clone())),
        (PARENT.key, V::Text(bone.parent().into())),
        (LENGTH.key, V::Float(bone.length)),
        (
            ORIGINAL_AUTO.key,
            V::Bool(bone.original_shape.as_ref().is_none_or(|s| s.auto_update)),
        ),
        (X.key, V::Double(pose.x)),
        (Y.key, V::Double(pose.y)),
        (ROTATION.key, V::Float(pose.rotation)),
        (SCALE_X.key, V::Float(pose.scale_x)),
        (SCALE_Y.key, V::Float(pose.scale_y)),
        (SHEAR_X.key, V::Float(pose.shear_x)),
        (SHEAR_Y.key, V::Float(pose.shear_y)),
        (INHERIT.key, V::Text(inherit.into())),
        (BASE_ANGLE.key, V::Float(bone.base_angle)),
        (REFLECT_X.key, V::Bool(pose.reflect_x)),
        (REFLECT_Y.key, V::Bool(pose.reflect_y)),
        (MODEL_OPACITY.key, V::Float(pose.appearance.opacity)),
        (MULTIPLY.key, V::Color(pose.appearance.multiply)),
        (SCREEN.key, V::Color(pose.appearance.screen)),
        (MOTION_SPACE.key, V::Bool(bone.motion_space.is_some())),
        (
            SURFACE.key,
            V::Text(
                bone.surface_anchor
                    .as_ref()
                    .map(|a| a.source.as_str().to_owned())
                    .unwrap_or_default(),
            ),
        ),
        (
            ANCHOR_X.key,
            V::Float(bone.surface_anchor.as_ref().map_or(0., |a| a.point[0])),
        ),
        (
            ANCHOR_Y.key,
            V::Float(bone.surface_anchor.as_ref().map_or(0., |a| a.point[1])),
        ),
        (
            ORIENT.key,
            V::Bool(bone.surface_anchor.as_ref().is_some_and(|a| a.orient)),
        ),
        (VISIBLE.key, V::Bool(!display.hidden)),
        (COLOR.key, V::Color([r, g, b])),
        (OPACITY.key, V::Float(a)),
        (ICON.key, V::Text(display.icon)),
        (ICON_SIZE.key, V::Float(display.icon_size)),
        (ICON_ROTATION.key, V::Float(display.icon_rotation)),
    ]
    .into())
}

pub(crate) enum Edit {
    Fields {
        bone: Option<(Bone, BoneDisplay)>,
        forms: Vec<(String, SceneKeyform)>,
    },
    OriginalPolicy {
        id: String,
        enabled: bool,
    },
}

pub(crate) fn plan(model: &DocumentState, id: &str, patch: &PropertyPatch) -> Result<Edit> {
    let record = model
        .bone_record(id)
        .ok_or_else(|| anyhow!("Bone no longer exists"))?;
    if let Some(V::Bool(enabled)) = patch.changes.get(&ORIGINAL_AUTO.key) {
        ensure!(
            patch.changes.len() == 1,
            "Original shape policy must be edited independently"
        );
        return Ok(Edit::OriginalPolicy {
            id: id.into(),
            enabled: *enabled,
        });
    }
    let mut bone = record.bone.clone();
    let mut display = record.display.clone().unwrap_or_default();
    let old_color = display.color.unwrap_or(BoneDisplay::DEFAULT_RGBA);
    let mut rgba = old_color.to_be_bytes();
    let mut pose = local(model, id, &patch.scope, bone.setup)?;
    for (key, value) in &patch.changes {
        match (*key, value) {
            (key, V::Text(value)) if key == NAME.key => bone.name.clone_from(value),
            (key, V::Text(value)) if key == INHERIT.key => {
                bone.inherit = INHERIT_MODES
                    .iter()
                    .find_map(|(mode, name)| (*name == value).then_some(*mode))
                    .ok_or_else(|| anyhow!("Unknown Bone inheritance mode: {value}"))?;
            }
            (key, V::Float(v)) if key == BASE_ANGLE.key => bone.base_angle = *v,
            (key, V::Bool(v)) if key == REFLECT_X.key => pose.reflect_x = *v,
            (key, V::Bool(v)) if key == REFLECT_Y.key => pose.reflect_y = *v,
            (key, V::Float(v)) if key == MODEL_OPACITY.key => pose.appearance.opacity = *v,
            (key, V::Color(v)) if key == MULTIPLY.key => pose.appearance.multiply = *v,
            (key, V::Color(v)) if key == SCREEN.key => pose.appearance.screen = *v,
            (key, V::Float(value)) if key == LENGTH.key => bone.length = *value,
            (key, V::Double(value)) if key == X.key => pose.x = *value,
            (key, V::Double(value)) if key == Y.key => pose.y = *value,
            (key, V::Float(value)) if key == ROTATION.key => pose.rotation = *value,
            (key, V::Float(value)) if key == SCALE_X.key => pose.scale_x = *value,
            (key, V::Float(value)) if key == SCALE_Y.key => pose.scale_y = *value,
            (key, V::Float(value)) if key == SHEAR_X.key => pose.shear_x = *value,
            (key, V::Float(value)) if key == SHEAR_Y.key => pose.shear_y = *value,
            (key, V::Bool(enabled)) if key == MOTION_SPACE.key => {
                if !*enabled {
                    bone.motion_space = None;
                } else if bone.motion_space.is_none() {
                    model.require_solver_bone(id, id)?;
                    let parent = bone
                        .parent_bone()
                        .ok_or_else(|| anyhow!("Select a chain below a driver bone"))?;
                    let rig = model
                        .prepared_rig()
                        .map_err(Clone::clone)?
                        .ok_or_else(|| anyhow!("Missing skeleton"))?;
                    let w = rig.bind_worlds()[rig.bone_tree().indices()[parent]];
                    let [x, y] = w.origin;
                    let [a, b] = w.x_axis;
                    let [c, d] = w.y_axis;
                    bone.motion_space = Some(
                        zipzi_core::skeleton::MotionSpace {
                            neutral: [x, y, a, b, c, d],
                        }
                        .into(),
                    );
                }
            }
            (key, V::Text(id)) if key == SURFACE.key => {
                bone.surface_anchor = if id.is_empty() {
                    None
                } else {
                    ensure!(
                        bone.parent_id.is_none(),
                        "Surface anchors require a root bone"
                    );
                    let (source, point) = if model.transform(id).is_some() {
                        (zipzi_core::SpaceParentId::Warp(id.clone()), [0.5; 2])
                    } else if model.bone(id).is_some() {
                        (zipzi_core::SpaceParentId::Bone(id.clone()), [0.; 2])
                    } else {
                        bail!("Unknown anchor surface")
                    };
                    Some(
                        zipzi_core::skeleton::SurfaceAnchor {
                            source,
                            point,
                            orient: false,
                        }
                        .into(),
                    )
                }
            }
            (key, V::Float(v)) if key == ANCHOR_X.key || key == ANCHOR_Y.key => {
                bone.surface_anchor
                    .as_mut()
                    .map(std::sync::Arc::make_mut)
                    .ok_or_else(|| anyhow!("Select an anchor surface first"))?
                    .point[usize::from(key == ANCHOR_Y.key)] = *v;
            }
            (key, V::Bool(v)) if key == ORIENT.key => {
                bone.surface_anchor
                    .as_mut()
                    .map(std::sync::Arc::make_mut)
                    .ok_or_else(|| anyhow!("Select an anchor surface first"))?
                    .orient = *v;
            }
            (key, V::Bool(value)) if key == VISIBLE.key => display.hidden = !value,
            (key, V::Color(value)) if key == COLOR.key => {
                rgba[..3].copy_from_slice(&value.map(|v| (v * 255.).round() as u8));
            }
            (key, V::Float(value)) if key == OPACITY.key => rgba[3] = (value * 255.).round() as u8,
            (key, V::Text(value)) if key == ICON.key => display.icon.clone_from(value),
            (key, V::Float(value)) if key == ICON_SIZE.key => display.icon_size = *value,
            (key, V::Float(value)) if key == ICON_ROTATION.key => display.icon_rotation = *value,
            _ => bail!("Unsupported Bone property: {}", key.name()),
        }
    }
    let color = u32::from_be_bytes(rgba);
    if color != old_color {
        display.color = (color != BoneDisplay::DEFAULT_RGBA).then_some(color);
    }
    let mut forms = Vec::new();
    for c in C::ALL {
        let changed = match c.appearance() {
            Some(a) => super::deformer::color_changed(patch, a, MODEL_OPACITY, MULTIPLY, SCREEN),
            None => patch.changes.keys().any(|k| k.name() == c.port()),
        };
        if !changed {
            continue;
        }
        let key = zipzi_core::function::PropertyKey::Bone {
            bone: id.to_owned(),
            channel: c,
        };
        if !patch
            .scope
            .stage(&mut forms, key, zipzi_core::ShapeValue::bone(c, pose))?
        {
            match c {
                C::X => bone.setup.x = pose.x,
                C::Y => bone.setup.y = pose.y,
                _ => c.set(&mut bone.setup, c.value(pose)),
            }
        }
    }
    let edit_record = bone != record.bone || display != record.display.clone().unwrap_or_default();
    Ok(Edit::Fields {
        bone: edit_record.then_some((bone, display)),
        forms,
    })
}

pub(crate) fn apply(commands: &mut zipzi_sdk::Commands<'_>, plan: Edit) -> Result<()> {
    let (bone, forms) = match plan {
        Edit::OriginalPolicy { id, enabled } => {
            commands.edit_scene_content(
                zipzi_contract::document::SceneContentEdit::DeformerOriginal {
                    transform_id: id,
                    target: Default::default(),
                    action: zipzi_core::DeformerOriginalAction::AutoUpdate { enabled },
                    context: Default::default(),
                },
                Default::default(),
                &Default::default(),
            )?;
            return Ok(());
        }
        Edit::Fields { bone, forms } => (bone, forms),
    };
    for (binding, form) in forms {
        commands.set_scene_keyform(&binding, form)?;
    }
    if let Some((bone, display)) = bone {
        commands.set_bone_properties(bone, Some(display))?;
    }
    Ok(())
}
