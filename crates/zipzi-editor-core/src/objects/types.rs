//! Object identities, presentation, and typed graph relationships.
use serde::{Deserialize, Serialize};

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
    pub(crate) fn from_parent(p: &zipzi_core::SpaceParentId) -> Self {
        match p {
            zipzi_core::SpaceParentId::Bone(id) => Self::new(ObjectKind::Bone, id),
            zipzi_core::SpaceParentId::Warp(id) => Self::new(ObjectKind::Deformer, id),
        }
    }
    pub(crate) fn space_parent(&self) -> zipzi_core::SpaceParentId {
        match self.kind {
            ObjectKind::Bone => zipzi_core::SpaceParentId::Bone(self.id.clone()),
            ObjectKind::Deformer => zipzi_core::SpaceParentId::Warp(self.id.clone()),
            _ => unreachable!("validated geometry parent"),
        }
    }
    pub fn new(kind: ObjectKind, id: impl Into<String>) -> Self {
        Self {
            kind,
            id: id.into(),
        }
    }

    pub fn from_deletion(object: &zipzi_contract::document::DeletionObject) -> Option<Self> {
        use zipzi_contract::document::DeletionKind as K;
        let kind = match object.kind {
            K::Mesh => ObjectKind::Mesh,
            K::Part => ObjectKind::Part,
            K::Deformer => ObjectKind::Deformer,
            K::Bone => ObjectKind::Bone,
            K::ControlShape => ObjectKind::ControlShape,
            K::Skin => ObjectKind::Skin,
            K::Glue => ObjectKind::Glue,
            K::Offscreen => ObjectKind::Offscreen,
            K::MeshBinding => ObjectKind::MeshBinding,
            K::SceneBinding => ObjectKind::SceneBinding,
            K::BlendBinding => ObjectKind::BlendBinding,
            K::Axis => ObjectKind::BindingAxis,
            K::Sample => ObjectKind::BindingSample,
            K::GluePair => ObjectKind::GlueVertexPair,
            K::HitArea => ObjectKind::ModelHitArea,
            K::DrawingGroup => ObjectKind::DrawOrderGroup,
            K::Motion => ObjectKind::Motion,
            K::MotionTrack => ObjectKind::MotionTrack,
            K::MotionKey => ObjectKind::MotionKey,
            K::Expression => ObjectKind::Expression,
            K::PoseEntry => ObjectKind::PoseEntry,
            K::GlueBinding => ObjectKind::GlueBinding,
            K::Parameter => ObjectKind::Parameter,
            K::ParameterFolder => ObjectKind::ParameterGroup,
            K::Texture => ObjectKind::Texture,
            K::Attachment => ObjectKind::Attachment,
            K::BlendKeyTable => ObjectKind::BlendKeyTable,
            K::BlendConstraint => ObjectKind::BlendConstraint,
            K::MotionGroup => ObjectKind::MotionGroup,
            K::MotionRegistration => ObjectKind::MotionRegistration,
            K::MotionEvent => ObjectKind::MotionEvent,
            K::ExpressionEntry => ObjectKind::ExpressionEntry,
            K::Pose => ObjectKind::Pose,
            K::PoseGroup => ObjectKind::PoseGroup,
            K::Physics => ObjectKind::Physics,
            K::PhysicsGroup => ObjectKind::PhysicsGroup,
            K::PhysicsInput => ObjectKind::PhysicsInput,
            K::PhysicsOutput => ObjectKind::PhysicsOutput,
            K::PhysicsNode => ObjectKind::PhysicsNode,
            K::ModelParameterGroup => ObjectKind::ModelParameterGroup,
            K::ModelParameterMember => ObjectKind::ModelParameterMember,
            K::CdiCombinedSet => ObjectKind::CdiCombinedSet,
            K::CdiCombinedMember => ObjectKind::CdiCombinedMember,
            K::PoseLink => ObjectKind::PoseLink,
            K::ExpressionTrack
            | K::ExpressionKey
            | K::CdiPart
            | K::DisplayInfo
            | K::ModelSettings => return None,
        };
        Some(Self::new(kind, &object.id))
    }
}
impl ObjectKind {
    pub(crate) fn skeletal_node(node: zipzi_core::skeleton::SkeletalNode<'_>) -> Self {
        use zipzi_core::skeleton::SkeletalNode::*;
        match node {
            Motion(_) => Self::Motion,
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
    pub diagnostic: Option<String>,
    pub enabled: Option<bool>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationKind {
    ReferenceTarget,
    PartOwner,
    RigParent,
    DeformParent,
    SurfaceAnchor,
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
            R::SurfaceAnchor => Self::SurfaceAnchor,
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
            (SurfaceAnchor, false) => "anchored to",
            (SurfaceAnchor, true) => "drives surface anchor",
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
