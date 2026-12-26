//! Detached playback descriptions and frame provenance. No authoring edits.
mod clip_preview;
mod evaluation;
mod fields;
mod onion;
mod playback;
mod provenance;
mod range;
mod resources;
mod session;
mod viewport_playback;
use crate::{
    AnimationFailure, AnimationPreviewMode, Document, DocumentId, Editor, LayoutTemplate,
    SceneSnapshot, SceneTexture, TimelineCandidateIdentity,
};
use anyhow::{Result, ensure};
pub use evaluation::{
    AnimationCanvasGeometry, AnimationEvaluated, AnimationEvaluator, AnimationPlayback,
    PlaybackFrame, PresentedFunctionTrace, TimelineEffectsSource,
};
pub use provenance::{AnimationIdentity, AnimationRequest, FunctionPreview};
pub use range::{AnimationRangeEvents, AnimationRangeProgress};
pub use resources::{ExpressionResource, ExpressionTrigger, MotionResource, MotionSelection};
use std::sync::Arc;
pub use viewport_playback::ViewportScene;
use zipzi_animation::ExpressionTransition;
use zipzi_animation::MotionPreview;
use zipzi_animation::MotionSnapshot;
use zipzi_sdk::{Snapshot, SourcedSnapshot};

pub struct AnimationSource {
    /// Only a typed physics inspector gesture can share geometry across drafts.
    pub(crate) physics_edit: Option<u64>,
    /// Captured model/resource pair with its exact published or inspector source.
    pub snapshot: Arc<SourcedSnapshot>,
    pub textures: Arc<[SceneTexture]>,
    /// A Timeline preview carries a complete, validated Draft snapshot.
    pub candidate: Option<Arc<SourcedSnapshot>>,
}

impl AnimationSource {
    pub fn document(&self) -> &zipzi_core::state::DocumentState {
        self.snapshot.snapshot.document()
    }

    pub(super) fn same_document(&self, other: &Self) -> bool {
        self.snapshot.source == other.snapshot.source
            && self.snapshot.snapshot.content_id() == other.snapshot.snapshot.content_id()
    }

    pub fn evaluation_snapshot(&self) -> &Snapshot {
        &self.candidate.as_ref().unwrap_or(&self.snapshot).snapshot
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AnimationPreviewEffects {
    pub expressions: bool,
    pub motion_fades: bool,
    pub physics: bool,
}

impl AnimationPreviewEffects {
    pub fn is_enabled(self) -> bool {
        self.expressions || self.motion_fades || self.physics
    }
}

#[derive(Clone, Default, PartialEq)]
pub struct AnimationSelection {
    pub inspected_field: Option<crate::TimelineChannelId>,
    pub(crate) inspected: Option<crate::ObjectRef>,
    pub(crate) selected_objects: Vec<crate::ObjectRef>,
    pub(crate) vertices: Vec<crate::ComponentRef>,
}

pub(crate) enum PlaybackMode {
    Timeline,
    ManualPhysics(ManualPhysicsPlayback),
}

pub(crate) struct ManualPhysicsPlayback {
    pub(crate) timeline_time: f32,
    pub(crate) timeline_edit_time: f32,
    pub(crate) cursor: Option<crate::CursorPhysicsPreview>,
}

impl PlaybackMode {
    pub(crate) fn cursor(&self) -> Option<&crate::CursorPhysicsPreview> {
        match self {
            Self::Timeline => None,
            Self::ManualPhysics(trial) => trial.cursor.as_ref(),
        }
    }

    pub(crate) fn cursor_mut(&mut self) -> Option<&mut crate::CursorPhysicsPreview> {
        match self {
            Self::Timeline => None,
            Self::ManualPhysics(trial) => trial.cursor.as_mut(),
        }
    }
}

pub struct AnimationSession {
    pub(crate) clip_preview: Option<clip_preview::ClipPreview>,
    pub physics_preview: crate::PhysicsPreviewSettings,
    pub(crate) mode: PlaybackMode,
    pub selection: AnimationSelection,
    pub motion: Option<MotionSelection>,
    pub expression: Option<String>,
    pub expressions: Vec<ExpressionTrigger>,
    pub time: f32,
    pub edit_time: f32,
    pub(crate) head_located: bool,
    pub preview_mode: AnimationPreviewMode,
    expressions_enabled: bool,
    motion_fades_enabled: bool,
    pub preview_loop: bool,
    /// Preview clock multiplier; never changes the authored motion timing.
    pub playback_speed: f32,
    pub candidate: Option<TimelineCandidateIdentity>,
    result_position: Option<zipzi_animation::MotionPlaybackPosition>,
    pub playing: bool,
    /// A paused loop scrub denotes the first cycle, including its right endpoint.
    pub loop_position: bool,
    pub presented: Option<Arc<MotionSnapshot>>,
    pub error: Option<AnimationFailure>,
    pub model_generation: u64,
    document_revision: u64,
    editor_state: Arc<zipzi_core::document::EditorState>,
    pub preview_generation: u64,
    pub(crate) frames: provenance::AnimationFramePipeline,
    scrubbing: bool,
    range_playback: Option<range::RangePlayback>,
    range_resume: Option<f32>,
    range_events: AnimationRangeEvents,
}
