//! Part authoring properties, including its optional Offscreen component.
//! Inspector paths below project the component; persisted ownership stays in Offscreen.
use super::PreviewRefresh::Panels;
use super::PropertyValue as V;
use super::PropertyWrite::FromBaseline;
use super::{
    PropertyEffect, PropertyKey, PropertyPatch, PropertyScope, PropertySpec, PropertyType,
    PropertyValues,
};
use crate::ObjectKind;
use crate::PanelKind::{DrawOrder, Keyforms};
use anyhow::{Result, ensure};
use zipzi_core::OffscreenLookup;
use zipzi_core::state::DocumentState;

pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Part, "name", "name", PropertyType::Text);
pub const RUNTIME_ID: PropertySpec = PropertySpec::new(
    ObjectKind::Part,
    "runtime_id",
    "runtime_id",
    PropertyType::Text,
)
.trimmed();
pub const ENABLED: PropertySpec =
    PropertySpec::new(ObjectKind::Part, "enabled", "enabled", PropertyType::Bool);
pub const DRAW_ORDER: PropertySpec = PropertySpec::new(
    ObjectKind::Part,
    "draw_order",
    "draw_order",
    PropertyType::Float,
)
.range(-32768., 32767., 1.)
.keyframed()
.scalar_preview(PropertyEffect::DrawOrder, Panels(&[DrawOrder]));

const fn offscreen_field(name: &'static str, path: &'static str, ty: PropertyType) -> PropertySpec {
    PropertySpec::new(ObjectKind::Part, name, path, ty).grouped("offscreen")
}

pub const OFFSCREEN: PropertySpec =
    offscreen_field("offscreen", "offscreen.present", PropertyType::Bool);
// Include component identity in every baseline so removing/recreating an
// Offscreen cannot silently redirect an outstanding inspector edit.
pub const OFFSCREEN_ID: PropertySpec =
    offscreen_field("offscreen_id", "offscreen.id", PropertyType::Text)
        .allow_empty()
        .readonly();
pub const COMPOSITE_VISIBLE: PropertySpec =
    offscreen_field("composite_visible", "offscreen.enabled", PropertyType::Bool);
pub const MOTION_OPACITY: PropertySpec = PropertySpec::new(
    ObjectKind::Part,
    "motion_opacity",
    "motion_opacity",
    PropertyType::Float,
)
.range(0., 1., 0.01)
.motion_channel(super::PropertyMotionChannel::PartOpacity)
.timeline_preview();
pub const OPACITY: PropertySpec = offscreen_field(
    "offscreen_opacity",
    "offscreen.opacity",
    PropertyType::Float,
)
.range(0., f32::MAX as f64, 0.01)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const MULTIPLY: PropertySpec = offscreen_field(
    "offscreen_multiply",
    "offscreen.multiply",
    PropertyType::Color,
)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const SCREEN: PropertySpec =
    offscreen_field("offscreen_screen", "offscreen.screen", PropertyType::Color)
        .keyframed()
        .preview(
            FromBaseline,
            PropertyEffect::Properties,
            Panels(&[Keyforms]),
        );
pub const COLOR_BLEND: PropertySpec = offscreen_field(
    "offscreen_color_blend",
    "offscreen.color_blend",
    PropertyType::Text,
);
pub const ALPHA_BLEND: PropertySpec = offscreen_field(
    "offscreen_alpha_blend",
    "offscreen.alpha_blend",
    PropertyType::Text,
);
pub const MASKS: PropertySpec = offscreen_field(
    "offscreen_masks",
    "offscreen.masks",
    PropertyType::References,
);
pub const INVERTED_MASK: PropertySpec = offscreen_field(
    "offscreen_inverted_mask",
    "offscreen.inverted_mask",
    PropertyType::Bool,
);

pub const FIELDS: &[PropertySpec] = &[
    NAME,
    RUNTIME_ID,
    ENABLED,
    DRAW_ORDER,
    OFFSCREEN,
    OFFSCREEN_ID,
    COMPOSITE_VISIBLE,
    OPACITY,
    MULTIPLY,
    SCREEN,
    COLOR_BLEND,
    ALPHA_BLEND,
    MASKS,
    INVERTED_MASK,
];

pub(crate) fn is_offscreen(key: PropertyKey) -> bool {
    FIELDS
        .iter()
        .any(|spec| spec.key == key && spec.path.starts_with("offscreen."))
}

fn slot(
    model: &zipzi_core::state::DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<(usize, Option<usize>)> {
    let binding = model
        .part_binding(id)
        .filter(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()));
    if let PropertyScope::DeformerKeyform {
        binding: binding_id,
        samples,
    }
    | PropertyScope::OffscreenKeyform {
        binding: binding_id,
        samples,
    } = scope
    {
        let binding = binding
            .filter(|b| b.id == *binding_id)
            .ok_or_else(|| anyhow::anyhow!("Part binding changed"))?;
        let slot = zipzi_core::function::GridLayout::new(&binding.axes)
            .scene_slot(samples, &binding.track)
            .ok_or_else(|| anyhow::anyhow!("Keyform no longer exists"))?;
        return Ok((slot, Some(binding.track.len())));
    }
    Ok((0, binding.map(|b| b.track.len())))
}

