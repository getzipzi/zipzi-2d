//! In-memory authoring data for a single skeleton.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
mod animation;
mod constraints;
mod relations;
pub use animation::*;
pub use constraints::*;
pub use relations::SkeletalNode;

use crate::model::{PartId, Vec2, VertexId};

/// Capabilities derived from the evaluated geometry graph. Never persisted on the bone.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, zipzi_api_derive::ApiShape)]
pub struct BoneCapabilities {
    /// Space used for the editable pivot coordinates.
    pub space: crate::authoring::GeometrySpace,
    /// Closest enclosing Warp even when the immediate parent is a bone.
    pub nearest_warp: Option<String>,
    /// Eligible for influence lists, including zero-weight registrations.
    pub skinning: bool,
    /// Eligible for the skeletal solver, including indirect targets.
    pub solver: bool,
    /// Eligible as a root surface follower.
    pub surface_anchor: bool,
    /// Explanation of the topology restriction, if any.
    pub restriction: Option<String>,
}

/// Authored display attributes for the viewport and bone observations.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, zipzi_api_derive::ApiShape)]
#[serde(default)]
pub struct BoneDisplay {
    /// Packed RGBA in most-to-least significant byte order.
    pub color: Option<u32>,
    /// Viewport icon name. An empty name uses the standard bone display.
    pub icon: String,
    /// Scale relative to the icon's size in model units.
    pub icon_size: f32,
    /// Counterclockwise degrees relative to the bone's world X axis.
    pub icon_rotation: f32,
    /// Hide the modeling overlay while continuing to evaluate this bone.
    pub hidden: bool,
}

impl Default for BoneDisplay {
    fn default() -> Self {
        Self {
            color: None,
            icon: String::new(),
            icon_size: 1.,
            icon_rotation: 0.,
            hidden: false,
        }
    }
}

impl BoneDisplay {
    pub const DEFAULT_RGBA: u32 = 0x989898ff;
}

/// A read-only projection of the native skeletal records for pose and drawing evaluation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Skeleton {
    #[serde(default)]
    pub bone_parts: std::collections::BTreeMap<String, PartId>,
    #[serde(default)]
    pub skin_required: Vec<String>,
    #[serde(default)]
    pub skin_bones: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub constraints: Vec<RigConstraint>,
    #[serde(default)]
    pub skin_constraints: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bone_display: std::collections::BTreeMap<String, BoneDisplay>,
    pub bones: Vec<Bone>,
    /// Stable slot storage order; visual order comes from Slot::draw_order.
    pub slots: Vec<Slot>,
    pub skins: Vec<Skin>,
    pub default_skin_id: Option<String>,
    #[serde(default)]
    pub setup_skins: Vec<String>,
}

impl Skeleton {
    pub fn bone_part(&self, id: &str) -> Option<&str> {
        self.bone_parts.get(id).map(PartId::as_str)
    }

    pub fn slot_part(&self, id: &str) -> Option<&str> {
        self.slots
            .iter()
            .find(|slot| slot.id == id)
            .and_then(|slot| self.bone_part(&slot.bone_id))
    }

    pub fn slot_members(&self) -> impl Iterator<Item = (&Slot, &SlotMember)> {
        self.slots
            .iter()
            .flat_map(|slot| slot.members.iter().map(move |m| (slot, m)))
    }

    pub fn members(&self) -> impl Iterator<Item = &SlotMember> {
        self.slots.iter().flat_map(|slot| &slot.members)
    }

    pub fn slot_member(&self, id: &str) -> Option<(&Slot, &SlotMember)> {
        self.slots.iter().find_map(|slot| {
            slot.members
                .iter()
                .find(|member| member.target_id() == id)
                .map(|member| (slot, member))
        })
    }

    pub fn can_transfer_member(&self, member: &SlotMember, animated: bool) -> bool {
        let id = member.target_id();
        member.mesh_id().is_some()
            && !animated
            && member.timeline_source().is_none()
            && !self
                .skins
                .iter()
                .flat_map(|skin| &skin.entries)
                .any(|entry| entry.target_id == id)
            && !self
                .members()
                .any(|other| other.timeline_source() == Some(id))
    }

    pub fn bone(&self, id: &str) -> Option<&Bone> {
        self.bones.iter().find(|bone| bone.id == id)
    }

