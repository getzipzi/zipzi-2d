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

/// The document's optional skeleton. Geometry and clips retain their document identities.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Rig {
    pub id: String,
    pub part_id: PartId,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub sequences: Arc<std::collections::BTreeMap<String, AttachmentSequence>>,
    #[serde(default)]
    pub timeline_sources: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub skin_required: Vec<String>,
    #[serde(default)]
    pub skin_bones: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub clips: Arc<std::collections::BTreeMap<String, RigClip>>,
    #[serde(default)]
    pub constraints: Vec<RigConstraint>,
    #[serde(default)]
    pub skin_constraints: std::collections::BTreeMap<String, Vec<String>>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub bone_display: std::collections::BTreeMap<String, BoneDisplay>,
    pub bones: Vec<Bone>,
    /// Setup drawing order, back to front.
    pub slots: Vec<Slot>,
    pub skins: Vec<Skin>,
    pub default_skin_id: Option<String>,
    /// Persistent setup skin layers in increasing priority.
    #[serde(default)]
    pub setup_skins: Vec<String>,
    /// Attachment IDs imported as rectangular image regions, drawn with an image icon.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub region_attachments: Vec<String>,
    pub attachments: crate::SharedVec<Attachment>,
    #[serde(default)]
    pub controls: Arc<std::collections::BTreeMap<String, ControlShape>>,
}

impl Rig {
    /// Bind points and imported position channels use the original attachment space.
    pub fn attachment_owns_positions(&self, attachment: &Attachment) -> bool {
        let source = self
            .timeline_sources
            .get(&attachment.id)
            .unwrap_or(&attachment.id);
        attachment.weights.is_some()
            || self
                .sequences
                .get(&attachment.id)
                .is_some_and(|s| s.frames.iter().any(|f| f.positions.is_some()))
            || self
                .clips
                .values()
                .any(|clip| clip.deforms.contains_key(source))
    }

    /// An unused rigid mesh attachment can change slots without rewriting skin or animation data.
    pub fn can_transfer_attachment(&self, a: &Attachment) -> bool {
        !a.mesh_id.is_empty()
            && !self
                .skins
                .iter()
                .flat_map(|s| &s.entries)
                .any(|e| e.attachment_id == a.id)
            && !self.attachment_owns_positions(a)
            && !self.sequences.contains_key(&a.id)
            && !self
                .timeline_sources
                .iter()
                .any(|(target, source)| target == &a.id || source == &a.id)
    }

    pub fn bone(&self, id: &str) -> Option<&Bone> {
        self.bones.iter().find(|bone| bone.id == id)
    }

    pub fn new(id: String, part_id: PartId, bones: Vec<Bone>) -> Self {
        Self {
            id,
            part_id,
            bone_display: Default::default(),
            bones,
            constraints: vec![],
            skin_constraints: Default::default(),
            clips: Default::default(),
            sequences: Default::default(),
            timeline_sources: Default::default(),
            skin_required: vec![],
            skin_bones: Default::default(),
            slots: Vec::new(),
            skins: Vec::new(),
            default_skin_id: None,
            setup_skins: vec![],
            region_attachments: Vec::new(),
            attachments: Default::default(),
            controls: Default::default(),
        }
    }

    pub fn clip_for_motion(&self, motion_id: &str) -> Option<(&str, &RigClip)> {
        self.clips.iter().find_map(|(name, clip)| {
            (clip.motion_id.as_deref() == Some(motion_id)).then_some((name.as_str(), clip))
        })
    }

    pub fn entity_ids(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.id.as_str())
            .chain(self.constraints.iter().map(|c| c.id.as_str()))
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

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Slot {
    pub id: String,
    pub name: String,
    pub bone_id: String,
    pub placeholders: Vec<Placeholder>,
    pub setup_placeholder_id: Option<String>,
    pub color: [f32; 4],
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Placeholder {
    pub id: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Skin {
    pub id: String,
    pub name: String,
    pub entries: Vec<SkinEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct SkinEntry {
    pub slot_id: String,
    pub placeholder_id: String,
    pub attachment_id: String,
}

/// Rigid geometry uses the referenced mesh’s space parent. Weighted geometry is
/// defined by its per-influence bind points; the imported mesh base shape is in model space.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Attachment {
    pub id: String,
    pub name: String,
    pub slot_id: String,
    pub mesh_id: String,
    pub weights: Option<Vec<WeightedVertex>>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct WeightedVertex {
    pub vertex_id: VertexId,
    pub influences: Vec<BoneInfluence>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct BoneInfluence {
    pub bone_id: String,
    pub local: Vec2,
    pub weight: f32,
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
    pub bone: Bone,
    pub display: Option<BoneDisplay>,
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
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, zipzi_api_derive::ApiShape)]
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
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct ControlShape {
    pub vertices: Vec<Vec2>,
    pub kind: ControlKind,
}
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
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
