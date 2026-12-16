//! Deformer authoring properties. Identity, storage and editing policy live together.
use super::PreviewRefresh::Panels;
use super::PropertyValue as V;
use super::PropertyWrite::FromBaseline;
use super::{PropertyEffect, PropertyScope, PropertySpec, PropertyType, PropertyValues};
use crate::ObjectKind;
use crate::PanelKind::Keyforms;
use anyhow::{Result, anyhow, bail, ensure};
use zipzi_contract::document::{SceneContentEdit, SceneEdit, SceneField, SceneFieldValue};
use zipzi_core::state::DocumentState;
use zipzi_core::{
    Appearance, RotationPose, SceneBinding, SceneKeyform, SceneTrack, SceneTrackEvaluation,
    Transform, TransformKind, WarpBezierEditMode, WarpBezierGrid,
};

pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Deformer, "name", "name", PropertyType::Text);
pub const RUNTIME_ID: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "runtime_id",
    "runtime_id",
    PropertyType::Text,
)
.trimmed();
pub const ENABLED: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "enabled",
    "enabled",
    PropertyType::Bool,
);

pub const KIND: PropertySpec =
    PropertySpec::new(ObjectKind::Deformer, "kind", "kind", PropertyType::Text).readonly();
pub const PART: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "part_id",
    "part_id",
    PropertyType::Text,
)
.allow_empty();
pub const PARENT: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "parent_id",
    "parent_id",
    PropertyType::Text,
)
.allow_empty();
const GRID_PREVIEW: super::PropertyKey = super::PropertyKey::new(ObjectKind::Deformer, "columns");
const BEZIER_PREVIEW: super::PropertyKey =
    super::PropertyKey::new(ObjectKind::Deformer, "bezier_columns");

pub const COLUMNS: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "columns",
    "warp.columns",
    PropertyType::Integer,
)
.range(1., 64., 1.)
.grouped("warp_grid")
.preview_group(GRID_PREVIEW)
.preview(FromBaseline, PropertyEffect::Structure, Panels(&[Keyforms]));
pub const ROWS: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "rows",
    "warp.rows",
    PropertyType::Integer,
)
.range(1., 64., 1.)
.grouped("warp_grid")
.preview_group(GRID_PREVIEW)
.preview(FromBaseline, PropertyEffect::Structure, Panels(&[Keyforms]));
pub const QUAD: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "quad",
    "warp.quad",
    PropertyType::Bool,
)
.grouped("warp_grid")
.preview_group(GRID_PREVIEW)
.preview(FromBaseline, PropertyEffect::Structure, Panels(&[Keyforms]));
pub const BEZIER_COLUMNS: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "bezier_columns",
    "warp.bezier_columns",
    PropertyType::Integer,
)
.range(1., 32., 1.)
.grouped("warp_bezier_grid")
.preview_group(BEZIER_PREVIEW)
.preview(FromBaseline, PropertyEffect::Structure, Panels(&[Keyforms]));
pub const BEZIER_ROWS: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "bezier_rows",
    "warp.bezier_rows",
    PropertyType::Integer,
)
.range(1., 32., 1.)
.grouped("warp_bezier_grid")
.preview_group(BEZIER_PREVIEW)
.preview(FromBaseline, PropertyEffect::Structure, Panels(&[Keyforms]));
pub const AUTO_REFORM: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "auto_reform",
    "warp_authoring.auto_reform",
    PropertyType::Bool,
)
.grouped("warp_authoring");
pub const EDIT_MODE: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "bezier_edit_mode",
    "warp_authoring.edit_mode",
    PropertyType::Text,
)
.grouped("warp_authoring");
pub const ORIGINAL_AUTO: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "original_auto_update",
    "original_shape.auto_update",
    PropertyType::Bool,
);
pub const OPACITY: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "opacity",
    "appearance.opacity",
    PropertyType::Float,
)
.range(0., f32::MAX as f64, 0.01)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const MULTIPLY: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "multiply",
    "appearance.multiply",
    PropertyType::Color,
)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const SCREEN: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "screen",
    "appearance.screen",
    PropertyType::Color,
)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);