    pub fn entity_ids(&self) -> impl Iterator<Item = &str> {
        self.constraints
            .iter()
            .map(|c| c.id.as_str())
            .chain(self.bones.iter().map(|v| v.id.as_str()))
            .chain(self.slots.iter().map(|v| v.id.as_str()))
            .chain(
                self.slots
                    .iter()
                    .flat_map(|s| s.placeholders.iter().map(|v| v.id.as_str())),
            )
            .chain(self.skins.iter().map(|v| v.id.as_str()))
            .chain(
                self.members()
                    .filter(|m| m.control().is_some())
                    .map(SlotMember::target_id),
            )
    }
}

/// A bone-owned drawing slot. The selected placeholder and skin determine its active member.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct Slot {
    /// Candidate meshes and controls that skin entries can select in this slot.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub members: crate::SharedVec<SlotMember>,
    /// Stable slot ID used by skin entries and motion tracks.
    pub id: String,
    /// Setup drawing priority within the owning Part's drawing group.
    #[serde(default)]
    pub draw_order: i32,
    /// Preserve historical group-member ties for old documents with interleaved alternatives.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_attachment_ties: bool,
    /// Display name of the slot.
    pub name: String,
    /// Bone that owns the slot and supplies its local space for controls.
    pub bone_id: String,
    /// Named choices addressable by setup, motion and skin mappings.
    pub placeholders: Vec<Placeholder>,
    /// Placeholder selected in the setup pose. An absent ID leaves the slot empty in setup.
    pub setup_placeholder_id: Option<String>,
    /// Setup tint as red, green, blue and alpha multipliers.
    pub color: [f32; 4],
    /// Optional setup dark tint (RGB) for Spine two-color tinting.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dark_color: Option<[f32; 3]>,
}

/// Slot-owned candidates. Mesh members reference an existing drawable directly.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum SlotMember {
    /// An existing drawable offered as a candidate in this slot.
    Mesh {
        /// Stable ID of the referenced mesh.
        mesh_id: String,
        /// Display name for the slot member.
        name: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        /// Marks a region attachment represented by mesh geometry.
        region: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        /// Member ID whose deformation timeline this member shares.
        timeline_source: Option<String>,
    },
    /// Non-drawing geometry owned by this slot.
    Control {
        /// Stable control ID used by skin mappings.
        id: String,
        /// Display name of this control.
        name: String,
        /// Geometry of the point, bounding polygon or path.
        shape: ControlShape,
    },
}

impl SlotMember {
    pub fn name(&self) -> &str {
        match self {
            Self::Mesh { name, .. } | Self::Control { name, .. } => name,
        }
    }
    pub fn mesh_id(&self) -> Option<&str> {
        match self {
            Self::Mesh { mesh_id, .. } => Some(mesh_id),
            _ => None,
        }
    }
    pub fn control(&self) -> Option<&ControlShape> {
        match self {
            Self::Control { shape, .. } => Some(shape),
            _ => None,
        }
    }
    pub fn timeline_source(&self) -> Option<&str> {
        match self {
            Self::Mesh {
                timeline_source, ..
            } => timeline_source.as_deref(),
            _ => None,
        }
    }
    pub fn deform_source(&self) -> &str {
        self.timeline_source().unwrap_or_else(|| self.target_id())
    }
    pub fn target_id(&self) -> &str {
        match self {
            Self::Mesh { mesh_id, .. } => mesh_id,
            Self::Control { id, .. } => id,
        }
    }
}

/// Named selection within a slot. Each skin can map it to a different member.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct Placeholder {
    /// Stable ID referenced by setup selection, attachment keys and skin entries.
    pub id: String,
    /// Display name of the choice.
    pub name: String,
}

/// Maps slot placeholders to the mesh or control to select when this skin is active.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct Skin {
    /// Stable skin ID used by default, setup and motion selections.
    pub id: String,
    /// Display name of the skin.
    pub name: String,
    /// Mappings keyed by slot ID and placeholder ID within this skin.
    pub entries: Vec<SkinEntry>,
}

/// Selects one slot member for a particular placeholder in a skin.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SkinEntry {
    /// Slot that owns the placeholder and target member.
    pub slot_id: String,
    /// Placeholder to resolve in this slot.
    pub placeholder_id: String,
    /// ID of the mesh or control member selected by this mapping.
    #[serde(alias = "attachment_id")]
    pub target_id: String,
}

