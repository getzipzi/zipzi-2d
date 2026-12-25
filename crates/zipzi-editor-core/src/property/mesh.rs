//! Mesh authoring properties. Identity, storage and editing policy live together.
use super::PreviewRefresh::Panels;
use super::PropertyValue as V;
use super::{
    PropertyEffect, PropertyPatch, PropertyScope, PropertySpec, PropertyType, PropertyValues,
};
use crate::ObjectKind;
use crate::PanelKind::{DrawOrder, Keyforms};
use anyhow::{Result, anyhow, bail, ensure};
use serde_json::{Value, json};
use zipzi_contract::document::{SceneEdit, SceneField, SceneFieldValue};
use zipzi_core::state::{DocumentState, PropertyPatch as ScalarPatch};
use zipzi_core::{Appearance, BlendMode, Mesh};
use zipzi_sdk::Commands;

pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Mesh, "name", "name", PropertyType::Text)
        .affects(PropertyEffect::Properties);
pub const RUNTIME_ID: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "runtime_id",
    "runtime_id",
    PropertyType::Text,
)
.trimmed();
pub const ENABLED: PropertySpec =
    PropertySpec::new(ObjectKind::Mesh, "enabled", "enabled", PropertyType::Bool)
        .affects(PropertyEffect::Properties);
pub const DRAW_ORDER: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "draw_order",
    "draw_order",
    PropertyType::OptionalFloat,
)
.range(-32768., 32767., 1.)
.keyframed()
.scalar_preview(PropertyEffect::DrawOrder, Panels(&[DrawOrder, Keyforms]));
pub const OPACITY: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "opacity",
    "appearance.opacity",
    PropertyType::Float,
)
.range(0., 1., 0.01)
.keyframed()
.scalar_preview(PropertyEffect::Properties, Panels(&[]));

pub const PART: PropertySpec =
    PropertySpec::new(ObjectKind::Mesh, "part_id", "part_id", PropertyType::Text).allow_empty();
pub const TEXTURE: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "texture",
    "texture_choice",
    PropertyType::Text,
)
.allow_empty();
pub const DEFORMER: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "deformer_id",
    "deformer_id",
    PropertyType::Text,
)
.allow_empty();
pub const ATTACHED_TO: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "attached_to",
    "attached_to",
    PropertyType::Text,
)
.allow_empty();
pub const MASKS: PropertySpec =
    PropertySpec::new(ObjectKind::Mesh, "masks", "masks", PropertyType::References);
pub const INVERTED_MASK: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "inverted_mask",
    "inverted_mask",
    PropertyType::Bool,
);
pub const MULTIPLY: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "multiply",
    "appearance.multiply",
    PropertyType::Color,
)
.keyframed()
.scalar_preview(PropertyEffect::Properties, Panels(&[]));
pub const SCREEN: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "screen",
    "appearance.screen",
    PropertyType::Color,
)
.keyframed()
.scalar_preview(PropertyEffect::Properties, Panels(&[]));
pub const COLOR_BLEND: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "color_blend",
    "color_blend",
    PropertyType::Text,
)
.grouped("blend");
pub const ALPHA_BLEND: PropertySpec = PropertySpec::new(
    ObjectKind::Mesh,
    "alpha_blend",
    "alpha_blend",
    PropertyType::Text,
)
.grouped("blend");
pub const CULLING: PropertySpec =
    PropertySpec::new(ObjectKind::Mesh, "culling", "culling", PropertyType::Bool);

pub const FIELDS: &[PropertySpec] = &[
    NAME,
    RUNTIME_ID,
    PART,
    TEXTURE,
    DEFORMER,
    ATTACHED_TO,
    MASKS,
    INVERTED_MASK,
    DRAW_ORDER,
    OPACITY,
    MULTIPLY,
    SCREEN,
    COLOR_BLEND,
    ALPHA_BLEND,
    CULLING,
    ENABLED,
];

