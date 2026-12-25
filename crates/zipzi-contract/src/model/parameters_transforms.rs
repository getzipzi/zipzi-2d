#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Authored document parameter whose stable ID identifies it in bindings and evaluation.
pub struct Parameter {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// External format/runtime identifier retained for import/export; not the document object ID.
    pub runtime_id: String,
    /// Human-readable display name; use the stable ID for identity because names can change.
    pub name: String,
    /// Lower endpoint of the parameter domain, in model-defined parameter units.
    pub minimum: f32,
    /// Upper endpoint of the parameter domain, in the same units as minimum.
    pub maximum: f32,
    /// Default parameter value used when no override is supplied.
    pub default_value: f32,
    #[serde(default = "default_decimal_places")]
    /// Decimal precision used for runtime parameter handling; native default is 6.
    pub decimal_places: i32,
    #[serde(default)]
    /// Normal or BlendShape parameter behavior; native default is Normal.
    pub kind: ParameterKind,
    #[serde(default)]
    /// Whether parameter values repeat across the declared range; native default is false.
    pub repeat: bool,
}

impl Default for Parameter {
    fn default() -> Self {
        Self {
            id: String::new(),
            runtime_id: String::new(),
            name: String::new(),
            minimum: -1.0,
            maximum: 1.0,
            default_value: 0.0,
            decimal_places: 6,
            kind: ParameterKind::Normal,
            repeat: false,
        }
    }
}

macro_rules! scene_id {
    ($name:ident) => {
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        #[derive(zipzi_api_derive::BinaryWire)]
        pub struct $name(String);
        impl crate::api_shape::ApiShape for $name {
            fn api_shape() -> crate::api_shape::Shape {
                crate::api_shape::Shape::SerdeRecord {
                    doc: "Persistent scene object identifier.".into(),
                    name: concat!(module_path!(), "::", stringify!($name)).into(),
                    transparent: true,
                    tuple: true,
                    fields: vec![crate::api_shape::SerdeField {
                        doc: "Persistent scene object identifier.".into(),
                        rust_name: "0".into(),
                        name: "value".into(),
                        shape: crate::api_shape::Shape::String,
                        skip: false,
                        flatten: false,
                        default: None,
                    }],
                }
            }
        }
        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
            pub fn capacity(&self) -> usize {
                self.0.capacity()
            }
            pub fn optional(id: impl Into<String>) -> Option<Self> {
                let id = id.into();
                if id.is_empty() {
                    None
                } else {
                    Some(Self(id))
                }
            }
        }
        impl From<String> for $name {
            fn from(id: String) -> Self {
                Self(id)
            }
        }
        impl From<&str> for $name {
            fn from(id: &str) -> Self {
                Self(id.into())
            }
        }
    };
}
scene_id!(TransformId);
scene_id!(PartId);

/// The object whose local space contains a Mesh or Warp. An absent parent uses model space.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Eq,
    Hash,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum SpaceParentId {
    Transform(String),
    Bone(String),
}

impl SpaceParentId {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Transform(id) | Self::Bone(id) => id,
        }
    }

    pub fn transform(id: impl Into<String>) -> Option<Self> {
        let id = id.into();
        (!id.is_empty()).then_some(Self::Transform(id))
    }

    pub fn remap(&mut self, ids: &std::collections::BTreeMap<String, String>) {
        let id = match self {
            Self::Transform(id) | Self::Bone(id) => id,
        };
        if let Some(new) = ids.get(id) {
            id.clone_from(new);
        }
    }
}

impl From<String> for SpaceParentId {
    fn from(id: String) -> Self {
        Self::Transform(id)
    }
}
impl From<&str> for SpaceParentId {
    fn from(id: &str) -> Self {
        Self::Transform(id.to_owned())
    }
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Document deformation transform with independent organization and deformation parents.
pub struct Transform {
    /// Stable document object ID used by references; it is distinct from the exported runtime_id.
    pub id: String,
    /// External format/runtime identifier retained for import/export; not the document object ID.
    pub runtime_id: String,
    /// Human-readable display name; use the stable ID for identity because names can change.
    pub name: String,
    /// Organizational Part owner ID; independent of the deformation parent. None selects the
    /// root/unassigned container.
    pub part_id: Option<PartId>,
    /// Deformation parent ID. A Warp may reference a bone in its rig Part.
    /// None expresses positions in model space.
    pub parent_id: Option<SpaceParentId>,
    /// Typed Warp or Rotation deformation definition; its variant determines lattice versus
    /// rotation-pose interpretation.
    pub data: TransformData,
    /// Whether this object participates in evaluation; editor hiding is a separate state.
    pub enabled: bool,
    /// Opacity and multiply/screen color factors for this object or shape.
    pub appearance: Appearance,
    /// Weighted lattice points evaluated before the geometric parent. Warp only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp_skinning: Option<std::sync::Arc<WarpSkinning>>,
    /// Persistent Warp editing policy; never used for runtime deformation evaluation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warp_authoring: Option<crate::warp_bezier::WarpAuthoringSettings>,
    /// Unit multiplier already applied to an imported Rotation's scale channel.
    /// Retains its BlendShape clamp limits and export units without multiplying
    /// the pose again. None uses native authoring units (1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_scale_unit: Option<f32>,
    /// Independent original shape and its first-key update policy, retained only by native projects.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_shape: Option<DeformerOriginal>,
}

/// Frozen local rest positions and row-major weights of a Warp lattice.
#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct WarpSkinning {
    /// Horizontal cell count at binding or last resampling.
    pub columns: u32,
    /// Vertical cell count at binding or last resampling.
    pub rows: u32,
    /// Local base shape at binding. Edits to the base remain visible as deltas.
    pub setup: Vec<Vec2>,
    /// Vertex IDs are one plus the row-major point index.
    pub binding: crate::skeleton::MeshSkinning,
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            id: String::new(),
            runtime_id: String::new(),
            name: String::new(),
            part_id: None,
            parent_id: None,
            data: TransformData::default(),
            enabled: true,
            appearance: Appearance::default(),
            warp_skinning: None,
            warp_authoring: None,
            rotation_scale_unit: None,
            original_shape: None,
        }
    }
}

