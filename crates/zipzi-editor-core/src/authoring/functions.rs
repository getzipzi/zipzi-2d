//! The confirmation and the publication refer to the same hosted Draft.
use super::*;
use anyhow::{Result, ensure};
use zipzi_core::function::FunctionEdit;

/// A hosted draft can survive a tab change without a document revision change.
#[derive(Clone, Copy, Debug)]
pub struct FunctionTarget(u64);

impl Document {
    pub fn plan_function(&self, edit: FunctionEdit) -> Result<EditPreview<FunctionTarget>> {
        self.plan_functions(vec![edit])
    }
    pub fn plan_functions(&self, edits: Vec<FunctionEdit>) -> Result<EditPreview<FunctionTarget>> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "Finish the pending edit before changing calls"
        );
        Ok(EditPreview::prepare(
            &self.session,
            "Edit function",
            None,
            |c| {
                c.edit_function_batch(edits)
                    .map(|_| FunctionTarget(self.tabs.generation))
            },
        )?)
    }

    pub fn execute_function(
        &mut self,
        plan: &EditPreview<FunctionTarget>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_idle()?;
        ensure!(
            !self.has_pending_edit(),
            "The Timeline has an active gesture"
        );
        ensure!(
            self.tabs.generation == plan.outcome.0,
            "Function target changed"
        );
        let receipt = self.publish_preview(plan)?;
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
}
impl crate::Editor {
    pub fn execute_function(
        &mut self,
        document: crate::DocumentId,
        plan: &EditPreview<FunctionTarget>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_session(document, "Function")?;
        ensure!(
            !self.function_editor_enabled()
                || matches!(
                    self.edit_target(),
                    crate::EditTarget::Motion
                        | crate::EditTarget::Character
                        | crate::EditTarget::Definition
                ),
            "Choose an editable function"
        );
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| doc.execute_function(plan))
    }
}

impl Document {
    pub fn plan_mapped_key(
        &self,
        call: &str,
        track: &str,
        value: f32,
    ) -> Result<crate::EditPreview<FunctionTarget>> {
        use anyhow::anyhow;
        self.ensure_authoring_idle()?;
        ensure!(!self.has_pending_edit(), "Finish the pending edit first");
        let view = self
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter view"))?;
        let mapping = view
            .mapped_motions(&self.skeletal_document())
            .into_iter()
            .find(|m| m.call == call)
            .ok_or_else(|| anyhow!("Missing motion call"))?;
        let row = mapping
            .tracks
            .iter()
            .find(|r| r.track == track)
            .ok_or_else(|| anyhow!("Missing source track"))?;
        ensure!(
            row.projection.is_some(),
            "Edit this track in its source motion"
        );
        let edit = zipzi_sdk::MotionCurveEdit::WriteBoneKey {
            bone: row.bone.clone(),
            channel: row.channel,
            track_id: row.track.clone(),
            key_id: uuid::Uuid::new_v4().to_string(),
            time: mapping.seconds,
            value: Some(value),
        };
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit mapped source key",
            None,
            |c| {
                c.edit_motion_curve(&mapping.source.clip, edit)
                    .map(|_| FunctionTarget(self.tabs.generation))
            },
        )?)
    }
}