pub const COLOR_MODES: &[&str] = &[
    "normal",
    "add_compatible",
    "multiply_compatible",
    "add",
    "add_glow",
    "darken",
    "multiply",
    "color_burn",
    "linear_burn",
    "lighten",
    "screen",
    "color_dodge",
    "overlay",
    "soft_light",
    "hard_light",
    "linear_light",
    "hue",
    "color",
];
pub const ALPHA_MODES: &[&str] = &["over", "atop", "out", "conjoint_over", "disjoint_over"];

pub(crate) fn inspector_fields(mesh: &Mesh, payload: &mut Value) {
    let (color, alpha) = blend_names(mesh);
    payload["texture_choice"] = json!(texture_choice(mesh));
    payload["color_blend"] = json!(color);
    payload["alpha_blend"] = json!(alpha);
    payload["culling"] = json!(!mesh.double_sided);
}

fn texture_choice(mesh: &Mesh) -> String {
    match &mesh.texture_asset_id {
        zipzi_core::SceneReference::Unresolved { runtime_id } => format!("unresolved:{runtime_id}"),
        reference => reference.as_str().to_owned(),
    }
}

fn blend_names(mesh: &Mesh) -> (String, String) {
    let packed = mesh.raw_blend_mode.unwrap_or(match mesh.blend_mode {
        BlendMode::Normal => 0,
        BlendMode::Additive => 1,
        BlendMode::Multiplicative => 2,
    });
    packed_blend_names(packed)
}

pub(super) fn packed_blend_names(packed: u32) -> (String, String) {
    let name = |modes: &[&str], code: u32| {
        modes
            .get(code as usize)
            .map_or_else(|| format!("unknown_{code}"), |s| s.to_string())
    };
    (
        name(COLOR_MODES, packed & 255),
        name(ALPHA_MODES, (packed >> 8) & 255),
    )
}

pub(crate) fn keyform<'a>(
    model: &'a zipzi_core::state::DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<Option<(&'a zipzi_core::MeshBinding, usize)>> {
    let PropertyScope::MeshCell { binding, samples } = scope else {
        return Ok(None);
    };
    let b = model
        .binding_for_mesh(id)
        .filter(|b| b.id == *binding)
        .ok_or_else(|| anyhow::anyhow!("Mesh binding changed"))?;
    let slot = zipzi_core::function::GridLayout::new(&b.axes)
        .column_slot(samples)
        .ok_or_else(|| anyhow!("Cell no longer exists"))?;
    Ok(Some((b, slot)))
}

