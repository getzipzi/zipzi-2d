//! Runtime presentation ownership. Document navigation is stored separately.
use crate::{AnimationIdentity, CanvasFrame, ViewportBinding, ViewportMetrics};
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
    pub(super) animation_pointer: Option<crate::ViewportPoint>,
    pub(super) animation_hover: std::sync::Mutex<Option<super::objects::AnimationHoverCache>>,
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
        self.animation_pointer = None;
        *self.animation_hover.get_mut().unwrap() = None;
        self.animation_geometry = None;
    }
    pub fn next(&mut self) -> u64 {
        self.sequence += 1;
        self.sequence
    }
}
