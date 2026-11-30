//! In-memory authoring data for a single skeleton.

use serde::{Deserialize, Serialize};
use std::sync::Arc;
mod animation;
mod constraints;
pub use animation::*;
pub use constraints::*;

use crate::model::{PartId, Vec2, VertexId};

/// Editor-only display attributes from the authored skeleton.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, zipzi_api_derive::ApiShape)]
#[serde(default)]
pub struct BoneDisplay {
    /// Packed RGBA in most-to-least significant byte order.
    pub color: Option<u32>,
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

/// Spine import and v25–v34 decoding payload.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rig {
    pub id: String,
    pub part_id: PartId,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub clips: Arc<std::collections::BTreeMap<String, LegacyRigClip>>,
    #[serde(flatten)]
    pub skeleton: Skeleton,
}

impl std::ops::Deref for Rig {
    type Target = Skeleton;

    fn deref(&self) -> &Skeleton {
        &self.skeleton
    }
}

impl std::ops::DerefMut for Rig {
    fn deref_mut(&mut self) -> &mut Skeleton {
        &mut self.skeleton
    }
}

impl Rig {
    pub fn new(id: String, part_id: PartId, bones: Vec<Bone>) -> Self {
        Self {
            id,
            part_id,
            clips: Default::default(),
            skeleton: Skeleton {
                bones,
                ..Default::default()
            },
        }
    }
}

/// A read-only projection of the native skeletal records for pose and drawing evaluation.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub struct Skeleton {
    #[serde(skip)]
    pub bone_parts: std::collections::BTreeMap<String, PartId>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sequences: Arc<std::collections::BTreeMap<String, AttachmentSequence>>,
    #[serde(default)]
    pub timeline_sources: std::collections::BTreeMap<String, String>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub region_attachments: Vec<String>,
    pub attachments: crate::SharedVec<Attachment>,
    #[serde(default)]
    pub controls: Arc<std::collections::BTreeMap<String, ControlShape>>,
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

    /// Imported sequence positions use the original attachment space.
    pub fn attachment_has_static_positions(&self, attachment: &Attachment) -> bool {
        self.sequences
            .get(&attachment.id)
            .is_some_and(|s| s.frames.iter().any(|f| f.positions.is_some()))
    }

    /// An unused mesh attachment can change slots without rewriting skin or animation data.
    pub fn can_transfer_attachment(&self, a: &Attachment, has_animated_positions: bool) -> bool {
        !a.mesh_id.is_empty()
            && !self
                .skins
                .iter()
                .flat_map(|s| &s.entries)
                .any(|e| e.attachment_id == a.id)
            && !self.attachment_has_static_positions(a)
            && !has_animated_positions
            && !self.sequences.contains_key(&a.id)
            && !self
                .timeline_sources
                .iter()
                .any(|(target, source)| target == &a.id || source == &a.id)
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
            .chain(self.attachments.iter().map(|v| v.id.as_str()))
    }
}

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
    pub id: String,
    /// Setup drawing priority within the owning Part's drawing group.
    #[serde(default)]
    pub draw_order: i32,
    /// Preserve historical group-member ties for old documents with interleaved alternatives.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_attachment_ties: bool,
    pub name: String,
    pub bone_id: String,
    pub placeholders: Vec<Placeholder>,
    pub setup_placeholder_id: Option<String>,
    pub color: [f32; 4],
}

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
    pub id: String,
    pub name: String,
}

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
    pub id: String,
    pub name: String,
    pub entries: Vec<SkinEntry>,
}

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
    pub slot_id: String,
    pub placeholder_id: String,
    pub attachment_id: String,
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
    pub skin: Skin,
    pub bones: Option<Vec<String>>,
    pub constraints: Option<Vec<String>>,
}

/// Geometry and playback inputs associated with one skeletal attachment.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct RigAttachmentRecord {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub region: bool,
    pub attachment: Attachment,
    pub control: Option<ControlShape>,
    pub sequence: Option<AttachmentSequence>,
    pub timeline_source: Option<String>,
}

/// Associates drawable geometry or a control shape with a slot.
#[derive(
    Serialize,
    Deserialize,
    Clone,
    Debug,
    PartialEq,
    zipzi_api_derive::ApiShape,
    zipzi_api_derive::BinaryWire,
)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub slot_id: String,
    pub mesh_id: String,
    /// Legacy import payload, consumed when the geometry enters the document.
    pub weights: Option<Vec<WeightedVertex>>,
}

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
    pub vertex_id: VertexId,
    pub influences: Vec<BoneInfluence>,
}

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
    pub bone_id: String,
    pub local: Vec2,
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
    pub vertices: crate::SharedVec<MeshSkinVertex>,
}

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
    pub vertex_id: VertexId,
    pub influences: Vec<MeshSkinInfluence>,
}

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
    pub bind: BoneInfluence,
}

impl MeshSkinning {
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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, zipzi_api_derive::ApiShape)]
pub struct Bone {
    pub id: String,
    pub name: String,
    pub parent_id: Option<String>,
    pub length: f32,
    pub inherit: Inherit,
    pub setup: BoneLocal,
}

/// A bone and its optional authored viewport appearance.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, zipzi_api_derive::ApiShape)]
pub struct BoneRecord {
    pub part_id: PartId,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub skin_required: bool,
    pub bone: Bone,
    pub display: Option<BoneDisplay>,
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
    pub attachments: Vec<RigAttachmentRecord>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skeletal_constraints: Vec<RigConstraint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin_settings: Option<SkinSettings>,
}

#[derive(
    Serialize, Deserialize, Clone, Copy, Debug, Default, Eq, PartialEq, zipzi_api_derive::ApiShape,
)]
pub enum Inherit {
    #[default]
    Normal,
    OnlyTranslation,
    NoRotationOrReflection,
    NoScale,
    NoScaleOrReflection,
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
    pub x: f32,
    pub y: f32,
    pub rotation: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub shear_x: f32,
    pub shear_y: f32,
}

impl Default for BoneLocal {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            rotation: 0.,
            scale_x: 1.,
            scale_y: 1.,
            shear_x: 0.,
            shear_y: 0.,
        }
    }
}

impl BoneLocal {
    pub fn is_finite(self) -> bool {
        [
            self.x,
            self.y,
            self.rotation,
            self.scale_x,
            self.scale_y,
            self.shear_x,
            self.shear_y,
        ]
        .into_iter()
        .all(f32::is_finite)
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
    pub vertices: Vec<Vec2>,
    pub kind: ControlKind,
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
    Point {
        rotation: f32,
    },
    BoundingBox,
    Path {
        closed: bool,
        constant_speed: bool,
        lengths: Vec<f32>,
    },
}
