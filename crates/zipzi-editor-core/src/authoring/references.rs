//! Editor session checks around the native reference authoring rules.
use super::*;
use anyhow::Result;
use zipzi_contract::authoring::ReferenceCapabilities;
use zipzi_contract::document::ReferenceCollection;
use zipzi_contract::document::ReferenceEdit;
use zipzi_contract::document::ReferenceFields;
use zipzi_contract::document::ReferenceSelectionField;

pub type ReferenceAuthoringCapabilities = super::SessionCapabilities<ReferenceCapabilities>;
fn is_reference_kind(kind: ObjectKind) -> bool {
    matches!(
        kind,
        ObjectKind::ModelParameterGroup
            | ObjectKind::ModelParameterMember
            | ObjectKind::ModelHitArea
            | ObjectKind::CdiCombinedSet
            | ObjectKind::CdiCombinedMember
    )
}
impl Document {
    pub fn reference_collection(&self, c: &ReferenceCollection) -> Result<Vec<ObjectRef>> {
        let model = self.model();
        Ok(model
            .reference_collection(c)?
            .into_iter()
            .filter_map(|id| {
                model
                    .reference_object_kind(&id)
                    .map(ObjectKind::from_sdk)
                    .filter(|&kind| is_reference_kind(kind))
                    .map(|kind| ObjectRef::new(kind, id))
            })
            .collect())
    }

    pub fn reference_authoring_capabilities(
        &self,
        object: &ObjectRef,
    ) -> Result<ReferenceAuthoringCapabilities> {
        anyhow::ensure!(
            is_reference_kind(object.kind),
            "Expected a reference object"
        );
        let k = object.kind.sdk_kind().unwrap();
        Ok(ReferenceAuthoringCapabilities {
            domain: self.model().reference_capabilities(k, &object.id)?,
            session_reason: self
                .gesture()
                .map(|_| AuthoringSessionReason::CandidateActive),
        })
    }
    pub fn reference_field_address(
        &self,
        id: &str,
    ) -> Result<crate::FieldCapture<ReferenceFields>> {
        self.capture_field(|document| Ok((id.into(), None, document.reference_fields(id)?)))
    }
    pub fn reference_selection_address(
        &self,
        owner: &str,
        field: ReferenceSelectionField,
    ) -> Result<crate::FieldCapture<(ReferenceSelectionField, Vec<String>)>> {
        self.capture_field(|document| {
            let value = document.reference_selection(owner, field)?.to_vec();
            Ok((owner.into(), None, (field, value)))
        })
    }
    pub fn plan_reference_field_patch(
        &self,
        a: &crate::FieldCapture<ReferenceFields>,
        f: ReferenceFields,
    ) -> Result<crate::EditPreview<zipzi_core::state::ReferenceOutcome>> {
        self.ensure_authoring_idle()?;
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit reference",
            Some(a.source),
            |commands| {
                commands.edit_reference(ReferenceEdit::Patch {
                    id: a.id.clone(),
                    expected: a.value.clone(),
                    fields: f,
                })
            },
        )?)
    }
    pub fn plan_reference_selection_patch(
        &self,
        a: &crate::FieldCapture<(ReferenceSelectionField, Vec<String>)>,
        targets: Vec<String>,
    ) -> Result<crate::EditPreview<zipzi_core::state::ReferenceOutcome>> {
        self.ensure_authoring_idle()?;
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit reference selection",
            Some(a.source),
            |commands| {
                commands.edit_reference(ReferenceEdit::ReplaceSelection {
                    owner: a.id.clone(),
                    field: a.value.0,
                    expected: a.value.1.clone(),
                    targets,
                })
            },
        )?)
    }
    pub fn plan_reference_authoring(
        &self,
        e: ReferenceEdit,
    ) -> Result<crate::EditPreview<zipzi_core::state::ReferenceOutcome>> {
        self.ensure_authoring_idle()?;
        Ok(crate::EditPreview::prepare(
            &self.session,
            "Edit reference",
            None,
            |commands| commands.edit_reference(e),
        )?)
    }
    pub fn execute_reference_authoring(
        &mut self,
        p: &crate::EditPreview<zipzi_core::state::ReferenceOutcome>,
    ) -> Result<OperationResult> {
        let receipt = self.publish_preview(p)?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.context.reconcile(&self.object_index());
        }
        Ok(self.authoring_result(receipt).with_preview(p))
    }
}
impl crate::Editor {
    pub fn plan_reference_authoring(
        &self,
        id: crate::DocumentId,
        e: ReferenceEdit,
    ) -> Result<crate::EditPreview<zipzi_core::state::ReferenceOutcome>> {
        self.ensure_authoring_target(id, "Reference")?;
        self.document().unwrap().plan_reference_authoring(e)
    }
    pub fn execute_reference_authoring(
        &mut self,
        id: crate::DocumentId,
        p: &crate::EditPreview<zipzi_core::state::ReferenceOutcome>,
    ) -> Result<OperationResult> {
        self.ensure_authoring_target(id, "Reference")?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|document| document.execute_reference_authoring(p))
    }
}
