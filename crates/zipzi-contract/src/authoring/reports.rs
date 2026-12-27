//! Sourced authoring query results. All object references use stable document IDs.
use crate::{
    authoring::ObjectKind,
    document::MotionEvent,
    kernel_commands::MotionKeyRef,
    model::{Status, Vec2},
    skeleton::SkeletalNode,
};
use serde::{Deserialize, Serialize};
use zipzi_api_derive::ApiShape;

/// Clip metadata for discovery, in document order. Counts include skeletal tracks.
#[derive(Debug, Serialize, Deserialize, ApiShape)]
pub struct MotionSummary {
    pub id: String,
    pub name: String,
    pub duration: f32,
    pub fps: f32,
    pub looping: bool,
    /// Actual loop period including the final frame, in seconds. None for a one-shot clip.
    pub loop_period: Option<f32>,
    pub track_count: usize,
    pub event_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum MotionTrackKind {
    Numeric,
    Attachment,
    DrawOrder,
    PhysicsReset,
    Sequence,
    Warp,
    MeshDeform,
    SourceDeform,
}

/// Track identity and routing without key payloads.
#[derive(Debug, Serialize, Deserialize, ApiShape)]
pub struct MotionTrackSummary {
    pub id: String,
    pub clip: String,
    pub kind: MotionTrackKind,
    /// Stable target ID for a skeletal track with an owner, e.g. the Slot for an attachment.
    pub target_id: Option<String>,
    /// Typed routing for an ordinary curve, including unresolved imported targets.
    pub curve_target: Option<crate::document::MotionTrackTarget>,
    /// Authored channel of a skeletal scalar track.
    pub channel: Option<crate::skeleton::Channel>,
    pub key_count: usize,
}

#[derive(Debug, Default, Serialize, Deserialize, ApiShape)]
pub struct AnimationRangeEvents {
    pub tail: Vec<MotionEvent>,
    pub full_cycles: u64,
    pub cycle_events: Vec<MotionEvent>,
    pub head: Vec<MotionEvent>,
}
impl AnimationRangeEvents {
    pub fn count(&self) -> u128 {
        self.tail.len() as u128
            + u128::from(self.full_cycles) * self.cycle_events.len() as u128
            + self.head.len() as u128
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize, ApiShape)]
#[serde(rename_all = "snake_case")]
pub enum MeshDeformSpace {
    MeshLocal,
    BoneLocal,
}

#[derive(Debug, PartialEq, Serialize, Deserialize, ApiShape)]
pub struct MeshDeformSample {
    pub space: MeshDeformSpace,
    /// Rigid mesh position before its authored deform track. Weighted edits
    /// address the displacement from an influence bind point and use zero.
    pub base: Vec2,
    pub offset: Vec2,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, ApiShape)]
pub struct WarpGridPreviewMetrics {
    pub shapes: usize,
    pub samples_per_shape: usize,
    pub maximum_sample_error: f64,
    pub controller_shapes: usize,
    pub controller_samples_per_shape: usize,
    pub maximum_controller_error: Option<f64>,
}

