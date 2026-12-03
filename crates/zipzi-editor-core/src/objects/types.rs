//! Object identities, panel payloads, and typed graph relationships.
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ObjectKind {
    Document,
    Part,
    Mesh,
    Deformer,
    Offscreen,
    DrawOrderGroup,
    Parameter,
    ParameterGroup,
    MeshBinding,
    BindingAxis,
    BindingSample,
    SceneBinding,
    GlueBinding,
    BlendBinding,
    BlendKeyTable,
    BlendConstraint,
    Glue,
    GlueVertexPair,
    ModelParameterGroup,
    ModelParameterMember,
    ModelHitArea,
    CdiCombinedSet,
    CdiCombinedMember,
    MotionGroup,
    MotionRegistration,
    MotionKey,
    MotionEvent,
    Motion,
    MotionTrack,
    Expression,
    ExpressionEntry,
    Physics,
    PhysicsGroup,
    PhysicsInput,
    PhysicsOutput,
    PhysicsNode,
    Pose,
    PoseGroup,
    PoseEntry,
    PoseLink,
    Texture,
    Attachment,
    Bone,
    Slot,
    Placeholder,
    Skin,
    ControlShape,
    RigConstraint,
    Unresolved,
}
impl ObjectKind {
    pub fn is_skeletal(self) -> bool {
        matches!(
            self,
            Self::Bone
                | Self::Slot
                | Self::Placeholder
                | Self::Skin
                | Self::ControlShape
                | Self::RigConstraint
        )
    }
    pub fn is_edit_target(self) -> bool {
        matches!(
            self,
            Self::Mesh | Self::Deformer | Self::Part | Self::Glue | Self::Offscreen
        )
    }
    pub fn supports_tree_state(self) -> bool {
        matches!(
            self,
            Self::Part
                | Self::Mesh
                | Self::Deformer
                | Self::Offscreen
                | Self::Glue
                | Self::Bone
                | Self::Slot
        )
    }
    pub fn is_binding(self) -> bool {
        matches!(
            self,
            Self::MeshBinding | Self::SceneBinding | Self::GlueBinding | Self::BlendBinding
        )
    }
}
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ObjectRef {
    pub kind: ObjectKind,
    pub id: String,
}
impl ObjectRef {
    pub fn new(kind: ObjectKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }
}
impl ObjectKind {
    pub(crate) fn skeletal_node(node: zipzi_core::skeleton::SkeletalNode<'_>) -> Self {
        use zipzi_core::skeleton::SkeletalNode::*;
        match node {
            Bone(_) => Self::Bone,
            Slot(_) => Self::Slot,
            Placeholder(_) => Self::Placeholder,
            Mesh(_) => Self::Mesh,
            Texture(_) => Self::Texture,
            Control(_) => Self::ControlShape,
            Skin(_) => Self::Skin,
            Constraint(_) => Self::RigConstraint,
        }
    }
}
impl From<zipzi_core::skeleton::SkeletalNode<'_>> for ObjectRef {
    fn from(node: zipzi_core::skeleton::SkeletalNode<'_>) -> Self {
        Self::new(ObjectKind::skeletal_node(node), node.id())
    }
}
impl From<zipzi_sdk::dependencies::DependencyNode> for ObjectRef {
    fn from(n: zipzi_sdk::dependencies::DependencyNode) -> Self {
        use zipzi_sdk::dependencies::{DependencyRole, DependencySpecial};
        let kind = match n.kind {
            DependencyRole::Object(k) => ObjectKind::from_sdk(k),
            DependencyRole::Special(s) => match s {
                DependencySpecial::GlueBinding => ObjectKind::GlueBinding,
                DependencySpecial::Placeholder => ObjectKind::Placeholder,
                DependencySpecial::Unresolved => ObjectKind::Unresolved,
                DependencySpecial::Document => ObjectKind::Document,
            },
        };
        Self::new(kind, n.id)
    }
}
#[derive(Clone, Debug)]
pub struct ObjectInfo {
    pub reference: ObjectRef,
    pub name: String,
    pub properties: Value,
    pub diagnostic: Option<String>,
    pub enabled: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationKind {
    ReferenceTarget,
    PartOwner,
    RigParent,
    DeformParent,
    Skinning,
    ParameterAxis,
    BindingTarget,
    BlendTarget,
    KeyTable,
    Constraint,
    Mask,
    GlueA,
    GlueB,
    DrawMember,
    Resource,
    Contains,
    ParameterGroup,
    MotionWrites,
    ExpressionWrites,
    EntryOf,
    PhysicsInput,
    PhysicsOutput,
    PhysicsSample,
    PoseMember,
    PoseLink,
    HitArea,
}
#[derive(Clone, Debug)]
pub struct Relation {
    pub source: ObjectRef,
    pub target: ObjectRef,
    pub kind: RelationKind,
    pub detail: String,
}
impl From<zipzi_sdk::dependencies::DependencyRelation> for RelationKind {
    fn from(relation: zipzi_sdk::dependencies::DependencyRelation) -> Self {
        use zipzi_sdk::dependencies::DependencyRelation as R;
        match relation {
            R::DeformParent => Self::DeformParent,
            R::RigParent => Self::RigParent,
            R::Skinning => Self::Skinning,
            R::DrawMember => Self::DrawMember,
            R::Mask => Self::Mask,
            R::HitArea => Self::HitArea,
            R::Reference => Self::ReferenceTarget,
            R::GlueA => Self::GlueA,
            R::GlueB => Self::GlueB,
            R::BindingTarget => Self::BindingTarget,
            R::BlendTarget => Self::BlendTarget,
            R::ParameterAxis => Self::ParameterAxis,
            R::MotionWrites => Self::MotionWrites,
            R::Contains => Self::Contains,
            R::Resource => Self::Resource,
            R::ExpressionWrites => Self::ExpressionWrites,
        }
    }
}

impl RelationKind {
    pub fn label(self, incoming: bool) -> &'static str {
        use RelationKind::*;
        match (self, incoming) {
            (ReferenceTarget, false) => "references",
            (ReferenceTarget, true) => "referenced by",
            (DrawMember, false) => "drawing member",
            (DrawMember, true) => "drawn in",
            (RigParent, false) => "parent",
            (RigParent, true) => "children",
            (PartOwner, false) => "belongs to Part",
            (PartOwner, true) => "owns",
            (DeformParent, false) => "deformed by",
            (DeformParent, true) => "deforms",
            (Skinning, false) => "weighted to",
            (Skinning, true) => "deforms through skinning",
            (ParameterAxis, false) => "drives binding axis",
            (ParameterAxis, true) => "parameter axis",
            (BindingTarget, false) => "drives target",
            (BindingTarget, true) => "driven by binding",
            (BlendTarget, false) => "adds BlendShape to",
            (BlendTarget, true) => "BlendShape source",
            (KeyTable, false) => "uses shared key table",
            (KeyTable, true) => "key table used by",
            (Constraint, false) => "uses constraint",
            (Constraint, true) => "constraint used by",
            (Mask, false) => "uses mask",
            (Mask, true) => "provides mask for",
            (GlueA, false) => "connects Mesh A",
            (GlueA, true) => "Glue endpoint A",
            (GlueB, false) => "connects Mesh B",
            (GlueB, true) => "Glue endpoint B",
            (Resource, false) => "uses resource",
            (Resource, true) => "resource used by",
            (Contains, false) => "contains",
            (Contains, true) => "contained in",
            (ParameterGroup, false) => "in parameter group",
            (ParameterGroup, true) => "group member",
            (MotionWrites, false) => "writes motion target",
            (MotionWrites, true) => "written by motion track",
            (EntryOf, false) => "entry of",
            (EntryOf, true) => "contains entry",
            (ExpressionWrites, false) => "writes expression parameter",
            (ExpressionWrites, true) => "written by expression",
            (PhysicsInput, false) => "reads physics input",
            (PhysicsInput, true) => "physics input to",
            (PhysicsSample, false) => "samples physics node",
            (PhysicsSample, true) => "sampled by physics output",
            (PhysicsOutput, false) => "writes physics output",
            (PhysicsOutput, true) => "physics output from",
            (PoseMember, false) => "switches Part",
            (PoseMember, true) => "switched by Pose",
            (PoseLink, false) => "links Part visibility",
            (PoseLink, true) => "visibility linked by Pose",
            (HitArea, false) => "hit area Mesh",
            (HitArea, true) => "used by hit area",
        }
    }
}
