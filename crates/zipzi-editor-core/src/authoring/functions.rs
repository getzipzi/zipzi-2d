//! The confirmation and the publication refer to the same hosted Draft.
use super::*;
use anyhow::{Result, ensure};
use zipzi_core::function::FunctionEdit;

impl Document {
    pub fn plan_function(&self, edit: FunctionEdit) -> Result<EditPreview<()>> {
        self.plan_functions(vec![edit])
    }
    pub fn plan_functions(&self, edits: Vec<FunctionEdit>) -> Result<EditPreview<()>> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "Finish the pending edit before changing calls"
        );
        Ok(EditPreview::prepare(
            &self.session,
            "Edit function",
            None,
            |c| c.edit_function_batch(edits),
        )?)
    }

    pub fn execute_function(&mut self, plan: &EditPreview<()>) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "The Timeline has an active gesture"
        );
        let receipt = self.publish_preview(plan)?;
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
}
impl crate::Editor {
    pub fn execute_function(
        &mut self,
        document: crate::DocumentId,
        plan: &EditPreview<()>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_target(document, "Function")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.execute_function(plan))
    }
}
