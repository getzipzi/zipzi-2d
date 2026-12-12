//! Freehand selection owns its sampling, completion, overlay and hint declaration.
use super::{
    OverlaySnapshot,
    gesture::Press,
    hints::*,
    region::{LassoPath, select_click, select_region},
};
use crate::{CommandId, ComponentRef, Document, HitTarget};
use anyhow::Result;

pub(super) struct LassoGesture {
    pub press: Press,
    points: LassoPath,
    pub(super) target: Option<HitTarget>,
    disabled_control: bool,
}
impl LassoGesture {
    pub fn new(press: Press, target: Option<HitTarget>, disabled_control: bool) -> Self {
        let points = LassoPath::new(press.point);
        Self {
            press,
            points,
            target,
            disabled_control,
        }
    }
    pub fn update(&mut self) {
        self.points.sample(self.press.current);
    }
    pub fn finish(
        &mut self,
        document: &mut Document,
        components: &mut Vec<ComponentRef>,
    ) -> Result<()> {
        if self.press.dragged {
            if let Some(region) = self.points.finish(self.press.current) {
                select_region(components, document, &self.press, &region)?;
            }
        } else {
            select_click(
                components,
                document,
                &self.press,
                &self.target,
                self.disabled_control,
            )?;
        }
        Ok(())
    }
    pub fn overlay(&self, out: &mut OverlaySnapshot) {
        if self.press.dragged {
            self.points.overlay(self.press.current, out);
        }
    }
}
pub(super) const IDLE_HINTS: &[InteractionHint] = &[
    InteractionHint::Drag(HintAction::LassoSelect),
    InteractionHint::Shift(HintAction::AddSelection),
    InteractionHint::Alt(HintAction::RemoveSelection),
    InteractionHint::Command(CommandId::SelectTool),
];
pub(super) const CAPTURE_HINTS: &[InteractionHint] = &[
    InteractionHint::Drag(HintAction::LassoSelect),
    InteractionHint::Shift(HintAction::AddSelection),
    InteractionHint::Alt(HintAction::RemoveSelection),
    InteractionHint::Command(CommandId::CancelGesture),
];