/// A Skin and the optional members it activates.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SkinRecord {
    /// Skin identity and placeholder mappings.
    pub skin: Skin,
    /// IDs of bones this skin activates.
    pub bones: Option<Vec<String>>,
    /// IDs of skeletal constraints this skin activates.
    pub constraints: Option<Vec<String>>,
}

/// Bone weights for one vertex in a control-shape edit. Influence IDs are assigned in list order.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct WeightedVertex {
    /// Stable vertex ID within the control shape.
    pub vertex_id: VertexId,
    /// Ordered bone-local bind points and their contributions.
    pub influences: Vec<BoneInfluence>,
}

/// One bone’s contribution to a skinned vertex.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct BoneInfluence {
    /// ID of the bone that transforms this bind point.
    pub bone_id: String,
    /// Bind position of the vertex in this bone’s local coordinates, in model units.
    pub local: Vec2,
    /// Finite, nonnegative multiplier applied to the transformed bind point before summing contributions.
    pub weight: f32,
}

/// One ordered set of bone influences for each vertex of a mesh or control shape.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct MeshSkinning {
    /// Frozen parent-to-model affine frame (origin x/y, X axis x/y, Y axis x/y).
    /// Required for Mesh and Warp geometry under a Bone or Warp. Absent for model space and control shapes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<[f64; 6]>,
    /// One binding per geometry vertex, matched by vertex ID.
    pub vertices: crate::SharedVec<MeshSkinVertex>,
}

/// Bind points for a single vertex of a mesh or control shape.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct MeshSkinVertex {
    /// Stable ID of the geometry vertex.
    pub vertex_id: VertexId,
    /// Ordered influences with IDs unique within this vertex. Each bound vertex needs at least one.
    pub influences: Vec<MeshSkinInfluence>,
}

/// Identifies a bone contribution so deformation keys can address it within a vertex.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct MeshSkinInfluence {
    /// Stable within its vertex, including for multiple influences from the same bone.
    pub id: u32,
    /// Bone ID, bone-local bind position and contribution weight.
    pub bind: BoneInfluence,
}

impl MeshSkinning {
    pub fn model_delta(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        match self.reference {
            Some([_, _, a, b, c, d]) => [a * x + c * y, b * x + d * y],
            None => [x, y],
        }
    }

    /// Packed deform follows geometry vertex order, then each vertex's ordered influences.
    pub fn packed_layout(&self) -> std::collections::BTreeMap<VertexId, Vec<(u32, &str)>> {
        self.vertices
            .iter()
            .map(|vertex| {
                (
                    vertex.vertex_id,
                    vertex
                        .influences
                        .iter()
                        .map(|i| (i.id, i.bind.bone_id.as_str()))
                        .collect(),
                )
            })
            .collect()
    }
    /// Stable-ID lookup for operations visiting multiple vertices in a batch.
    pub fn vertices_by_id(&self) -> std::collections::HashMap<VertexId, &MeshSkinVertex> {
        self.vertices.iter().map(|v| (v.vertex_id, v)).collect()
    }

    pub fn vertex(&self, id: VertexId) -> Option<&MeshSkinVertex> {
        self.vertices.iter().find(|vertex| vertex.vertex_id == id)
    }

    pub fn influence_count(&self) -> usize {
        self.vertices
            .iter()
            .map(|vertex| vertex.influences.len())
            .sum()
    }
}

impl From<Vec<WeightedVertex>> for MeshSkinning {
    fn from(weights: Vec<WeightedVertex>) -> Self {
        Self {
            reference: None,
            vertices: weights
                .into_iter()
                .map(|vertex| MeshSkinVertex {
                    vertex_id: vertex.vertex_id,
                    influences: vertex
                        .influences
                        .into_iter()
                        .enumerate()
                        .map(|(index, bind)| MeshSkinInfluence {
                            id: index as u32,
                            bind,
                        })
                        .collect(),
                })
                .collect::<Vec<_>>()
                .into(),
        }
    }
}