/// Admission verdict returned by `QueryMotionIntervals` for a batch of outgoing keys.
#[derive(Debug, Serialize, Deserialize, ApiShape)]
pub struct MotionIntervalReport {
    /// Per-key interval lookups and individual admission errors, in request order.
    pub intervals: Vec<MotionIntervalRow>,
    /// Includes clip-wide constraints, such as incompatible locked restricted Beziers.
    pub batch_error: Option<Status>,
}
/// Outgoing interval lookup and admission status for one requested start key.
#[derive(Debug, Serialize, Deserialize, ApiShape)]
pub struct MotionIntervalRow {
    /// Requested start key reference.
    pub key: MotionKeyRef,
    /// Stable ID of the interval's end key, used by `MotionCurveEditBezierHandle`, or None for a final key.
    pub end: Option<String>,
    /// Reason this interval rejects the queried action, or None when admitted.
    pub error: Option<Status>,
}

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, ApiShape,
)]
#[serde(tag = "domain", content = "value", rename_all = "snake_case")]
pub enum DependencyRole {
    Object(ObjectKind),
    Special(DependencySpecial),
}
#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, ApiShape,
)]
#[serde(rename_all = "snake_case")]
pub enum DependencySpecial {
    Document,
    Placeholder,
    GlueBinding,
    Unresolved,
}
#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, ApiShape)]
pub struct DependencyNode {
    pub kind: DependencyRole,
    pub id: String,
}
impl DependencyNode {
    pub fn object(kind: ObjectKind, id: &str) -> Self {
        Self {
            kind: DependencyRole::Object(kind),
            id: id.into(),
        }
    }
    pub fn special(kind: DependencySpecial, id: &str) -> Self {
        Self {
            kind: DependencyRole::Special(kind),
            id: id.into(),
        }
    }
    pub fn unresolved(category: &str, value: &str) -> Self {
        Self::special(
            DependencySpecial::Unresolved,
            &format!("{category}:{value}"),
        )
    }
}
fn node(k: ObjectKind, id: &str) -> DependencyNode {
    DependencyNode::object(k, id)
}
impl From<SkeletalNode<'_>> for DependencyNode {
    fn from(value: SkeletalNode<'_>) -> Self {
        let k = match value {
            SkeletalNode::Motion(_) => ObjectKind::Motion,
            SkeletalNode::Bone(_) => ObjectKind::Bone,
            SkeletalNode::Slot(_) => ObjectKind::Slot,
            SkeletalNode::Mesh(_) => ObjectKind::Mesh,
            SkeletalNode::Texture(_) => ObjectKind::Asset,
            SkeletalNode::Control(_) => ObjectKind::ControlShape,
            SkeletalNode::Skin(_) => ObjectKind::Skin,
            SkeletalNode::Constraint(_) => ObjectKind::SkeletalConstraint,
            SkeletalNode::Placeholder(id) => {
                return Self::special(DependencySpecial::Placeholder, id)
            }
        };
        node(k, value.id())
    }
}

#[derive(
    Debug, Clone, Copy, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, ApiShape,
)]
#[serde(rename_all = "snake_case")]
pub enum DependencyRelation {
    DeformParent,
    /// Independent setup and ordinary parameter pose sampled by a root bone.
    SurfaceAnchor,
    RigParent,
    Skinning,
    DrawMember,
    Mask,
    HitArea,
    Reference,
    GlueA,
    GlueB,
    BindingTarget,
    BlendTarget,
    ParameterAxis,
    MotionWrites,
    Contains,
    Resource,
    ExpressionWrites,
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd, Hash, Serialize, Deserialize, ApiShape)]
pub struct DependencyEdge {
    pub source: DependencyNode,
    pub relation: DependencyRelation,
    pub target: DependencyNode,
}

/// Document dependencies to inspect before changing a bone's parent.
#[derive(Debug, Serialize, Deserialize, ApiShape)]
pub struct BoneDependencyReport {
    /// Other objects that depend on the bone or its descendants, including relevant motion clips.
    pub affected: Vec<DependencyNode>,
    /// Directed relationships explaining why each dependent appears in the report.
    pub evidence: Vec<DependencyEdge>,
}

#[derive(Debug, Serialize, Deserialize, ApiShape)]
pub struct InfluencePath {
    pub nodes: Vec<DependencyNode>,
    pub relations: Vec<DependencyRelation>,
    pub blend: bool,
}
#[derive(Debug, Default, Serialize, Deserialize, ApiShape)]
pub struct InfluenceReport {
    pub paths: Vec<InfluencePath>,
    pub path_count: usize,
    pub unique_targets: usize,
    /// Counts cover the explored prefix when the depth or work limit is reached.
    pub truncated: bool,
    pub next_offset: Option<usize>,
}

#[derive(Default, Debug, Serialize, Deserialize, ApiShape)]
pub struct AnimationDeletionImpact {
    pub removed: Vec<DependencyNode>,
    pub migrated_to_root: Vec<DependencyNode>,
    pub preserved: Vec<DependencyNode>,
    pub retained_resources: Vec<DependencyNode>,
    pub blocked_by: Vec<DependencyNode>,
}

/// Result of selecting a writable non-neutral BlendShape sample.
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct BlendEditTarget {
    pub binding: String,
    pub sample: String,
    pub weight: f32,
}
#[derive(Debug, Clone, Serialize, Deserialize, ApiShape)]
pub struct ParameterExportDiagnostic {
    pub format: String,
    pub resource_id: Option<String>,
    pub code: String,
    pub message: String,
    pub introduced: bool,
}
