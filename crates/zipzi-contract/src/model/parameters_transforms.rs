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

/// The object whose local space contains a Mesh, Warp or Bone. An absent parent uses model space.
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
    /// Lattice coordinates of the parent Warp.
    Warp(
        /// Stable Warp object ID.
        String,
    ),
    /// Local XY coordinates of the parent Bone.
    Bone(
        /// Stable Bone object ID.
        String,
    ),
}

impl SpaceParentId {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Warp(id) | Self::Bone(id) => id,
        }
    }

    pub fn warp(id: impl Into<String>) -> Option<Self> {
        let id = id.into();
        (!id.is_empty()).then_some(Self::Warp(id))
    }

    pub fn bone(id: impl Into<String>) -> Option<Self> {
        let id = id.into();
        (!id.is_empty()).then_some(Self::Bone(id))
    }
    pub fn bone_id(&self) -> Option<&str> {
        match self {
            Self::Bone(id) => Some(id),
            Self::Warp(_) => None,
        }
    }
    pub fn warp_id(&self) -> Option<&str> {
        match self {
            Self::Warp(id) => Some(id),
            Self::Bone(_) => None,
        }
    }
    pub fn remap(&mut self, ids: &std::collections::BTreeMap<String, String>) {
        let id = match self {
            Self::Warp(id) | Self::Bone(id) => id,
        };
        if let Some(new) = ids.get(id) {
            id.clone_from(new);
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
/// Warp with independent organizational and geometric parents.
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
    /// Geometric parent, independent of Part ownership.
    /// None expresses positions in model space.
    pub parent_id: Option<SpaceParentId>,
    /// Local lattice and optional controller.
    pub warp: WarpTransform,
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
            warp: WarpTransform::default(),
            enabled: true,
            appearance: Appearance::default(),
            warp_skinning: None,
            warp_authoring: None,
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
impl Default for WarpTransform {
    fn default() -> Self {
        Self {
            rows: 1,
            columns: 1,
            quad: false,
            bezier: None,
            points: vec![
                Vec2::new(0., 0.),
                Vec2::new(1., 0.),
                Vec2::new(0., 1.),
                Vec2::new(1., 1.),
            ],
        }
    }
}
impl Transform {
    /// Borrow a lookup key; an absent parent uses the root coordinate space.
    pub fn parent(&self) -> &str {
        self.parent_id.as_ref().map_or("", SpaceParentId::as_str)
    }
    pub fn part(&self) -> &str {
        self.part_id.as_ref().map_or("", PartId::as_str)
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
