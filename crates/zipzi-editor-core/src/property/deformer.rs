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
use zipzi_core::{Appearance, SceneKeyform, Transform, WarpBezierEditMode, WarpBezierGrid};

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

pub const FIELDS: &[PropertySpec] = &[
    NAME,
    RUNTIME_ID,
    ENABLED,
    OPACITY,
    MULTIPLY,
    SCREEN,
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

fn controller_grid(transform: &Transform) -> WarpBezierGrid {
    transform
        .warp_authoring
        .as_ref()
        .and_then(|settings| settings.bezier_grid)
        .or_else(|| {
            let grid = transform.warp.bezier.as_ref()?;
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
    let mut appearance = transform.appearance;
    scope.read_groups(model, id, |s, i| {
        appearance = s.appearance(i, appearance);
        Ok(())
    })?;
    let mut values: PropertyValues = [
        (NAME.key, V::Text(transform.name.clone())),
        (RUNTIME_ID.key, V::Text(transform.runtime_id.clone())),
        (ENABLED.key, V::Bool(transform.enabled)),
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
    let warp = &transform.warp;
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
    Ok(values)
}

pub(crate) enum Edit {
    Label(String),
    Content(SceneContentEdit),
    Fields(Fields),
}

#[derive(Default)]
pub(crate) struct Fields {
    name: Option<String>,
    runtime_id: Option<String>,
    enabled: Option<bool>,
    appearance: Option<Appearance>,
    forms: Vec<(String, SceneKeyform)>,
}

pub(crate) fn plan(model: &DocumentState, id: &str, patch: &super::PropertyPatch) -> Result<Edit> {
    let changes = &patch.changes;
    if let Some(V::Bool(enabled)) = changes.get(&ORIGINAL_AUTO.key) {
        ensure!(
            changes.len() == 1,
            "Original shape policy must be edited independently"
        );
        return Ok(Edit::Content(SceneContentEdit::DeformerOriginal {
            transform_id: id.into(),
            target: zipzi_contract::document::OriginalShapeTarget::Base,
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
        let warp = &transform.warp;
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

    let mut appearance = transform.appearance;
    let mut fields = Fields::default();
    for (&key, value) in changes {
        match value {
            V::Text(name) if key == NAME.key => fields.name = Some(name.clone()),
            V::Text(id) if key == RUNTIME_ID.key => fields.runtime_id = Some(id.clone()),
            V::Bool(enabled) if key == ENABLED.key => fields.enabled = Some(*enabled),
            V::Text(_) if key == PART.key => {} // Organization applies its own candidate.
            V::Float(value) if key == OPACITY.key => {
                appearance.opacity = *value;
            }
            V::Color(value) if key == MULTIPLY.key => {
                appearance.multiply = *value;
            }
            V::Color(value) if key == SCREEN.key => {
                appearance.screen = *value;
            }
            _ => bail!("Unsupported deformer property: {}", key.name()),
        }
    }
    let mut setup = transform.appearance;
    for channel in zipzi_core::document::MeshAppearanceChannel::ALL {
        if !color_changed(patch, channel, OPACITY, MULTIPLY, SCREEN) {
            continue;
        }
        let value = channel.get(appearance);
        let key = zipzi_core::function::PropertyKey::WarpAppearance {
            deformer: id.to_owned(),
            channel,
        };
        if !patch.scope.stage(
            &mut fields.forms,
            key,
            zipzi_core::ShapeValue::Scalar { value },
        )? {
            channel.set(&mut setup, value);
        }
    }
    fields.appearance = (setup != transform.appearance).then_some(setup);
    Ok(Edit::Fields(fields))
}

pub(crate) fn apply(edit: &mut zipzi_sdk::Commands<'_>, id: &str, plan: Edit) -> Result<()> {
    match plan {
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
            for (binding, form) in fields.forms {
                edit.set_scene_keyform(&binding, form)?;
            }
            if &next != original {
                edit.replace_transform(next)?;
            }
        }
    }
    Ok(())
}

/// A color picker supplies an RGB triplet. Compare it with the press value
/// so that untouched components do not acquire keys on unrelated axes.
pub(super) fn color_changed(
    patch: &super::PropertyPatch,
    channel: zipzi_core::document::MeshAppearanceChannel,
    opacity: PropertySpec,
    multiply: PropertySpec,
    screen: PropertySpec,
) -> bool {
    let (key, i) = match channel as usize {
        0 => return patch.changes.contains_key(&opacity.key),
        i @ 1..=3 => (multiply.key, i - 1),
        i => (screen.key, i - 4),
    };
    match (patch.expected.get(&key), patch.changes.get(&key)) {
        (Some(V::Color(before)), Some(V::Color(after))) => before[i] != after[i],
        (_, Some(V::Color(_))) => true,
        _ => false,
    }
}