/// Setup transform and hierarchy of a bone with optional Part ownership.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct Bone {
    /// Independent external ID, distinct from the editable name.
    #[serde(default)]
    pub runtime_id: String,
    /// Static orientation in degrees, separate from the keyed local angle.
    #[serde(default)]
    pub base_angle: f32,
    /// Native units already included in the scale keys and additive deltas.
    #[serde(default = "unit_scale")]
    pub scale_unit: f32,
    /// Local enable switch inherited along geometry edges.
    #[serde(default = "bone_enabled")]
    pub enabled: bool,
    /// When true, a disabled owner Part also hides this branch.
    #[serde(default)]
    pub part_visibility: bool,
    /// Stable bone ID used by children, slots, constraints and skinning influences.
    pub id: String,
    /// Display name of the bone.
    pub name: String,
    /// The geometric parent may be in any Part. Absent in model space.
    pub parent_id: Option<crate::model::SpaceParentId>,
    // Store sparse editing and driving data out of line. Document snapshots
    // and the prepared skeleton can share these values until the next edit.
    /// Optional original canvas pose, used only for editing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_shape: Option<Arc<crate::model::DeformerOriginal>>,
    /// Setup length from the origin to the tip along local positive X, in model units.
    pub length: f32,
    /// Selects which components of the parent transform affect the bone axes.
    pub inherit: Inherit,
    /// Frozen model-space parent for skinning only. Constraints keep the live parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motion_space: Option<Arc<MotionSpace>>,
    /// Optional independent surface driver on a root bone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surface_anchor: Option<Arc<SurfaceAnchor>>,
    /// Local transform before parameter bindings, motion and constraints are evaluated.
    pub setup: BoneLocal,
}

fn unit_scale() -> f32 {
    1.
}
fn bone_enabled() -> bool {
    true
}
impl Default for Bone {
    fn default() -> Self {
        Self {
            id: String::new(),
            runtime_id: String::new(),
            name: String::new(),
            parent_id: None,
            original_shape: None,
            length: 0.,
            base_angle: 0.,
            scale_unit: 1.,
            enabled: true,
            part_visibility: false,
            inherit: Inherit::Normal,
            motion_space: None,
            surface_anchor: None,
            setup: BoneLocal::default(),
        }
    }
}
impl Bone {
    /// Default for newly created bones without a dragged endpoint. File imports
    /// always supply their own length, including a zero length for pivots.
    pub const DEFAULT_CREATION_LENGTH: f32 = 128.;

    pub fn parent_bone(&self) -> Option<&str> {
        self.parent_id.as_ref()?.bone_id()
    }
    pub fn parent(&self) -> &str {
        self.parent_id
            .as_ref()
            .map_or("", crate::model::SpaceParentId::as_str)
    }
    pub fn scale_bounds(&self) -> (f32, f32) {
        (0.0001 * self.scale_unit, 100. * self.scale_unit)
    }
    pub fn valid_setup(&self) -> bool {
        let (lo, hi) = self.scale_bounds();
        self.base_angle.is_finite()
            && self.length.is_finite()
            && lo > 0.
            && hi.is_finite()
            && self.setup.is_finite()
    }
}

/// Sample the displacement of a point from the source's unanimated setup.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct SurfaceAnchor {
    /// Read the setup and ordinary parameter chain of an independent source.
    pub source: crate::model::SpaceParentId,
    /// Warp parameters or bone-local XY.
    pub point: [f32; 2],
    /// Follow the change in direction of the surface's positive horizontal tangent.
    pub orient: bool,
}

/// Chain boundary between the simulation pose and the skinning pose.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct MotionSpace {
    /// Origin, X axis and Y axis of the neutral parent.
    pub neutral: [f64; 6],
}

/// A bone and its optional authored viewport appearance.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, zipzi_api_derive::ApiShape)]
pub struct BoneRecord {
    /// Optional Part owner. A geometric parent can have a different owner.
    pub part_id: Option<PartId>,
    /// This bone requires an active skin that lists its ID.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skin_required: bool,
    /// Hierarchy and setup pose of the bone.
    pub bone: Bone,
    /// Optional viewport styling for this bone.
    pub display: Option<BoneDisplay>,
}
impl BoneRecord {
    pub fn part(&self) -> &str {
        self.part_id.as_ref().map_or("", PartId::as_str)
    }
}

/// Document-wide skin selection used for setup evaluation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SkinSettings {
    pub default_skin_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub setup_skins: Vec<String>,
}

/// Ordered native skeletal records used at the file boundary.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SkeletalRecords {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bones: Vec<BoneRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub slots: Vec<Slot>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skins: Vec<SkinRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skeletal_constraints: Vec<RigConstraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_settings: Option<SkinSettings>,
}

