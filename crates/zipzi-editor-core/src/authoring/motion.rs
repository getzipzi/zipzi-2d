//! Editor adapters attach selection hints without activating playback.
use super::*;
use anyhow::Result;
use zipzi_core::document::{AttachmentEdit, MotionEdit};
impl Document {
    pub fn plan_motion_authoring(&self, intent: MotionEdit) -> Result<crate::EditPreview<()>> {
        self.ensure_authoring_idle()?;
        Ok(EditPreview::prepare(
            &self.session,
            "Edit motion",
            None,
            |c| c.edit_motion(intent),
        )?)
    }
    pub fn execute_motion_authoring(
        &mut self,
        plan: &crate::EditPreview<()>,
    ) -> Result<OperationResult> {
        let receipt = self.publish_preview(plan)?;
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
    pub fn plan_attachment_authoring(
        &self,
        intent: AttachmentEdit,
    ) -> Result<crate::EditPreview<()>> {
        self.ensure_authoring_idle()?;
        Ok(EditPreview::prepare(
            &self.session,
            "Edit attachment",
            None,
            |c| c.edit_attachment(intent),
        )?)
    }
    pub fn execute_attachment_authoring(
        &mut self,
        plan: &crate::EditPreview<()>,
    ) -> Result<OperationResult> {
        let receipt = self.publish_preview(plan)?;
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
}

impl crate::Editor {
    pub fn plan_motion_authoring(
        &self,
        document: crate::DocumentId,
        intent: MotionEdit,
    ) -> Result<crate::EditPreview<()>> {
        self.ensure_animation_target(document)?;
        self.document().unwrap().plan_motion_authoring(intent)
    }
    pub fn execute_motion_authoring(
        &mut self,
        document: crate::DocumentId,
        plan: &crate::EditPreview<()>,
    ) -> Result<OperationResult> {
        self.ensure_animation_target(document)?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| document.execute_motion_authoring(plan))
    }
}
