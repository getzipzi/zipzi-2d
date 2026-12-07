//! Editor session coordination; scene rules and copy closures live in the SDK.
use super::*;
use anyhow::Result;
use zipzi_contract::authoring::SceneCapabilities;
use zipzi_contract::document::SceneEdit;
use zipzi_contract::document::SceneField;
use zipzi_contract::document::SceneFieldValue;

pub type SceneAuthoringCapabilities = super::SessionCapabilities<SceneCapabilities>;

impl Document {
    pub fn scene_authoring_capabilities(
        &self,
        object: &ObjectRef,
    ) -> Result<SceneAuthoringCapabilities> {
        anyhow::ensure!(
            matches!(
                object.kind,
                ObjectKind::Mesh
                    | ObjectKind::Deformer
                    | ObjectKind::Offscreen
                    | ObjectKind::Glue
                    | ObjectKind::DrawOrderGroup
            ),
            "Expected a scene object or drawing group"
        );
        let kind = object.kind.sdk_kind().unwrap();
        Ok(SceneAuthoringCapabilities {
            domain: self.model().scene_capabilities(kind, &object.id)?,
            session_reason: self
                .gesture()
                .map(|_| AuthoringSessionReason::CandidateActive),
        })
    }
    pub fn scene_field_address(
        &self,
        id: &str,
        field: SceneField,
    ) -> Result<crate::FieldCapture<zipzi_contract::document::SceneFieldValue>> {
        self.capture_field(|document| Ok((id.into(), None, document.scene_field(id, field)?)))
    }
    pub fn drawing_group_address(&self, owner: &str) -> Result<crate::FieldCapture<[i32; 2]>> {
        self.capture_field(|document| {
            let owner = if owner == document.id() { "" } else { owner };
            Ok((owner.into(), None, document.drawing_group_range(owner)?))
        })
    }
    pub fn plan_scene_field_patch(
        &self,
        address: &crate::FieldCapture<zipzi_contract::document::SceneFieldValue>,
        value: SceneFieldValue,
        clear_pairs: bool,
    ) -> Result<crate::EditPreview<zipzi_core::state::SceneOutcome>> {
        self.ensure_authoring_idle()?;
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit scene field",
            Some(address.source),
            |commands| {
                commands.edit_scene(
                    SceneEdit::Patch {
                        id: address.id.clone(),
                        expected: address.value.clone(),
                        value,
                        clear_glue_pairs: clear_pairs,
                    },
                    Default::default(),
                    &Default::default(),
                )
            },
        )?)
    }
    pub fn plan_drawing_range_patch(
        &self,
        address: &crate::FieldCapture<[i32; 2]>,
        range: [i32; 2],
    ) -> Result<crate::EditPreview<zipzi_core::state::SceneOutcome>> {
        self.ensure_authoring_idle()?;
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit drawing range",
            Some(address.source),
            |commands| {
                commands.edit_scene(
                    SceneEdit::SetDrawingRange {
                        owner: address.id.clone(),
                        expected: address.value,
                        range,
                    },
                    Default::default(),
                    &Default::default(),
                )
            },
        )?)
    }
    pub fn plan_scene_authoring(
        &self,
        intent: SceneEdit,
    ) -> Result<crate::EditPreview<zipzi_core::state::SceneOutcome>> {
        self.ensure_authoring_idle()?;
        let source = self.session.capture_authoring();
        let limits = Default::default();
        Ok(crate::EditPreview::convert(
            &source,
            "Edit scene",
            limits,
            &Default::default(),
            move |commands, control| commands.edit_scene(intent, limits, control),
        )?)
    }
    pub fn execute_scene_authoring(
        &mut self,
        plan: &crate::EditPreview<zipzi_core::state::SceneOutcome>,
    ) -> Result<OperationResult> {
        self.execute_scene_preview(plan)
    }
    pub(super) fn execute_scene_preview<T>(
        &mut self,
        plan: &crate::EditPreview<T>,
    ) -> Result<OperationResult> {
        let receipt = self.publish_preview(plan)?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.context.reconcile(&self.object_index());
        }
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
}
impl crate::Editor {
    pub fn plan_scene_authoring(
        &self,
        id: crate::DocumentId,
        intent: SceneEdit,
    ) -> Result<crate::EditPreview<zipzi_core::state::SceneOutcome>> {
        self.ensure_authoring_target(id, "Scene")?;
        self.document().unwrap().plan_scene_authoring(intent)
    }
    pub fn execute_scene_authoring(
        &mut self,
        id: crate::DocumentId,
        plan: &crate::EditPreview<zipzi_core::state::SceneOutcome>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_target(id, "Scene")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| document.execute_scene_authoring(plan))
    }
}
