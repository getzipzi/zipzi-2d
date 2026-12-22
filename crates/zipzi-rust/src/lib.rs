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
    document::MotionEvent,
    model::{Appearance, BlendMode, Status, Vec2},
    skeleton::BoneChannel,
};
pub use zipzi_eval::{
    model::{
        advance_batch, Activation, CompiledModel, CompositeDraw, Draw, DrawBatch, EditingSession,
        FrameBuffers, Instance, InstanceSnapshot, Layer, Material, MixMode, MotionHandle,
        MotionPlan, PlaybackEvent, RenderFrameView, RetainedFrame, SkinHandle, Timeline,
        TimelineSnapshot,
    },
    BoneWorld,
};