pub const ORIGIN_X: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "origin_x",
    "rotation.pose.origin.x",
    PropertyType::Double,
)
.range(-f64::MAX, f64::MAX, 0.1)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const ORIGIN_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "origin_y",
    "rotation.pose.origin.y",
    PropertyType::Double,
)
.range(-f64::MAX, f64::MAX, 0.1)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const ANGLE: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "angle",
    "rotation.pose.angle",
    PropertyType::Float,
)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
pub const SCALE: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "scale",
    "rotation.pose.scale",
    PropertyType::Float,
)
.range(-(f32::MAX as f64), f32::MAX as f64, 0.01)
.keyframed()
.preview(
    FromBaseline,
    PropertyEffect::Properties,
    Panels(&[Keyforms]),
);
/// Persistent Editor display length, independent of deformation keyforms.
pub const BONE_LENGTH: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "bone_length",
    "rotation.bone_length",
    PropertyType::Float,
)
.range(0.001, f32::MAX as f64, 1.)
.preview(FromBaseline, PropertyEffect::Properties, Panels(&[]));
pub const REFLECT_X: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "reflect_x",
    "rotation.pose.reflect_x",
    PropertyType::Bool,
)
.keyframed();
pub const REFLECT_Y: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "reflect_y",
    "rotation.pose.reflect_y",
    PropertyType::Bool,
)
.keyframed();
pub const BASE_ANGLE: PropertySpec = PropertySpec::new(
    ObjectKind::Deformer,
    "base_angle",
    "rotation.base_angle",
    PropertyType::Float,
)
.preview(FromBaseline, PropertyEffect::Properties, Panels(&[]));

pub const FIELDS: &[PropertySpec] = &[
    NAME,
    RUNTIME_ID,
    ENABLED,
    KIND,
    OPACITY,
    MULTIPLY,
    SCREEN,
    ORIGIN_X,
    ORIGIN_Y,
    ANGLE,
    SCALE,
    BONE_LENGTH,
    REFLECT_X,
    REFLECT_Y,
    BASE_ANGLE,
    PART,
    PARENT,
    COLUMNS,
    ROWS,
    QUAD,
    BEZIER_COLUMNS,
    BEZIER_ROWS,
    AUTO_REFORM,
    EDIT_MODE,
    ORIGINAL_AUTO,
];

pub(crate) fn keyform<'a>(
    model: &'a zipzi_core::state::DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<Option<(&'a SceneBinding, usize)>> {
    let PropertyScope::DeformerKeyform { binding, samples } = scope else {
        return Ok(None);
    };
    let binding = model
        .binding_for_scene(id)
        .filter(|b| b.id == *binding)
        .ok_or_else(|| anyhow::anyhow!("Deformer binding changed"))?;
    let slot = (0..binding.track.len())
        .find(|&i| {
            let ids = binding.track.sample_ids(i);
            ids.len() == samples.len() && ids.iter().all(|id| samples.contains(id))
        })
        .ok_or_else(|| anyhow::anyhow!("Keyform no longer exists"))?;
    Ok(Some((binding, slot)))
}

fn controller_grid(transform: &Transform) -> WarpBezierGrid {
    transform
        .warp_authoring
        .as_ref()
        .and_then(|settings| settings.bezier_grid)
        .or_else(|| {
            let grid = transform.warp()?.bezier.as_ref()?;
            Some(WarpBezierGrid {
                rows: grid.rows,
                columns: grid.columns,
            })
        })
        .unwrap_or(WarpBezierGrid {
            rows: 1,
            columns: 1,
        })
}

fn edit_mode_name(mode: WarpBezierEditMode) -> &'static str {
    match mode {
        WarpBezierEditMode::Local => "local",
        WarpBezierEditMode::SmoothLocal => "smooth_local",
        WarpBezierEditMode::SmoothGlobal => "smooth_global",
        WarpBezierEditMode::PreserveStructure => "preserve_structure",
    }
}