pub(crate) fn values(
    model: &DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<PropertyValues> {
    let mesh = model
        .mesh(id)
        .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
    let form = keyform(model, id, scope)?;
    let (appearance, draw_order) = form.map_or((mesh.appearance, mesh.draw_order), |(b, slot)| {
        (
            b.columns.appearance(slot, mesh.appearance),
            b.columns.draw_order(slot),
        )
    });
    let (color, alpha) = blend_names(mesh);
    let mut values: PropertyValues = [
        (NAME.key, V::Text(mesh.name.clone())),
        (RUNTIME_ID.key, V::Text(mesh.runtime_id.clone())),
        (PART.key, V::Text(mesh.part_id.clone())),
        (TEXTURE.key, V::Text(texture_choice(mesh))),
        (DEFORMER.key, V::Text(mesh.parent().into())),
        (
            ATTACHED_TO.key,
            V::Text(model.mesh_attachment(id).unwrap_or_default().into()),
        ),
        (MASKS.key, V::References(mesh.masks.clone())),
        (INVERTED_MASK.key, V::Bool(mesh.inverted_mask)),
        (OPACITY.key, V::Float(appearance.opacity)),
        (MULTIPLY.key, V::Color(appearance.multiply)),
        (SCREEN.key, V::Color(appearance.screen)),
        (COLOR_BLEND.key, V::Text(color)),
        (ALPHA_BLEND.key, V::Text(alpha)),
        (CULLING.key, V::Bool(!mesh.double_sided)),
        (ENABLED.key, V::Bool(mesh.enabled)),
    ]
    .into();
    if model.slot_for_mesh(id).is_none() {
        values.insert(DRAW_ORDER.key, V::OptionalFloat(draw_order));
    }
    Ok(values)
}

pub(in crate::property) fn blend_settings(
    color: &str,
    alpha: &str,
) -> Result<(BlendMode, Option<u32>)> {
    let code = |modes: &[&str], value: &str, field: &str| -> Result<u32> {
        modes
            .iter()
            .position(|mode| *mode == value)
            .map(|i| i as u32)
            .ok_or_else(|| anyhow!("Unsupported {field}"))
    };
    let color = code(COLOR_MODES, color, "color_blend")?;
    let alpha = code(ALPHA_MODES, alpha, "alpha_blend")?;
    // Compatible additive/multiply have fixed alpha equations.
    ensure!(
        alpha == 0 || !matches!(color, 1 | 2),
        "Compatible blend modes require Over alpha blending"
    );
    let mode = match color {
        1 => BlendMode::Additive,
        2 => BlendMode::Multiplicative,
        _ => BlendMode::Normal,
    };
    Ok((
        mode,
        (color >= 3 || alpha != 0).then_some(color | (alpha << 8)),
    ))
}

pub(crate) enum Edit {
    Scene(SceneField, SceneFieldValue),
    Scalar(ScalarPatch),
    Fields(Vec<MeshField>, Option<MeshShape>),
}

pub(crate) enum MeshField {
    Name(String),
    RuntimeId(String),
    Part(String),
    Enabled(bool),
    Masks(Vec<String>),
    InvertedMask(bool),
    DoubleSided(bool),
    Blend(BlendMode, Option<u32>),
}

pub(crate) struct MeshShape {
    appearance: Appearance,
    draw_order: Option<f32>,
}

pub(crate) fn plan(model: &DocumentState, id: &str, patch: &PropertyPatch) -> Result<Edit> {
    let changes = &patch.changes;
    if let Some(V::Text(texture)) = changes.get(&TEXTURE.key) {
        ensure!(changes.len() == 1, "Texture changes must be independent");
        return Ok(Edit::Scene(
            SceneField::Texture,
            SceneFieldValue::Texture(texture.clone().into()),
        ));
    }
    if changes.len() == 1
        && let Some(V::Text(name)) = changes.get(&NAME.key)
    {
        return Ok(Edit::Scene(
            SceneField::Label,
            SceneFieldValue::Label(name.clone()),
        ));
    }
    let mesh = model
        .mesh(id)
        .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
    let form = keyform(model, id, &patch.scope)?;
    let (appearance, draw_order) = form.map_or((mesh.appearance, mesh.draw_order), |(b, slot)| {
        (
            b.columns.appearance(slot, mesh.appearance),
            b.columns.draw_order(slot),
        )
    });
    let mut shape = MeshShape {
        appearance,
        draw_order,
    };
    let mut shape_changed = false;
    let (mut color, mut alpha) = blend_names(mesh);
    let mut blend_changed = false;
    let mut fields = Vec::new();
    for (key, value) in changes {
        match (*key, value) {
            (key, V::Text(name)) if key == NAME.key => fields.push(MeshField::Name(name.clone())),
            (key, V::Text(id)) if key == RUNTIME_ID.key => {
                fields.push(MeshField::RuntimeId(id.clone()))
            }
            (key, V::Text(id)) if key == PART.key => fields.push(MeshField::Part(id.clone())),
            (key, V::References(ids)) if key == MASKS.key => {
                fields.push(MeshField::Masks(ids.clone()))
            }
            (key, V::Bool(enabled)) if key == ENABLED.key => {
                fields.push(MeshField::Enabled(*enabled))
            }
            (key, V::Bool(culling)) if key == CULLING.key => {
                fields.push(MeshField::DoubleSided(!culling))
            }
            (key, V::Bool(inverted)) if key == INVERTED_MASK.key => {
                fields.push(MeshField::InvertedMask(*inverted))
            }
            (key, V::Text(value)) if key == COLOR_BLEND.key => {
                color.clone_from(value);
                blend_changed = true;
            }
            (key, V::Text(value)) if key == ALPHA_BLEND.key => {
                alpha.clone_from(value);
                blend_changed = true;
            }
            (key, V::Float(value)) if key == OPACITY.key => {
                shape.appearance.opacity = *value;
                shape_changed = true;
            }
            (key, V::Color(value)) if key == MULTIPLY.key => {
                shape.appearance.multiply = *value;
                shape_changed = true;
            }
            (key, V::Color(value)) if key == SCREEN.key => {
                shape.appearance.screen = *value;
                shape_changed = true;
            }
            (key, V::OptionalFloat(value)) if key == DRAW_ORDER.key => {
                shape.draw_order = *value;
                shape_changed = true;
            }
            _ => bail!("Unsupported mesh property: {}", key.name()),
        }
    }
    if blend_changed {
        let (mode, raw) = blend_settings(&color, &alpha)?;
        fields.push(MeshField::Blend(mode, raw));
    }
    if patch.uses_scalar_patch(ObjectKind::Mesh) {
        return Ok(Edit::Scalar(ScalarPatch::Mesh {
            id: id.into(),
            keyform: form.map(|(b, i)| {
                (
                    b.id.clone(),
                    zipzi_core::function::GridLayout::new(&b.axes)
                        .sample_ids(i)
                        .unwrap(),
                )
            }),
            appearance: shape.appearance,
            draw_order: shape.draw_order,
        }));
    }
    Ok(Edit::Fields(fields, shape_changed.then_some(shape)))
}

pub(crate) fn apply(
    commands: &mut Commands<'_>,
    id: &str,
    scope: &PropertyScope,
    plan: Edit,
) -> Result<()> {
    match plan {
        Edit::Scene(field, value) => {
            let expected = commands
                .read_document()?
                .scene_field(id, field)
                .map_err(|status| anyhow!("{}: {}", status.code, status.message))?;
            commands.edit_scene(
                SceneEdit::Patch {
                    id: id.into(),
                    expected,
                    value,
                    clear_glue_pairs: false,
                },
                Default::default(),
                &Default::default(),
            )?;
        }
        Edit::Scalar(patch) => commands.patch_property(patch)?,
        Edit::Fields(fields, shape) => {
            let current = commands.read_document()?;
            let original = current
                .mesh(id)
                .ok_or_else(|| anyhow!("Mesh no longer exists"))?;
            let mut next = original.clone();
            for field in fields {
                match field {
                    MeshField::Name(value) => next.name = value,
                    MeshField::RuntimeId(value) => next.runtime_id = value,
                    MeshField::Part(value) => next.part_id = value,
                    MeshField::Enabled(value) => next.enabled = value,
                    MeshField::Masks(value) => next.masks = value,
                    MeshField::InvertedMask(value) => next.inverted_mask = value,
                    MeshField::DoubleSided(value) => next.double_sided = value,
                    MeshField::Blend(mode, raw) => {
                        next.blend_mode = mode;
                        next.raw_blend_mode = raw;
                    }
                }
            }
            if let Some(shape) = shape {
                if let Some((b, i)) = keyform(&current, id, scope)? {
                    let samples = zipzi_core::function::GridLayout::new(&b.axes)
                        .sample_ids(i)
                        .unwrap();
                    let mut write = |value| {
                        commands.set_mesh_cell(
                            &b.id,
                            zipzi_sdk::MeshCellEdit {
                                samples: samples.clone(),
                                value,
                            },
                        )
                    };
                    let old = b.columns.appearance(i, original.appearance);
                    for channel in zipzi_contract::document::MeshAppearanceChannel::ALL {
                        let value = channel.get(shape.appearance);
                        if value != channel.get(old) {
                            write(zipzi_core::MeshCellValue::Scalar { channel, value })?;
                        }
                    }
                    if b.columns.draw_order(i) != shape.draw_order {
                        write(zipzi_core::MeshCellValue::Order {
                            value: shape.draw_order,
                        })?;
                    }
                } else {
                    next.appearance = shape.appearance;
                    next.draw_order = shape.draw_order;
                }
            }
            if &next != original {
                commands.replace_mesh(next)?;
            }
        }
    }
    Ok(())
}
