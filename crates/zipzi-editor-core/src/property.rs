//! Typed inspector bindings. Presentation configuration lives in the editor;
//! these capabilities also guard every domain write.
//! Add fields in the corresponding object module and reference those descriptors
//! from its UI provider. Keys are object-scoped; paths and policies are local.
use crate::{DocumentId, EditingContextToken, ObjectKind, ObjectRef};
use anyhow::{Result, bail, ensure};
use serde_json::Value;
use std::collections::BTreeMap;

/// An object-scoped field identity. Storage paths belong to the descriptor,
/// never to the key. Keys are cheap to copy into drafts, controls and edit tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PropertyKey {
    object: ObjectKind,
    name: &'static str,
    index: Option<usize>,
    entity: Option<uuid::Uuid>,
}
impl PropertyKey {
    pub(crate) fn is_display_color(self) -> bool {
        self.name == display_color::PATH
    }
    pub fn is_mesh_appearance(self) -> bool {
        [mesh::OPACITY.key, mesh::MULTIPLY.key, mesh::SCREEN.key].contains(&self)
    }
    pub const fn new(object: ObjectKind, name: &'static str) -> Self {
        Self {
            object,
            name,
            index: None,
            entity: None,
        }
    }
    /// Array element identity for providers with repeated fields.
    pub const fn at(mut self, index: usize) -> Self {
        self.index = Some(index);
        self
    }
    pub fn for_entity(mut self, id: &str) -> Self {
        self.entity = Some(uuid::Uuid::parse_str(id).expect("stable entity UUID"));
        self.index = None;
        self
    }
    pub fn entity_id(self) -> Option<String> {
        self.entity.map(|id| id.to_string())
    }
    pub const fn index(self) -> Option<usize> {
        self.index
    }
    pub fn identity(self) -> String {
        if let Some(id) = self.entity {
            return format!("{}-{id}", self.name);
        }
        self.index
            .map_or_else(|| self.name.to_owned(), |i| format!("{}-{i}", self.name))
    }
    pub const fn name(self) -> &'static str {
        self.name
    }
    pub const fn object_kind(self) -> ObjectKind {
        self.object
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyType {
    Text,
    Bool,
    Integer,
    Float,
    Double,
    OptionalFloat,
    Color,
    DisplayColor,
    References,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PropertyValue {
    Text(String),
    Bool(bool),
    Integer(i64),
    Float(f32),
    Double(f64),
    OptionalFloat(Option<f32>),
    Color([f32; 3]),
    DisplayColor(Option<[u8; 3]>),
    References(Vec<String>),
}
impl PropertyValue {
    pub fn json(&self) -> Value {
        match self {
            Self::Text(v) => Value::from(v.clone()),
            Self::Bool(v) => Value::from(*v),
            Self::Integer(v) => Value::from(*v),
            Self::Float(v) => serde_json::json!(v),
            Self::Double(v) => serde_json::json!(v),
            Self::OptionalFloat(v) => serde_json::json!(v),
            Self::Color(v) => serde_json::json!(v),
            Self::DisplayColor(v) => serde_json::json!(v),
            Self::References(v) => serde_json::json!(v),
        }
    }
    pub fn text(&self) -> String {
        match self {
            Self::Text(v) => v.clone(),
            Self::Bool(v) => v.to_string(),
            Self::Integer(v) => v.to_string(),
            Self::Float(v) => v.to_string(),
            Self::Double(v) => v.to_string(),
            Self::OptionalFloat(v) => v.map_or_else(String::new, |v| v.to_string()),
            Self::Color(v) => format!(
                "#{:02X}{:02X}{:02X}",
                (v[0] * 255.).round() as u8,
                (v[1] * 255.).round() as u8,
                (v[2] * 255.).round() as u8
            ),
            Self::References(v) => serde_json::to_string(v).unwrap(),
            Self::DisplayColor(v) => {
                v.map_or_else(String::new, |[r, g, b]| format!("#{r:02X}{g:02X}{b:02X}"))
            }
        }
    }
    pub fn number(&self) -> Option<f64> {
        match self {
            Self::Integer(v) => Some(*v as f64),
            Self::Float(v) | Self::OptionalFloat(Some(v)) => Some(f64::from(*v)),
            Self::Double(v) => Some(*v),
            _ => None,
        }
    }
}

/// Each continuous inspector edit has an owned candidate and explicit consumers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyPreview {
    Object(PropertyWrite, PreviewRefresh),
    Timeline,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyWrite {
    FromBaseline,
    DisplayColor,
    BoneKeyformPose,
    KeepBoneChildren,
    ScalarPatch,
    MotionRegistration,
    ExpressionEntry,
    Physics,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewRefresh {
    /// Refresh the viewport and these additional panels when visible.
    Panels(&'static [crate::PanelKind]),
    /// The selected keyform and bone tree icons have distinct consumers.
    Bone,
    DisplayColor,
}

/// Effects on editor structural projections. Core edits independently own
/// runtime evaluation invalidation. The default rebuilds editor structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PropertyEffect {
    Structure,
    Properties,
    DrawOrder,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PropertyMotionChannel {
    Bone(zipzi_core::skeleton::BoneChannel),
    Constraint(zipzi_core::skeleton::ConstraintChannel),
    Parameter,
    PartOpacity,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropertySpec {
    pub key: PropertyKey,
    pub path: &'static str,
    pub value_type: PropertyType,
    group: Option<&'static str>,
    trim_text: bool,
    allow_empty: bool,
    pub(crate) effect: PropertyEffect,
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub preview: Option<PropertyPreview>,
    pub(crate) motion: Option<PropertyMotionChannel>,
    preview_group: Option<PropertyKey>,
    scalar_write: bool,
    pub readonly: bool,
    pub keyframed: bool,
    indexed: bool,
}
impl PropertySpec {
    pub const fn new(
        object: ObjectKind,
        name: &'static str,
        path: &'static str,
        value_type: PropertyType,
    ) -> Self {
        Self {
            key: PropertyKey::new(object, name),
            path,
            value_type,
            group: None,
            trim_text: false,
            allow_empty: false,
            effect: PropertyEffect::Structure,
            min: -(f32::MAX as f64),
            max: f32::MAX as f64,
            step: 0.1,
            preview: None,
            motion: None,
            preview_group: None,
            scalar_write: false,
            readonly: false,
            keyframed: false,
            indexed: false,
        }
    }
    pub(crate) const fn motion_channel(mut self, channel: PropertyMotionChannel) -> Self {
        self.motion = Some(channel);
        self
    }

    /// Descriptor for repeated fields; the concrete key carries its element index.
    pub const fn indexed(mut self) -> Self {
        self.indexed = true;
        self
    }
    pub(crate) fn accepts(&self, key: PropertyKey) -> bool {
        self.key == key
            || (self.indexed
                && (key.index.is_some() || key.entity.is_some())
                && self.key.object == key.object
                && self.key.name == key.name)
    }
    pub const fn range(mut self, min: f64, max: f64, step: f64) -> Self {
        self.min = min;
        self.max = max;
        self.step = step;
        self
    }
    pub const fn grouped(mut self, group: &'static str) -> Self {
        self.group = Some(group);
        self
    }
    pub(crate) const fn preview_group(mut self, owner: PropertyKey) -> Self {
        self.preview_group = Some(owner);
        self
    }
    pub(crate) const fn preview(
        mut self,
        write: PropertyWrite,
        effect: PropertyEffect,
        refresh: PreviewRefresh,
    ) -> Self {
        self.effect = effect;
        self.scalar_write = matches!(write, PropertyWrite::ScalarPatch);
        self.preview = Some(PropertyPreview::Object(write, refresh));
        self
    }
    const fn scalar_preview(self, effect: PropertyEffect, refresh: PreviewRefresh) -> Self {
        self.preview(PropertyWrite::ScalarPatch, effect, refresh)
    }
    pub const fn timeline_preview(mut self) -> Self {
        self.preview = Some(PropertyPreview::Timeline);
        self
    }

    fn preview_write(self) -> Option<PropertyWrite> {
        match self.preview? {
            PropertyPreview::Object(write, _) => Some(write),
            PropertyPreview::Timeline => None,
        }
    }
    pub const fn readonly(mut self) -> Self {
        self.readonly = true;
        self
    }
    pub const fn keyframed(mut self) -> Self {
        self.keyframed = true;
        self
    }
    pub const fn trimmed(mut self) -> Self {
        self.trim_text = true;
        self
    }
    pub const fn allow_empty(mut self) -> Self {
        self.allow_empty = true;
        self
    }
    pub(crate) const fn affects(mut self, effect: PropertyEffect) -> Self {
        self.effect = effect;
        self
    }
    pub fn same_group(&self, other: &Self) -> bool {
        self.key == other.key
            || (self.key.object == other.key.object
                && self.group.is_some()
                && self.group == other.group
                && self.key.entity == other.key.entity)
    }
    /// Read persisted data without imposing editing-only range restrictions.
    pub fn read(&self, payload: &Value) -> Result<PropertyValue> {
        let value = self.path.split('.').fold(payload, |value, key| &value[key]);
        if let (PropertyType::Text, Value::String(text)) = (self.value_type, value) {
            return Ok(PropertyValue::Text(text.clone()));
        }
        let mut reader = *self;
        reader.min = f64::NEG_INFINITY;
        reader.max = f64::INFINITY;
        reader.decode(value)
    }
    pub fn write(&self, payload: &mut Value, value: &PropertyValue) -> Result<()> {
        self.validate(value)?;
        let mut field = payload;
        for key in self.path.split('.') {
            field = field
                .get_mut(key)
                .ok_or_else(|| anyhow::anyhow!("Missing property field: {}", self.path))?;
        }
        *field = value.json();
        Ok(())
    }
    pub fn parse(&self, raw: &str) -> Result<PropertyValue> {
        let value = match self.value_type {
            PropertyType::Text => PropertyValue::Text(if self.trim_text {
                raw.trim().to_owned()
            } else {
                raw.to_owned()
            }),
            PropertyType::Bool => PropertyValue::Bool(raw.parse()?),
            PropertyType::Color | PropertyType::DisplayColor => {
                let hex = raw.trim().strip_prefix('#').unwrap_or(raw.trim());
                ensure!(
                    hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
                    "Enter a color as #RRGGBB"
                );
                let color = u32::from_str_radix(hex, 16)?;
                let [_, r, g, b] = color.to_be_bytes();
                if self.value_type == PropertyType::DisplayColor {
                    PropertyValue::DisplayColor(Some([r, g, b]))
                } else {
                    PropertyValue::Color([r, g, b].map(|v| f32::from(v) / 255.))
                }
            }
            PropertyType::References => PropertyValue::References(serde_json::from_str(raw)?),
            PropertyType::Integer => PropertyValue::Integer(raw.trim().parse()?),
            PropertyType::Double => PropertyValue::Double(raw.trim().parse()?),
            PropertyType::Float | PropertyType::OptionalFloat => {
                let number: f32 = raw.trim().parse()?;
                ensure!(number.is_finite(), "Enter a finite number");
                if self.value_type == PropertyType::OptionalFloat {
                    PropertyValue::OptionalFloat(Some(number))
                } else {
                    PropertyValue::Float(number)
                }
            }
        };
        self.validate(&value)?;
        Ok(value)
    }
    pub fn decode(&self, value: &Value) -> Result<PropertyValue> {
        let next = match (self.value_type, value) {
            (PropertyType::Text, Value::String(v)) => PropertyValue::Text(v.clone()),
            (PropertyType::Bool, Value::Bool(v)) => PropertyValue::Bool(*v),
            (PropertyType::Integer, Value::Number(v)) if v.as_i64().is_some() => {
                PropertyValue::Integer(v.as_i64().unwrap())
            }
            (PropertyType::Double, Value::Number(v)) => PropertyValue::Double(
                v.as_f64()
                    .ok_or_else(|| anyhow::anyhow!("Invalid number"))?,
            ),
            (PropertyType::Float | PropertyType::OptionalFloat, Value::Number(v)) => {
                let number = v
                    .as_f64()
                    .ok_or_else(|| anyhow::anyhow!("Invalid number"))?
                    as f32;
                if self.value_type == PropertyType::OptionalFloat {
                    PropertyValue::OptionalFloat(Some(number))
                } else {
                    PropertyValue::Float(number)
                }
            }
            (PropertyType::OptionalFloat, Value::Null) => PropertyValue::OptionalFloat(None),
            (PropertyType::Color, Value::Array(_)) => {
                PropertyValue::Color(serde_json::from_value(value.clone())?)
            }
            (PropertyType::DisplayColor, Value::Null | Value::Array(_)) => {
                PropertyValue::DisplayColor(serde_json::from_value(value.clone())?)
            }
            (PropertyType::References, Value::Array(_)) => {
                PropertyValue::References(serde_json::from_value(value.clone())?)
            }
            _ => bail!("Invalid property type: {}", self.path),
        };
        self.validate(&next)?;
        Ok(next)
    }
    pub fn validate(&self, value: &PropertyValue) -> Result<()> {
        ensure!(
            matches!(
                (self.value_type, value),
                (PropertyType::Text, PropertyValue::Text(_))
                    | (PropertyType::Bool, PropertyValue::Bool(_))
                    | (PropertyType::Integer, PropertyValue::Integer(_))
                    | (PropertyType::Float, PropertyValue::Float(_))
                    | (PropertyType::Double, PropertyValue::Double(_))
                    | (PropertyType::OptionalFloat, PropertyValue::OptionalFloat(_))
                    | (PropertyType::Color, PropertyValue::Color(_))
                    | (PropertyType::DisplayColor, PropertyValue::DisplayColor(_))
                    | (PropertyType::References, PropertyValue::References(_))
            ),
            "Invalid property type"
        );
        if let PropertyValue::Text(value) = value {
            ensure!(
                self.allow_empty || !value.trim().is_empty(),
                "{} cannot be empty",
                self.path
            );
        }
        if let PropertyValue::Color(color) = value {
            ensure!(
                color
                    .iter()
                    .all(|v| v.is_finite() && (0. ..=1.).contains(v)),
                "Color channels must be between 0 and 1"
            );
        }
        if let PropertyValue::References(ids) = value {
            let unique: std::collections::HashSet<_> = ids.iter().collect();
            ensure!(
                unique.len() == ids.len() && ids.iter().all(|id| !id.is_empty()),
                "References must be nonempty and unique"
            );
        }
        match value {
            PropertyValue::Float(v) | PropertyValue::OptionalFloat(Some(v)) => {
                ensure!(v.is_finite(), "Enter a finite number")
            }
            PropertyValue::Double(v) => ensure!(v.is_finite(), "Enter a finite number"),
            _ => {}
        }
        if let Some(number) = value.number() {
            ensure!(
                (self.min..=self.max).contains(&number),
                "{} must be between {} and {}",
                self.path,
                self.min,
                self.max
            );
        }
        Ok(())
    }
}

pub mod animation_entry;
pub mod bone;
pub mod business;
pub mod constraint;
pub mod deformer;
pub mod document;
pub mod expression;
pub mod glue;
pub mod mesh;
pub mod motion;
pub mod offscreen;
pub mod parameter;
pub mod parameter_group;
pub mod part;
pub mod physics;
mod shape;
pub mod texture;
pub use shape::ShapeGroup;

pub const SLOT_DRAW_ORDER: PropertySpec = PropertySpec::new(
    ObjectKind::Slot,
    "draw_order",
    "draw_order",
    PropertyType::Integer,
)
.range(i32::MIN as f64, i32::MAX as f64, 1.)
.preview(
    PropertyWrite::FromBaseline,
    PropertyEffect::DrawOrder,
    PreviewRefresh::Panels(&[crate::PanelKind::DrawOrder]),
);

pub const SLOT_PLACEHOLDER: PropertySpec = PropertySpec::new(
    ObjectKind::Slot,
    "setup_placeholder",
    "setup_placeholder",
    PropertyType::Text,
)
.allow_empty();

pub const SKELETAL_CONSTRAINT_NAME: PropertySpec = PropertySpec::new(
    ObjectKind::RigConstraint,
    "name",
    "name",
    PropertyType::Text,
);

#[derive(Clone, Copy)]
pub(crate) enum PropertyDomain {
    Mesh,
    Part,
    Bone,
    Deformer,
    Constraint,
    Glue,
    PhysicsGroup,
    Placeholder,
    ControlShape,
    Resource,
    Object,
}

pub(crate) struct PropertyAdapter {
    pub(crate) domain: PropertyDomain,
    pub(crate) specs: &'static [PropertySpec],
}

impl PropertyAdapter {
    pub(crate) fn for_kind(kind: ObjectKind) -> Self {
        use ObjectKind as K;
        use PropertyDomain as D;
        let (domain, specs): (_, &'static [PropertySpec]) = match kind {
            K::Part => (D::Part, part::FIELDS),
            K::Mesh => (D::Mesh, mesh::FIELDS),
            K::Deformer => (D::Deformer, deformer::FIELDS),
            K::Bone => (D::Bone, bone::FIELDS),
            K::RigConstraint => (D::Constraint, constraint::FIELDS),
            K::Glue => (D::Glue, glue::FIELDS),
            K::PhysicsGroup => (D::PhysicsGroup, physics::FIELDS),
            K::Placeholder => (D::Placeholder, &[]),
            K::ControlShape => (D::ControlShape, &[]),
            K::Document => (D::Object, document::FIELDS),
            K::Parameter => (D::Object, parameter::FIELDS),
            K::ParameterGroup => (D::Object, parameter_group::FIELDS),
            K::Offscreen => (D::Object, offscreen::FIELDS),
            K::Slot => (D::Object, &[SLOT_DRAW_ORDER, SLOT_PLACEHOLDER]),
            K::Motion => (D::Object, motion::FIELDS),
            K::Expression => (D::Object, expression::FIELDS),
            K::Texture => (D::Resource, texture::FIELDS),
            K::MotionGroup => (D::Resource, animation_entry::GROUP_FIELDS),
            K::MotionRegistration => (D::Resource, animation_entry::REGISTRATION_FIELDS),
            K::ExpressionEntry => (D::Resource, animation_entry::ENTRY_FIELDS),
            K::Physics => (D::Resource, &[business::PHYSICS_FPS]),
            K::Pose => (D::Resource, &[business::POSE_FADE]),
            K::PoseGroup => (D::Resource, &[business::POSE_NAME]),
            K::PoseEntry => (D::Resource, &[business::POSE_PART]),
            K::PoseLink => (D::Resource, &[business::POSE_LINK]),
            _ => (D::Object, &[]),
        };
        Self { domain, specs }
    }

    pub(crate) fn read(
        &self,
        model: &zipzi_core::state::DocumentState,
        object: &ObjectRef,
        scope: &PropertyScope,
    ) -> Result<PropertyValues> {
        let id = &object.id;
        match self.domain {
            PropertyDomain::Mesh => mesh::values(model, id, scope),
            PropertyDomain::Part => part::values(model, id, scope),
            PropertyDomain::Bone => bone::values(model, id, scope, None),
            PropertyDomain::Deformer => deformer::values(model, id, scope),
            PropertyDomain::Glue => glue::values(model, object, scope),
            PropertyDomain::Constraint => constraint::values(
                model
                    .skeletal_constraint(id)
                    .ok_or_else(|| anyhow::anyhow!("Constraint no longer exists"))?,
            ),
            PropertyDomain::PhysicsGroup => physics::values(model, object),
            PropertyDomain::Placeholder => {
                ensure!(
                    model
                        .rig()
                        .is_some_and(|rig| rig.slots.iter().any(|slot| slot
                            .placeholders
                            .iter()
                            .any(|placeholder| &placeholder.id == id))),
                    "Placeholder no longer exists"
                );
                Ok(PropertyValues::new())
            }
            PropertyDomain::ControlShape => {
                ensure!(
                    model.control_shape(id).is_some(),
                    "Control shape no longer exists"
                );
                Ok(PropertyValues::new())
            }
            PropertyDomain::Resource | PropertyDomain::Object => {
                let payload = inspector_payload(model, object)?;
                self.specs
                    .iter()
                    .map(|spec| Ok((spec.key, spec.read(&payload)?)))
                    .collect()
            }
        }
    }
}

pub fn property_specs(kind: ObjectKind) -> &'static [PropertySpec] {
    PropertyAdapter::for_kind(kind).specs
}

pub fn property_spec(key: PropertyKey) -> Option<PropertySpec> {
    let mut spec = property_specs(key.object_kind())
        .iter()
        .copied()
        .chain(display_color::spec(key.object_kind()))
        .find(|spec| spec.accepts(key))?;
    spec.key = key;
    Some(spec)
}

pub type PropertyValues = BTreeMap<PropertyKey, PropertyValue>;

/// The pose destination captured when the inspector starts editing. Stable
/// sample IDs keep the destination independent of numeric parameter placement.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum PropertyScope {
    #[default]
    Object,
    MeshCell {
        binding: String,
        samples: Vec<String>,
    },
    Interpolated,
    DeformerKeyform {
        binding: String,
        samples: Vec<String>,
    },
    /// Each group owns its own sample coordinates. A missing cell only
    /// makes its own members read-only.
    Shape {
        groups: Vec<ShapeGroup>,
    },
    /// Deformer BlendShapes currently require returning to their base shape.
    BlendShapeBaseRequired,
    OffscreenKeyform {
        binding: String,
        samples: Vec<String>,
    },
    GlueKeyform {
        samples: Vec<String>,
    },
    GlueBlendShape {
        binding: String,
        sample: String,
        weight_bits: u32,
        background_bits: u32,
    },
    UnavailableGlueBlendShape {
        reason: String,
    },
    /// Conservative address for repeated resource fields; revisions never rewind.
    Resource {
        revision: u64,
    },
}

impl PropertyScope {
    pub fn shape_editable(&self) -> bool {
        if let Self::Shape { groups } = self {
            return groups.iter().any(|g| g.samples.is_some());
        }
        !matches!(
            self,
            Self::Interpolated
                | Self::BlendShapeBaseRequired
                | Self::UnavailableGlueBlendShape { .. }
        )
    }
}

#[derive(Clone, Debug)]
pub struct PropertyPatch {
    pub scope: PropertyScope,
    /// Includes the edited group's dependencies, not unrelated object fields.
    pub expected: PropertyValues,
    pub changes: PropertyValues,
}

impl PropertyPatch {
    pub fn is_motion_effect_mapping(&self) -> bool {
        !self.changes.is_empty()
            && self
                .changes
                .keys()
                .all(|key| document::is_motion_effect_field(*key))
    }

    /// Coupled grid dimensions and bone translation share candidate ownership.
    pub(crate) fn preview_key(&self) -> Option<PropertyKey> {
        let first = *self.changes.keys().next()?;
        let group = property_spec(first)?.preview_group;
        match group {
            Some(group)
                if self.changes.keys().all(|key| {
                    property_spec(*key).and_then(|spec| spec.preview_group) == Some(group)
                }) =>
            {
                Some(group)
            }
            _ => (self.changes.len() == 1).then_some(first),
        }
    }
    pub(crate) fn preview_write(&self) -> Option<PropertyWrite> {
        let mut fields = self.changes.keys();
        let write = property_spec(*fields.next()?)?.preview_write()?;
        if !fields
            .all(|key| property_spec(*key).and_then(PropertySpec::preview_write) == Some(write))
        {
            return None;
        }
        Some(
            if self.changes.contains_key(&part::DRAW_ORDER.key)
                && matches!(
                    self.scope,
                    PropertyScope::DeformerKeyform { .. } | PropertyScope::OffscreenKeyform { .. }
                )
            {
                PropertyWrite::FromBaseline
            } else if write == PropertyWrite::BoneKeyformPose
                && !matches!(self.scope, PropertyScope::Shape { .. })
            {
                PropertyWrite::FromBaseline
            } else {
                write
            },
        )
    }

    pub(crate) fn uses_scalar_patch(&self, kind: ObjectKind) -> bool {
        !self.changes.is_empty()
            && self.changes.keys().all(|id| {
                property_spec(*id).is_some_and(|s| s.key.object_kind() == kind && s.scalar_write)
            })
    }

    pub(crate) fn preserves_structure(&self) -> bool {
        self.changes
            .keys()
            .all(|id| property_spec(*id).is_some_and(|s| s.effect != PropertyEffect::Structure))
    }

    pub(crate) fn affects_draw_groups(&self) -> bool {
        self.changes
            .keys()
            .any(|id| property_spec(*id).is_some_and(|s| s.effect == PropertyEffect::DrawOrder))
    }

    pub(crate) fn mesh_presentation_only(&self, kind: ObjectKind) -> bool {
        kind == ObjectKind::Mesh
            && self.changes.keys().all(|key| {
                property_spec(*key).is_some_and(|s| s.effect == PropertyEffect::Properties)
            })
    }
}

pub mod display_color;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PropertyEditToken {
    pub document: DocumentId,
    pub object: ObjectRef,
    pub(crate) context: EditingContextToken,
    pub(crate) serial: u64,
    property: PropertyKey,
}

pub(crate) fn object_payload(
    model: &zipzi_core::state::DocumentState,
    object: &ObjectRef,
) -> Result<Value> {
    #[cfg(feature = "bench-instrumentation")]
    let _benchmark_span = zipzi_core::benchmark::span("editor.object_payload");
    use ObjectKind as K;
    macro_rules! get {
        ($method:ident) => {
            serde_json::to_value(
                model
                    .$method(&object.id)
                    .ok_or_else(|| anyhow::anyhow!("Object no longer exists"))?,
            )?
        };
    }
    Ok(match object.kind {
        K::Document => {
            ensure!(model.id() == object.id, "Object no longer exists");
            document::payload(model)
        }
        K::Parameter => {
            let mut payload = get!(parameter);
            let group = model
                .display_info()
                .parameters
                .iter()
                .flatten()
                .find_map(|entry| match entry {
                    zipzi_core::document::CdiParameterEntry::Resolved {
                        parameter_id,
                        group_id,
                        ..
                    } if parameter_id == &object.id => group_id.clone(),
                    _ => None,
                });
            payload["mix_mode"] =
                serde_json::json!(model.function_mix_or_default(
                    zipzi_core::state::PropertyHost::Parameter(&object.id)
                ));
            payload["group_id"] = Value::String(group.unwrap_or_default());
            payload
        }
        K::ParameterGroup => serde_json::to_value(
            model
                .display_info()
                .parameter_groups
                .iter()
                .flatten()
                .find(|group| group.id == object.id)
                .ok_or_else(|| anyhow::anyhow!("Object no longer exists"))?,
        )?,
        K::Glue => get!(glue),
        K::Offscreen => get!(offscreen),
        K::Slot => {
            let slot = model
                .slot(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Slot no longer exists"))?;
            serde_json::json!({
                "draw_order": slot.draw_order,
                "setup_placeholder": slot.setup_placeholder_id.as_deref().unwrap_or_default(),
            })
        }
        K::Texture => get!(asset),
        K::Motion => get!(motion),
        K::Expression => serde_json::to_value(
            model
                .expression(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Object no longer exists"))?
                .authoring_payload(),
        )?,
        K::Physics | K::Pose | K::PoseGroup | K::PoseEntry | K::PoseLink => {
            business::payload(model, object)?
        }
        K::MotionGroup | K::MotionRegistration | K::ExpressionEntry => {
            animation_entry::payload(model, object)?
        }
        _ => bail!("This object has no editable properties"),
    })
}

/// Inspector reads need descriptors, not geometry, motion curves or expression entries.
pub(crate) fn inspector_payload(
    model: &zipzi_core::state::DocumentState,
    object: &ObjectRef,
) -> Result<Value> {
    Ok(match object.kind {
        ObjectKind::Motion => {
            let c = model
                .motion(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
            serde_json::json!({"name":c.name,"duration":c.duration,"fps":c.fps,"looping":c.looping,"fade_in":c.fade_in,"fade_out":c.fade_out,"mix_mode":model.function_mix_or_default(zipzi_core::state::PropertyHost::Motion(&object.id))})
        }
        ObjectKind::Expression => {
            let e = model
                .expression(&object.id)
                .ok_or_else(|| anyhow::anyhow!("Expression no longer exists"))?;
            serde_json::json!({"name":e.name,"fade_in":e.fade_in,"fade_out":e.fade_out})
        }
        _ => object_payload(model, object)?,
    })
}

impl crate::Editor {
    pub fn commit_properties(
        &mut self,
        context: EditingContextToken,
        object: ObjectRef,
        patch: PropertyPatch,
    ) -> Result<()> {
        ensure!(
            self.editing_context_token_valid(context),
            "Editing context changed"
        );
        self.execute_for(
            context.document,
            crate::EditorCommand::SetObjectProperties { object, patch },
        )
    }

    pub fn begin_property_edit(
        &mut self,
        context: EditingContextToken,
        object: ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<PropertyEditToken> {
        ensure!(
            self.editing_context_token_valid(context),
            "Editing context changed"
        );
        ensure!(
            self.editing_context() == Some(crate::EditingContext::Modeling)
                || matches!(
                    object.kind,
                    ObjectKind::Motion
                        | ObjectKind::MotionRegistration
                        | ObjectKind::Expression
                        | ObjectKind::ExpressionEntry
                        | ObjectKind::PhysicsGroup
                ),
            "Preview is unavailable for this object in Animation"
        );
        ensure!(
            self.property_write_allowed(&object, &patch.scope),
            "Property target changed"
        );
        let property = patch
            .preview_key()
            .ok_or_else(|| anyhow::anyhow!("Preview edits one property or the Warp grid group"))?;
        // A rejected start must not commit the previous candidate as a side
        // effect of FinishEdit. Validate capabilities and baselines first.
        self.document()
            .unwrap()
            .validate_property_preview(&object, patch)?;
        self.exit_manual_mesh();
        // A new inspector gesture replaces the previous inspector candidate.
        // Committing it here would invalidate the already checked baseline
        // when both gestures edit the same field.
        let end = if self.document().unwrap().has_inspector_edit() {
            crate::EditorCommand::CancelEdit
        } else {
            crate::EditorCommand::FinishEdit
        };
        self.execute(end)?;
        let session = self.active_session_mut().unwrap();
        let serial = session.document.begin_property_edit(&object, patch)?;
        Ok(PropertyEditToken {
            document: context.document,
            object,
            context,
            serial,
            property,
        })
    }

    pub fn property_edit_owned(&self, token: &PropertyEditToken) -> bool {
        self.editing_context_token_valid(token.context)
            && token.document == token.context.document
            && self
                .document()
                .is_some_and(|doc| doc.property_edit_matches(token.serial, &token.object))
    }

    pub fn update_property_edit(
        &mut self,
        token: &PropertyEditToken,
        patch: &PropertyPatch,
    ) -> Result<()> {
        ensure!(self.property_edit_owned(token), "Property edit ended");
        ensure!(
            patch.changes.is_empty() || patch.preview_key() == Some(token.property),
            "Property edit target changed"
        );
        let session = self.active_session_mut().unwrap();
        session
            .document
            .update_property_edit(&token.object, token.serial, patch)?;
        if token.property.is_display_color() {
            return Ok(());
        }
        if token.property.is_mesh_appearance()
            || [mesh::DRAW_ORDER.key, SLOT_DRAW_ORDER.key].contains(&token.property)
        {
            session.invalidate_scene_appearance();
        } else {
            session.invalidate_scene();
        }
        if token.object.kind == ObjectKind::PhysicsGroup {
            session
                .animation
                .playback
                .physics_property_changed(token.serial);
        } else {
            session.animation.playback.property_preview_changed();
        }
        Ok(())
    }

    pub fn finish_property_edit(&mut self, token: &PropertyEditToken) -> Result<()> {
        ensure!(self.property_edit_owned(token), "Property edit ended");
        self.execute_for(token.document, crate::EditorCommand::FinishEdit)
    }

    pub fn cancel_property_edit(&mut self, token: &PropertyEditToken) {
        if self.property_edit_owned(token) {
            let _ = self.execute_for(token.document, crate::EditorCommand::CancelEdit);
        }
    }
}

#[cfg(test)]
mod tests;
