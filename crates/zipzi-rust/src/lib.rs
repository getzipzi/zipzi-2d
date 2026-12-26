//! Load an immutable model once. Actors share it and own their mutable state.
#![forbid(unsafe_code)]
#[cfg(feature = "authoring")]
mod authoring;
mod wire;
#[cfg(feature = "authoring")]
pub use authoring::*;
pub use wire::{GameModel, Texture, TextureLimits};
pub use zipzi_contract::{
    animation::{AnimationIssue, AnimationIssueCode, AnimationIssueScope},
    document::{ExpressionAsset, ModelTargetRef, MotionEvent, MotionRegistration},
    model::{Appearance, BlendMode, Status, Vec2},
    model::{Canvas, Parameter, ParameterKind, Part},
    skeleton::BoneChannel,
    skeleton::{Bone, ControlKind, Skin, Slot, SlotMember},
};
pub use zipzi_eval::{
    model::{
        advance_batch, Activation, Binding, Capabilities, CompiledModel, CompositeDraw, Draw,
        DrawBatch, EditingSession, FrameBuffers, HitRegistration, Instance, InstanceSnapshot,
        Layer, Lookup, Material, MixMode, MotionHandle, MotionPlan, ObjectKind, PlaybackEvent,
        RenderFrameView, RetainedFrame, SkinHandle, Timeline, TimelineSnapshot,
    },
    BoneWorld,
};
