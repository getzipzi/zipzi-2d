//! Runtime presentation ownership. Document navigation is stored separately.
use crate::{AnimationIdentity, CanvasFrame, ObjectRef, ViewportBinding, ViewportMetrics};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AnimationViewportIdentity {
    pub binding: ViewportBinding,
    pub content: AnimationIdentity,
    pub viewport_revision: u64,
    pub metrics: ViewportMetrics,
    pub request: u64,
}

#[derive(Default)]
pub(crate) struct ViewportPresentation {
    pub isolation: super::isolation::ViewportIsolation,
    pub sequence: u64,
    pub floor: u64,
    pub requested_artwork: Option<Arc<zipzi_core::DrawableFrame>>,
    pub requested_modeling: Option<(u64, u64)>,
    pub modeling: Option<CanvasFrame>,
    pub requested_animation: Option<(AnimationIdentity, u64)>,
    pub animation: Option<AnimationViewportIdentity>,
    pub animation_snapshot: Option<Arc<zipzi_animation::MotionSnapshot>>,
    pub(super) animation_brush_hover:
        Option<(crate::ViewportPoint, crate::CanvasSelectionOperation)>,
    pub(super) animation_bone_hover: Option<(
        AnimationViewportIdentity,
        ObjectRef,
        Option<(super::bone_handles::BoneHandle, f32)>,
    )>,
    pub animation_geometry: Option<(
        Arc<crate::AnimationCanvasGeometry>,
        crate::ViewportTransform,
    )>,
}
impl ViewportPresentation {
    pub fn invalidate(&mut self) {
        self.floor = self.sequence + 1;
        self.requested_artwork = None;
        self.requested_modeling = None;
        self.modeling = None;
        self.requested_animation = None;
        self.animation = None;
        self.animation_snapshot = None;
        self.animation_bone_hover = None;
        self.animation_brush_hover = None;
        self.animation_geometry = None;
    }
    pub fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
}