#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Typed Warp or Rotation deformation definition.
pub enum TransformData {
    /// Use a Warp lattice definition.
    Warp(
        /// Warp deformation definition with its baked lattice and optional authoring controller.
        WarpTransform,
    ),
    /// Use a Rotation definition.
    Rotation(
        /// Rotation deformation definition with its reference angle and base pose.
        RotationTransform,
    ),
}
impl Default for TransformData {
    fn default() -> Self {
        Self::Rotation(RotationTransform::default())
    }
}
#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Warp lattice and optional authoring controller in the parent coordinate space.
pub struct WarpTransform {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Optional authoring Bezier controller; None leaves the baked lattice without a controller.
    pub bezier: Option<crate::warp_bezier::WarpBezier>,
    /// Number of warp lattice cells vertically; a lattice has rows + 1 point rows.
    pub rows: u32,
    /// Number of warp lattice cells horizontally; a lattice has columns + 1 point columns.
    pub columns: u32,
    /// Whether to use the quad warp interpolation mode for the lattice.
    pub quad: bool,
    /// Absolute lattice points in row-major order; index = row * (columns + 1) + column.
    pub points: Vec<Vec2>,
}
#[derive(
    Debug,
    Clone,
    PartialEq,
    Serialize,
    Deserialize,
    Default,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
/// Rotation reference angle and base pose.
pub struct RotationTransform {
    /// Reference angle in degrees used to orient the rotation control.
    pub base_angle: f32,
    /// Base rotation pose; its origin is expressed in the parent authoring space.
    pub pose: RotationPose,
}
impl Transform {
    /// Unit conversion already included in this Rotation's stored scale values.
    pub fn rotation_scale_unit(&self) -> f32 {
        self.rotation_scale_unit.unwrap_or(1.)
    }

    /// Native BlendShape scale limits expressed in the current authoring units.
    pub fn rotation_scale_bounds(&self) -> (f32, f32) {
        let unit = self.rotation_scale_unit();
        (0.0001 * unit, 100. * unit)
    }

    /// Borrow a lookup key; an absent parent uses the root coordinate space.
    pub fn parent(&self) -> &str {
        self.parent_id.as_ref().map_or("", SpaceParentId::as_str)
    }
    pub fn part(&self) -> &str {
        self.part_id.as_ref().map_or("", PartId::as_str)
    }
    pub fn kind(&self) -> TransformKind {
        match self.data {
            TransformData::Warp(_) => TransformKind::Warp,
            TransformData::Rotation(_) => TransformKind::Rotation,
        }
    }
    pub fn warp(&self) -> Option<&WarpTransform> {
        match &self.data {
            TransformData::Warp(w) => Some(w),
            _ => None,
        }
    }
    pub fn warp_mut(&mut self) -> Option<&mut WarpTransform> {
        match &mut self.data {
            TransformData::Warp(w) => Some(w),
            _ => None,
        }
    }
    pub fn rotation(&self) -> Option<&RotationTransform> {
        match &self.data {
            TransformData::Rotation(r) => Some(r),
            _ => None,
        }
    }
    pub fn rotation_mut(&mut self) -> Option<&mut RotationTransform> {
        match &mut self.data {
            TransformData::Rotation(r) => Some(r),
            _ => None,
        }
    }
}

impl WarpTransform {
    /// One-based point IDs with the same diagonal as triangular Warp interpolation.
    pub fn lattice_triangles(&self) -> Vec<[u32; 3]> {
        let stride = self.columns + 1;
        (0..self.rows)
            .flat_map(|row| {
                (0..self.columns).flat_map(move |column| {
                    let i = row * stride + column + 1;
                    [[i, i + 1, i + stride], [i + 1, i + stride + 1, i + stride]]
                })
            })
            .collect()
    }
}