/// How a child bone composes its local axes with its parent transform.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    Default,
    Eq,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum Inherit {
    /// Inherit the full parent transform.
    #[default]
    Normal,
    /// Inherit the parent position while using the local axes.
    OnlyTranslation,
    /// Remove parent rotation and reflection from the inherited axes.
    NoRotationOrReflection,
    /// Remove parent scale while retaining reflection.
    NoScale,
    /// Remove both parent scale and reflection.
    NoScaleOrReflection,
    /// Map the pivot through the parent, following its negative Y direction
    /// and signed uniform scale without inheriting its reflection switches.
    Direction,
}

/// Translation in model units, angles in counterclockwise degrees, scales as factors.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Copy,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct BoneLocal {
    /// Local pivot X, or U directly below a Warp.
    pub x: f64,
    /// Local pivot Y, or V directly below a Warp.
    pub y: f64,
    /// Mirror the X axis independently of the signed scale.
    #[serde(default)]
    pub reflect_x: bool,
    /// Mirror the Y axis independently of the signed scale.
    #[serde(default)]
    pub reflect_y: bool,
    /// Local appearance, before geometry ancestors are composed.
    #[serde(default)]
    pub appearance: crate::model::Appearance,
    /// Counterclockwise rotation in degrees.
    pub rotation: f32,
    /// Scale factor along the local X axis.
    pub scale_x: f32,
    /// Scale factor along the local Y axis.
    pub scale_y: f32,
    /// Angular offset of the local X axis in degrees.
    pub shear_x: f32,
    /// Angular offset of the local Y axis in degrees.
    pub shear_y: f32,
}

impl Default for BoneLocal {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            reflect_x: false,
            reflect_y: false,
            appearance: Default::default(),
            rotation: 0.,
            scale_x: 1.,
            scale_y: 1.,
            shear_x: 0.,
            shear_y: 0.,
        }
    }
}

impl BoneLocal {
    #[inline]
    pub fn is_finite(self) -> bool {
        // Validate the f32 conversion at the geometry boundary, including
        // the local appearance. A straight reduction can check lanes together.
        (self.x as f32).is_finite()
            & (self.y as f32).is_finite()
            & self.rotation.is_finite()
            & self.shear_x.is_finite()
            & self.shear_y.is_finite()
            & self.scale_x.is_finite()
            & self.scale_y.is_finite()
            & self.appearance.opacity.is_finite()
            & self
                .appearance
                .multiply
                .iter()
                .fold(true, |ok, v| ok & v.is_finite())
            & self
                .appearance
                .screen
                .iter()
                .fold(true, |ok, v| ok & v.is_finite())
    }
}

/// Non-drawing attachment geometry in the slot bone's local coordinates.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct ControlShape {
    /// Setup points in the local space of the slot bone.
    pub vertices: Vec<Vec2>,
    /// How the points are interpreted as control geometry.
    pub kind: ControlKind,
    /// Optional per-vertex bone influences used to deform this shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skinning: Option<MeshSkinning>,
    /// Vertex identities in path or shape order. Omitted IDs are assigned on admission.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub vertex_ids: Vec<VertexId>,
}

impl ControlShape {
    pub fn deform_point_count(&self) -> usize {
        self.skinning
            .as_ref()
            .map_or(self.vertices.len(), MeshSkinning::influence_count)
    }
}
/// Geometry and evaluation settings for a non-drawing slot member.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub enum ControlKind {
    /// A point with an orientation in degrees.
    Point {
        /// Counterclockwise angle in the slot bone’s local space.
        rotation: f32,
    },
    /// A polygon defining a boundary.
    BoundingBox,
    /// A cubic path that path constraints can follow.
    Path {
        /// Connect the end of the path to its start.
        closed: bool,
        /// Compute travel distances from the evaluated curve geometry.
        constant_speed: bool,
        /// Cumulative setup lengths per curve used when constant speed is disabled.
        lengths: Vec<f32>,
    },
    /// A polygon that clips subsequent slot attachments in drawing order.
    Clipping {
        /// Stable ID of the last clipped slot, inclusive. None clips through the end.
        end_slot: Option<String>,
        /// The authored polygon is convex.
        convex: bool,
        /// Render the portion outside the polygon.
        inverse: bool,
    },
}