pub(crate) fn order_keyform<'a>(
    model: &'a zipzi_core::state::DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<Option<(&'a str, &'a zipzi_core::PartKeyform)>> {
    if !matches!(
        scope,
        PropertyScope::DeformerKeyform { .. } | PropertyScope::OffscreenKeyform { .. }
    ) {
        return Ok(None);
    }
    let (index, _) = slot(model, id, scope)?;
    let b = model.part_binding(id).unwrap();
    let zipzi_core::SceneTrack::Part { keyforms, .. } = &b.track else {
        anyhow::bail!("Expected Part track")
    };
    Ok(Some((&b.id, &keyforms[index])))
}

pub(crate) fn values(
    model: &DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<PropertyValues> {
    let part = model
        .part(id)
        .ok_or_else(|| anyhow::anyhow!("Part no longer exists"))?;
    let os = model.offscreen_for_part(id);
    let (slot, count) = slot(model, id, scope)?;
    let form = os
        .filter(|_| count.is_none() || !matches!(scope, PropertyScope::Object))
        .map(|os| os.keyform_index(slot, count))
        .transpose()
        .map_err(|s| anyhow::anyhow!("{}: {}", s.code, s.message))?
        .flatten()
        .and_then(|index| os.map(|os| &os.keyforms[index]));
    let (color, alpha) = super::mesh::packed_blend_names(os.map_or(0, |os| os.blend_mode));
    let composite_enabled = os.is_none_or(|os| os.enabled);
    let mut values: PropertyValues = [
        (NAME.key, V::Text(part.name.clone())),
        (RUNTIME_ID.key, V::Text(part.runtime_id.clone())),
        (ENABLED.key, V::Bool(part.enabled && composite_enabled)),
        (OFFSCREEN.key, V::Bool(os.is_some())),
        (
            OFFSCREEN_ID.key,
            V::Text(os.map_or("", |os| os.id.as_str()).into()),
        ),
        (COMPOSITE_VISIBLE.key, V::Bool(composite_enabled)),
        (OPACITY.key, V::Float(form.map_or(1., |f| f.opacity))),
        (
            MULTIPLY.key,
            V::Color(form.and_then(|f| f.multiply).unwrap_or([1.; 3])),
        ),
        (
            SCREEN.key,
            V::Color(form.and_then(|f| f.screen).unwrap_or([0.; 3])),
        ),
        (COLOR_BLEND.key, V::Text(color)),
        (ALPHA_BLEND.key, V::Text(alpha)),
        (
            MASKS.key,
            V::References(os.map_or_else(Vec::new, |os| os.masks.clone())),
        ),
        (
            INVERTED_MASK.key,
            V::Bool(os.is_some_and(|os| os.flags & 8 != 0)),
        ),
    ]
    .into();
    if let Some((_, form)) = order_keyform(model, id, scope)? {
        values.insert(DRAW_ORDER.key, V::Float(form.draw_order));
    } else if count.is_none() || matches!(scope, PropertyScope::Object) {
        values.insert(DRAW_ORDER.key, V::Float(part.draw_order));
    }
    Ok(values)
}

pub(crate) fn apply(
    edit: &mut zipzi_sdk::Commands<'_>,
    id: &str,
    patch: &PropertyPatch,
) -> Result<()> {
    if patch.changes.keys().any(|key| is_offscreen(*key)) {
        return apply_offscreen(edit, id, patch);
    }
    let model = edit.read_document()?;
    let original = model
        .part(id)
        .ok_or_else(|| anyhow::anyhow!("Part no longer exists"))?;
    let mut next = original.clone();
    if let Some(V::Text(name)) = patch.changes.get(&NAME.key) {
        next.name.clone_from(name);
    }
    if let Some(V::Text(runtime_id)) = patch.changes.get(&RUNTIME_ID.key) {
        next.runtime_id.clone_from(runtime_id);
    }
    if let Some(V::Float(value)) = patch.changes.get(&DRAW_ORDER.key) {
        if let Some((binding, form)) = order_keyform(&model, id, &patch.scope)? {
            let mut form = form.clone();
            form.draw_order = *value;
            edit.set_scene_keyform(binding, zipzi_core::SceneKeyform::Part(form))?;
        } else if patch.uses_scalar_patch(ObjectKind::Part) {
            return Ok(edit.patch_property(zipzi_core::state::PropertyPatch::Part {
                id: id.into(),
                draw_order: *value,
            })?);
        } else {
            next.draw_order = *value;
        }
    }
    if let Some(V::Bool(enabled)) = patch.changes.get(&ENABLED.key) {
        next.enabled = *enabled;
        // Both writes stay in the same candidate and history step.
        if *enabled && let Some(os) = model.offscreen_for_part(id).filter(|os| !os.enabled) {
            let mut composite = os.clone();
            composite.enabled = true;
            edit.replace_offscreen(composite)?;
        }
    }
    if next != *original {
        edit.replace_part(next)?;
    }
    Ok(())
}

fn apply_offscreen(
    edit: &mut zipzi_sdk::Commands<'_>,
    id: &str,
    patch: &PropertyPatch,
) -> Result<()> {
    ensure!(
        patch.changes.keys().all(|key| is_offscreen(*key)),
        "Edit compositing separately from Part fields"
    );
    let model = edit.read_document()?;
    let original = model.offscreen_for_part(id);
    if let Some(V::Bool(present)) = patch.changes.get(&OFFSCREEN.key) {
        ensure!(
            patch.changes.len() == 1,
            "Toggle offscreen drawing separately from its settings"
        );
        if *present {
            if original.is_none() {
                edit.edit_scene(
                    zipzi_contract::document::SceneEdit::Create {
                        id: uuid::Uuid::new_v4().to_string(),
                        name: model.part(id).unwrap().name.clone(),
                        object: zipzi_contract::document::SceneCreate::Offscreen,
                        part_id: Some(id.into()),
                        parent_id: None,
                        before: None,
                        deformation_before: None,
                    },
                    Default::default(),
                    &Default::default(),
                )?;
            }
        } else if let Some(os) = original {
            edit.edit_scene(
                zipzi_contract::document::SceneEdit::Delete {
                    ids: vec![os.id.clone()],
                    scope: zipzi_contract::document::SceneCopyScope::Selected,
                },
                Default::default(),
                &Default::default(),
            )?;
        }
        return Ok(());
    }
    let original = original.ok_or_else(|| anyhow::anyhow!("Enable offscreen drawing first"))?;
    let mut next = original.clone();
    if let Some(V::Bool(enabled)) = patch.changes.get(&COMPOSITE_VISIBLE.key) {
        next.enabled = *enabled;
    }
    if let Some(V::References(masks)) = patch.changes.get(&MASKS.key) {
        next.masks.clone_from(masks);
    }
    if let Some(V::Bool(inverted)) = patch.changes.get(&INVERTED_MASK.key) {
        next.flags = (next.flags & !8) | if *inverted { 8 } else { 0 };
    }
    if patch.changes.contains_key(&COLOR_BLEND.key) || patch.changes.contains_key(&ALPHA_BLEND.key)
    {
        let (old_color, old_alpha) = super::mesh::packed_blend_names(original.blend_mode);
        let color = patch
            .changes
            .get(&COLOR_BLEND.key)
            .map_or(old_color, V::text);
        let alpha = patch
            .changes
            .get(&ALPHA_BLEND.key)
            .map_or(old_alpha, V::text);
        let (mode, raw) = super::mesh::blend_settings(&color, &alpha)?;
        let packed = raw.unwrap_or(match mode {
            zipzi_core::BlendMode::Normal => 0,
            zipzi_core::BlendMode::Additive => 1,
            zipzi_core::BlendMode::Multiplicative => 2,
        });
        next.blend_mode = (next.blend_mode & !0xffff) | packed;
    }
    if patch
        .changes
        .keys()
        .any(|key| [OPACITY.key, MULTIPLY.key, SCREEN.key].contains(key))
    {
        ensure!(
            patch.scope.shape_editable(),
            "Select a stored keyform or return BlendShapes to their base shape"
        );
        let (slot, count) = slot(&model, id, &patch.scope)?;
        ensure!(
            count.is_none() || matches!(patch.scope, PropertyScope::OffscreenKeyform { .. }),
            "Select an Offscreen sample"
        );
        let index = next
            .keyform_index(slot, count)
            .map_err(|s| anyhow::anyhow!("{}: {}", s.code, s.message))?;
        let mut form =
            index
                .map(|i| next.keyforms[i].clone())
                .unwrap_or(zipzi_core::OffscreenKeyform {
                    opacity: 1.,
                    ..Default::default()
                });
        if let Some(V::Float(opacity)) = patch.changes.get(&OPACITY.key) {
            form.opacity = *opacity;
        }
        if let Some(V::Color(multiply)) = patch.changes.get(&MULTIPLY.key) {
            form.multiply = Some(*multiply);
        }
        if let Some(V::Color(screen)) = patch.changes.get(&SCREEN.key) {
            form.screen = Some(*screen);
        }
        if let Some(count) = count {
            // A source keyform may serve several Part slots. Detach only the
            // edited slot; other forms and negative neutral sentinels survive.
            if next.part_keyform_indices.is_empty() {
                next.part_keyform_indices = vec![-1; count];
            }
            if let Some(index) = index.filter(|index| {
                next.part_keyform_indices
                    .iter()
                    .filter(|&&i| i == *index as i32)
                    .count()
                    == 1
            }) {
                next.keyforms[index] = form;
            } else {
                next.part_keyform_indices[slot] = next.keyforms.len() as i32;
                next.keyforms.push(form);
            }
        } else if let Some(index) = index {
            next.keyforms[index] = form;
        } else {
            next.part_keyform_indices = vec![next.keyforms.len() as i32];
            next.keyforms.push(form);
        }
    }
    if next != *original {
        edit.replace_offscreen(next)?;
    }
    Ok(())
}