pub(crate) fn values(
    model: &DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<PropertyValues> {
    let transform = model
        .transform(id)
        .ok_or_else(|| anyhow!("Deformer no longer exists"))?;
    let sample = keyform(model, id, scope)?.map(|(binding, slot)| binding.track.sample(slot));
    let appearance = sample
        .as_ref()
        .map_or(transform.appearance, |sample| sample.appearance);
    let kind = match transform.kind() {
        TransformKind::Warp => "warp",
        TransformKind::Rotation => "rotation",
    };
    let mut values: PropertyValues = [
        (NAME.key, V::Text(transform.name.clone())),
        (RUNTIME_ID.key, V::Text(transform.runtime_id.clone())),
        (ENABLED.key, V::Bool(transform.enabled)),
        (KIND.key, V::Text(kind.into())),
        (PART.key, V::Text(transform.part().into())),
        (PARENT.key, V::Text(transform.parent().into())),
        (
            ORIGINAL_AUTO.key,
            V::Bool(
                transform
                    .original_shape
                    .as_ref()
                    .is_none_or(|shape| shape.auto_update),
            ),
        ),
        (OPACITY.key, V::Float(appearance.opacity)),
        (MULTIPLY.key, V::Color(appearance.multiply)),
        (SCREEN.key, V::Color(appearance.screen)),
    ]
    .into();
    if let Some(warp) = transform.warp() {
        let grid = controller_grid(transform);
        let settings = transform
            .warp_authoring
            .as_ref()
            .cloned()
            .unwrap_or_default();
        values.extend([
            (COLUMNS.key, V::Integer(warp.columns.into())),
            (ROWS.key, V::Integer(warp.rows.into())),
            (QUAD.key, V::Bool(warp.quad)),
            (BEZIER_COLUMNS.key, V::Integer(grid.columns.into())),
            (BEZIER_ROWS.key, V::Integer(grid.rows.into())),
            (AUTO_REFORM.key, V::Bool(settings.auto_reform)),
            (
                EDIT_MODE.key,
                V::Text(edit_mode_name(settings.edit_mode).into()),
            ),
        ]);
    }
    if let Some(rotation) = transform.rotation() {
        let pose = sample
            .as_ref()
            .map_or(rotation.pose, |sample| sample.rotation);
        let length = model
            .editor_state()
            .rotation_bone_lengths
            .get(id)
            .copied()
            .unwrap_or(crate::deformer::ROTATION_BONE_LENGTH);
        values.extend([
            (ORIGIN_X.key, V::Double(pose.origin.x)),
            (ORIGIN_Y.key, V::Double(pose.origin.y)),
            (ANGLE.key, V::Float(pose.angle)),
            (SCALE.key, V::Float(pose.scale)),
            (BONE_LENGTH.key, V::Float(length)),
            (REFLECT_X.key, V::Bool(pose.reflect_x)),
            (REFLECT_Y.key, V::Bool(pose.reflect_y)),
            (BASE_ANGLE.key, V::Float(rotation.base_angle)),
        ]);
    }
    Ok(values)
}

pub(crate) enum Edit {
    DisplayLength(f32),
    Label(String),
    Content(SceneContentEdit),
    Fields(Fields),
}

#[derive(Default)]
pub(crate) struct Fields {
    name: Option<String>,
    runtime_id: Option<String>,
    enabled: Option<bool>,
    base_angle: Option<f32>,
    appearance: Option<Appearance>,
    pose: Option<RotationPose>,
    keyform: Option<(String, SceneKeyform)>,
}

pub(crate) fn plan(model: &DocumentState, id: &str, patch: &super::PropertyPatch) -> Result<Edit> {
    let changes = &patch.changes;
    if let Some(V::Float(length)) = changes.get(&BONE_LENGTH.key) {
        ensure!(
            changes.len() == 1,
            "Bone display length must be edited independently"
        );
        return Ok(Edit::DisplayLength(*length));
    }
    if let Some(V::Bool(enabled)) = changes.get(&ORIGINAL_AUTO.key) {
        ensure!(
            changes.len() == 1,
            "Original shape policy must be edited independently"
        );
        return Ok(Edit::Content(SceneContentEdit::DeformerOriginal {
            transform_id: id.into(),
            target: zipzi_contract::document::ShapeTarget::Base,
            action: zipzi_core::DeformerOriginalAction::AutoUpdate { enabled: *enabled },
            context: Default::default(),
        }));
    }
    if changes.len() == 1
        && let Some(V::Text(name)) = changes.get(&NAME.key)
    {
        return Ok(Edit::Label(name.clone()));
    }
    let transform = model
        .transform(id)
        .ok_or_else(|| anyhow!("Deformer no longer exists"))?;
    let authoring = [
        BEZIER_COLUMNS.key,
        BEZIER_ROWS.key,
        AUTO_REFORM.key,
        EDIT_MODE.key,
    ];
    if changes.keys().any(|key| authoring.contains(key)) {
        ensure!(
            changes.keys().all(|key| authoring.contains(key)),
            "Warp editing settings must be independent"
        );
        let mut settings = transform.warp_authoring.clone().unwrap_or_default();
        let mut grid = controller_grid(transform);
        if let Some(V::Integer(rows)) = changes.get(&BEZIER_ROWS.key) {
            grid.rows = u32::try_from(*rows)?;
            settings.bezier_grid = Some(grid);
        }
        if let Some(V::Integer(columns)) = changes.get(&BEZIER_COLUMNS.key) {
            grid.columns = u32::try_from(*columns)?;
            settings.bezier_grid = Some(grid);
        }
        if let Some(V::Bool(auto_reform)) = changes.get(&AUTO_REFORM.key) {
            settings.auto_reform = *auto_reform;
        }
        if let Some(V::Text(mode)) = changes.get(&EDIT_MODE.key) {
            settings.edit_mode = match mode.as_str() {
                "local" => WarpBezierEditMode::Local,
                "smooth_local" => WarpBezierEditMode::SmoothLocal,
                "smooth_global" => WarpBezierEditMode::SmoothGlobal,
                "preserve_structure" => WarpBezierEditMode::PreserveStructure,
                _ => bail!("Unknown Warp editing mode: {mode}"),
            };
        }
        return Ok(Edit::Content(SceneContentEdit::WarpAuthoring {
            transform_id: id.into(),
            settings,
        }));
    }
    let grid = [COLUMNS.key, ROWS.key, QUAD.key];
    if changes.keys().any(|key| grid.contains(key)) {
        ensure!(
            changes.keys().all(|key| grid.contains(key)),
            "Warp grid changes must be independent"
        );
        let warp = transform
            .warp()
            .ok_or_else(|| anyhow!("Not a Warp deformer"))?;
        let rows = match changes.get(&ROWS.key) {
            Some(V::Integer(rows)) => u32::try_from(*rows)?,
            _ => warp.rows,
        };
        let columns = match changes.get(&COLUMNS.key) {
            Some(V::Integer(columns)) => u32::try_from(*columns)?,
            _ => warp.columns,
        };
        let quad = match changes.get(&QUAD.key) {
            Some(V::Bool(quad)) => *quad,
            _ => warp.quad,
        };
        return Ok(Edit::Content(SceneContentEdit::ResizeWarp {
            transform_id: id.into(),
            rows,
            columns,
            quad,
        }));
    }

    let shape = if changes
        .keys()
        .any(|key| super::property_spec(*key).is_some_and(|spec| spec.keyframed))
    {
        keyform_for_edit(model, id, &patch.scope)?
    } else {
        None
    };
    let sample = shape.map(|(binding, slot)| binding.track.sample(slot));
    let mut appearance = sample
        .as_ref()
        .map_or(transform.appearance, |sample| sample.appearance);
    let mut pose = sample
        .as_ref()
        .map(|sample| sample.rotation)
        .or_else(|| transform.rotation().map(|rotation| rotation.pose))
        .unwrap_or_default();
    let mut fields = Fields::default();
    let mut appearance_changed = false;
    let mut pose_changed = false;
    for (&key, value) in changes {
        match value {
            V::Text(name) if key == NAME.key => fields.name = Some(name.clone()),
            V::Text(id) if key == RUNTIME_ID.key => fields.runtime_id = Some(id.clone()),
            V::Bool(enabled) if key == ENABLED.key => fields.enabled = Some(*enabled),
            V::Float(angle) if key == BASE_ANGLE.key => fields.base_angle = Some(*angle),
            V::Text(_) if key == PART.key => {} // Organization applies its own candidate.
            V::Float(value) if key == OPACITY.key => {
                appearance.opacity = *value;
                appearance_changed = true;
            }
            V::Color(value) if key == MULTIPLY.key => {
                appearance.multiply = *value;
                appearance_changed = true;
            }
            V::Color(value) if key == SCREEN.key => {
                appearance.screen = *value;
                appearance_changed = true;
            }
            V::Double(value) if key == ORIGIN_X.key => {
                pose.origin.x = *value;
                pose_changed = true;
            }
            V::Double(value) if key == ORIGIN_Y.key => {
                pose.origin.y = *value;
                pose_changed = true;
            }
            V::Float(value) if key == ANGLE.key => {
                pose.angle = *value;
                pose_changed = true;
            }
            V::Float(value) if key == SCALE.key => {
                ensure!(*value != 0., "Rotation scale must be nonzero");
                pose.scale = *value;
                pose_changed = true;
            }
            V::Bool(value) if key == REFLECT_X.key => {
                pose.reflect_x = *value;
                pose_changed = true;
            }
            V::Bool(value) if key == REFLECT_Y.key => {
                pose.reflect_y = *value;
                pose_changed = true;
            }
            _ => bail!("Unsupported deformer property: {}", key.name()),
        }
    }
    if let Some((binding, slot)) = shape {
        let form = match &binding.track {
            SceneTrack::Warp { keyforms, .. } => {
                let mut form = keyforms[slot].clone();
                form.appearance = appearance;
                SceneKeyform::Warp(form)
            }
            SceneTrack::Rotation { keyforms, .. } => {
                let mut form = keyforms[slot].clone();
                form.appearance = appearance;
                form.rotation = pose;
                SceneKeyform::Rotation(form)
            }
            _ => bail!("Not a deformer binding"),
        };
        fields.keyform = Some((binding.id.clone(), form));
    } else {
        fields.appearance = appearance_changed.then_some(appearance);
        fields.pose = pose_changed.then_some(pose);
    }
    Ok(Edit::Fields(fields))
}

pub(crate) fn apply(edit: &mut zipzi_sdk::Commands<'_>, id: &str, plan: Edit) -> Result<()> {
    match plan {
        Edit::DisplayLength(length) => {
            let mut state = edit.read_document()?.editor_state().clone();
            state.rotation_bone_lengths.insert(id.into(), length);
            edit.replace_editor_state(state)?;
        }
        Edit::Label(name) => {
            let expected = edit
                .read_document()?
                .scene_field(id, SceneField::Label)
                .map_err(|status| anyhow!("{}: {}", status.code, status.message))?;
            edit.edit_scene(
                SceneEdit::Patch {
                    id: id.into(),
                    expected,
                    value: SceneFieldValue::Label(name),
                    clear_glue_pairs: false,
                },
                Default::default(),
                &Default::default(),
            )?;
        }
        Edit::Content(intent) => {
            edit.edit_scene_content(intent, Default::default(), &Default::default())?;
        }
        Edit::Fields(fields) => {
            let model = edit.read_document()?;
            let original = model
                .transform(id)
                .ok_or_else(|| anyhow!("Deformer no longer exists"))?;
            let mut next = original.clone();
            if let Some(name) = fields.name {
                next.name = name;
            }
            if let Some(id) = fields.runtime_id {
                next.runtime_id = id;
            }
            if let Some(enabled) = fields.enabled {
                next.enabled = enabled;
            }
            if let Some(appearance) = fields.appearance {
                next.appearance = appearance;
            }
            if let Some(rotation) = next.rotation_mut() {
                if let Some(angle) = fields.base_angle {
                    rotation.base_angle = angle;
                }
                if let Some(pose) = fields.pose {
                    rotation.pose = pose;
                }
            }
            if let Some((binding, form)) = fields.keyform {
                edit.set_scene_keyform(&binding, form)?;
            }
            if &next != original {
                edit.replace_transform(next)?;
            }
        }
    }
    Ok(())
}

fn keyform_for_edit<'a>(
    model: &'a zipzi_core::state::DocumentState,
    id: &str,
    scope: &PropertyScope,
) -> Result<Option<(&'a SceneBinding, usize)>> {
    ensure!(
        scope.shape_editable(),
        "Select a stored keyform or return BlendShapes to their base shape"
    );
    keyform(model, id, scope)
}
