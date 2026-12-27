//! CPU forward kinematics in model space. The compiled tree is immutable and poses are per caller.

pub use zipzi_contract::skeleton::*;
pub(crate) mod animation;
mod constraints;
mod trace;
pub use constraints::{
    BoneConstraintEffect, BonePhysicsOffset, EvaluatedPath, SkeletalPhysics, Spring,
};
pub use trace::*;
mod rig;
pub mod weights;
pub use rig::{
    CharacterInputs, DisplayedRigPose, PosedControlPath, PreparedRig, RigPoseChannels,
    RigPoseInput, SlotInputs, SlotSelection,
};

pub(crate) use rig::RigWorkspace;
pub use zipzi_eval::{
    ik_bend_positive, skin_vertex, BoneRotationBasis, BoneTree, BoneWorld, GeometryNode,
};
