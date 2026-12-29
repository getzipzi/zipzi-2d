//! CPU animation state. The authoring document is copied once; advancing a
//! preview never edits it or the owning SDK session.

pub use zipzi_eval::range_events::{AnimationRangeEvents, AnimationRangeProgress, RangeEventIndex};
mod mesh_deform_sample;
pub use mesh_deform_sample::{
    sample_mesh_deform, MeshDeformPose, MeshDeformSample, MeshDeformSpace,
};
mod eye_blink;
mod motion;
pub mod skeletal;
pub use motion::{canonical_motion_seek_time, represented_timeline_frame};
pub use zipzi_core::curve::{
    compile_motion_auto_smooth, motion_easing_controls, motion_frame_step_boundary,
    motion_frame_step_time, MotionCurveError,
};
pub mod playback;
mod replay;
mod seek_cache;
pub use seek_cache::SeekCacheStats;
pub use zipzi_core::curve::{
    motion_bezier_parameter, motion_bezier_time_is_monotonic, sample_motion_curve,
    sample_motion_curve_base, sample_motion_segment, CompiledCurve, CompiledSegment,
};
pub mod diagnostics;
mod function_trace;
pub use function_trace::{ConstraintDecision, Contribution, FunctionTrace, Participation};
mod motion_preview;
mod motion_runtime;
mod motion_tracks;
mod parameter_values;
mod physics;
pub use physics::{
    CallState, PhysicsOutputSnapshot, PhysicsPreview, PhysicsRigSnapshot, StateAddress,
};
mod pose;
pub use motion_preview::{
    AutomaticEffects, MotionEventFired, MotionOperation, MotionOperationKind,
    MotionPlaybackPosition, MotionPreview, MotionSnapshot, PlaybackInspector,
    PreviewGeometryTimings,
};
mod clip_selection;
pub use clip_selection::ClipFilter;
mod motion_editing_preview;
pub use motion_editing_preview::MotionEditingPreview;

mod expression;
pub use expression::ExpressionTransition;
mod expression_preview;
pub use expression_preview::{ExpressionPreview, RuntimeSnapshot};
use thiserror::Error;

/// Scheduling, replay-limit and evaluation failures in detached animation previews.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum AnimationError {
    /// The requested expression UUID does not exist.
    #[error("expression {0} does not exist")]
    MissingExpression(String),
    /// The requested motion UUID does not exist.
    #[error("motion {0} does not exist")]
    MissingMotion(String),
    /// No registration exists at the exact group name and zero-based index.
    #[error("motion registration {group}[{index}] does not exist")]
    MissingMotionEntry {
        /// Requested model3 motion group name.
        group: String,
        /// Requested zero-based entry index.
        index: usize,
    },
    /// The motion contains an unresolved imported target.
    #[error("motion {motion_id} has unresolved {category} target {runtime_id}")]
    UnresolvedMotionTarget {
        /// Source motion UUID.
        motion_id: String,
        /// Imported target category.
        category: String,
        /// Unresolved runtime ID from the source asset.
        runtime_id: String,
    },
    /// The expression contains an unresolved imported parameter.
    #[error("expression {expression_id} has unresolved parameter {runtime_id}")]
    UnresolvedParameter {
        /// Source expression UUID.
        expression_id: String,
        /// Unresolved runtime ID from the source asset.
        runtime_id: String,
    },
    /// A time/delta is invalid, or a Physics/input parameter value is nonfinite.
    #[error("invalid preview time or delta")]
    InvalidTime,
    /// An activation/input time precedes the current preview time.
    #[error("cannot insert an activation before the current preview time")]
    PastActivation,
    /// The requested time multiplied by 60 exceeds one million replay steps.
    #[error("seek would require more than one million replay steps")]
    SeekLimit,
    /// The estimated motion event batch exceeds one million events.
    #[error("advance would produce more than one million motion events")]
    EventLimit,
    /// The seek progress callback returned false; playback and cache remain unchanged.
    #[error("animation seek was cancelled")]
    SeekCancelled,
    /// Core evaluation failed, or a parameter UUID/value is invalid for the operation.
    #[error("geometry evaluation failed: {0}")]
    Evaluation(String),
}

mod model_opacity;
pub use model_opacity::apply_model_opacity;
