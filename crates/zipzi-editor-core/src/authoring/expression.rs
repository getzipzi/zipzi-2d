//! Editor session adapter for the SDK's expression domain operations.
use super::*;
use anyhow::{Result, ensure};
use zipzi_contract::document::ExpressionEdit;
use zipzi_contract::document::ExpressionEntryFields;

impl Document {
    pub fn expression_authoring_capabilities(
        &self,
        object: &ObjectRef,
    ) -> Result<ExpressionAuthoringCapabilities> {
        ensure!(
            matches!(
                object.kind,
                ObjectKind::Expression | ObjectKind::ExpressionEntry
            ),
            "Expected an authorable expression object"
        );

        Ok(ExpressionAuthoringCapabilities {
            domain: self.model().expression_capabilities(&object.id)?,
            session_reason: self
                .gesture()
                .map(|_| AuthoringSessionReason::CandidateActive),
        })
    }
    pub fn plan_expression_authoring(
        &self,
        intent: ExpressionEdit,
    ) -> Result<crate::EditPreview<()>> {
        self.ensure_authoring_idle()?;
        Ok(EditPreview::prepare(
            &self.session,
            "Edit expression",
            None,
            |c| c.edit_expression(intent),
        )?)
    }
    pub fn execute_expression_authoring(
        &mut self,
        plan: &crate::EditPreview<()>,
    ) -> Result<OperationResult> {
        let receipt = self.publish_preview(plan)?;
        Ok(self.authoring_result(receipt).with_preview(plan))
    }
    pub fn expression_entry_address(
        &self,
        id: &str,
    ) -> Result<crate::FieldCapture<ExpressionEntryFields>> {
        self.capture_field(|document| {
            let (owner, entry) = document
                .expression_entry(id)
                .ok_or_else(|| zipzi_sdk::Status::error("MISSING_EXPRESSION_ENTRY", id))?;
            Ok((id.into(), Some(owner.id.clone()), entry.into()))
        })
    }
    pub fn begin_expression_entry_edit(
        &mut self,
        address: &crate::FieldCapture<ExpressionEntryFields>,
    ) -> Result<ExpressionEntryEditToken> {
        self.ensure_authoring_idle()?;
        ensure!(
            self.session.version() == address.source,
            "Expression source changed"
        );
        let token = ExpressionEntryEditToken(Uuid::new_v4());
        self.active_candidate = Some(ActiveCandidate::Edit(PendingEdit {
            kind: Gesture::ExpressionEntry(token.0),
            original: PendingOriginal::ExpressionEntry(address.clone()),
            edit: self
                .session
                .begin_draft("Edit expression entry", Some(address.source))?
                .interactive()?,
            preview: PreviewState::with_rig_pose(),
            changed: OnceLock::new(),
            topology_changed: false,
            draw_groups_changed: false,
            property_write: None,
        }));
        Ok(token)
    }

    pub(in crate::document) fn expression_edit_token(&self) -> Option<ExpressionEntryEditToken> {
        self.gesture().and_then(|pending| match pending.kind {
            Gesture::ExpressionEntry(id) => Some(ExpressionEntryEditToken(id)),
            _ => None,
        })
    }

    pub(crate) fn has_inspector_edit(&self) -> bool {
        self.property_edit_serial().is_some()
            || self.expression_edit_token().is_some()
            || self.scalar_curve_owner().is_some()
    }

    pub(in crate::document) fn finish_context_edit(&mut self) -> Result<()> {
        if self.expression_edit_token().is_some() || self.scalar_curve_owner().is_some() {
            self.cancel_edit();
            Ok(())
        } else {
            self.finish_edit()
        }
    }

    pub fn preview_expression_entry_edit(
        &mut self,
        token: ExpressionEntryEditToken,
        fields: ExpressionEntryFields,
    ) -> Result<()> {
        ensure!(
            self.expression_edit_token() == Some(token),
            "Expression edit expired"
        );
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        let PendingOriginal::ExpressionEntry(address) = &pending.original else {
            unreachable!()
        };
        let owner = address
            .owner
            .as_deref()
            .expect("expression owner")
            .to_owned();
        let before = pending.edit.read_snapshot()?;
        let expected = before
            .snapshot
            .document()
            .expression_entry(&address.id)
            .map(|(_, entry)| ExpressionEntryFields::from(entry))
            .ok_or_else(|| zipzi_sdk::Status::error("MISSING_EXPRESSION_ENTRY", &address.id))?;
        let references_changed = expected.target != fields.target;
        pending.edit.preview(|c| {
            c.edit_expression(ExpressionEdit::PatchEntry {
                id: address.id.clone(),
                expected,
                fields,
            })
        })?;
        pending.changed.take();
        let after = pending.edit.read_snapshot()?;
        self.invalidate_expression_projection();
        if !references_changed {
            self.refresh_expression_index(before.snapshot.content_id(), &after, &owner);
        }
        Ok(())
    }

    pub fn plan_expression_entry_patch(
        &self,
        address: &crate::FieldCapture<ExpressionEntryFields>,
        fields: ExpressionEntryFields,
    ) -> Result<crate::EditPreview<()>> {
        Ok(EditPreview::prepare(
            &self.session,
            "Edit expression entry",
            Some(address.source),
            |c| {
                c.edit_expression(ExpressionEdit::PatchEntry {
                    id: address.id.clone(),
                    expected: address.value.clone(),
                    fields,
                })
            },
        )?)
    }

    pub fn commit_expression_entry_edit(
        &mut self,
        token: ExpressionEntryEditToken,
    ) -> Result<OperationResult> {
        ensure!(
            self.expression_edit_token() == Some(token),
            "Expression edit expired"
        );
        let mut pending = self.take_gesture().unwrap();
        let PendingOriginal::ExpressionEntry(address) = &pending.original else {
            unreachable!()
        };
        let owner = address
            .owner
            .as_deref()
            .expect("expression owner")
            .to_owned();
        let references_changed = pending
            .edit
            .candidate_document()
            .expression_entry(&address.id)
            .unwrap()
            .1
            .target
            != address.value.target;
        let before = self.session.document();
        let draft = pending.edit.source();
        let result = pending.edit.commit_to(&mut self.session);
        if result.is_err() && pending.edit.is_active() {
            self.active_candidate = Some(ActiveCandidate::Edit(pending));
            return Err(result.unwrap_err().into());
        }
        if !result
            .as_ref()
            .is_ok_and(|receipt| receipt.kind != zipzi_sdk::PublicationKind::Unchanged)
        {
            self.invalidate_expression_projection();
            if !references_changed && let Some(after) = self.published_at(draft.base) {
                self.refresh_expression_index(draft, &after, &owner);
            }
        }
        let receipt = result?;
        self.consume_authoring_receipt(&receipt, Some(&before));
        Ok(self.authoring_result(receipt))
    }
}
