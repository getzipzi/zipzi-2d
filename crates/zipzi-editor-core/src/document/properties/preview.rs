use super::*;

impl Document {
    pub(crate) fn previews_mesh_render_properties(&self) -> bool {
        self.pending.as_ref().is_some_and(|pending| {
            matches!(&pending.original, PendingOriginal::Properties(object, _, _)
                if matches!(object.kind, ObjectKind::Mesh | ObjectKind::Slot))
                && !pending.topology_changed
        })
    }

    pub(crate) fn property_edit_serial(&self) -> Option<u64> {
        self.pending.as_ref().and_then(|p| match p.kind {
            Gesture::Properties(serial) => Some(serial),
            _ => None,
        })
    }

    pub(crate) fn property_edit_matches(&self, serial: u64, object: &ObjectRef) -> bool {
        self.property_edit_serial() == Some(serial)
            && self.pending.as_ref().is_some_and(|pending| {
                let PendingOriginal::Properties(target, _, scope) = &pending.original else {
                    return false;
                };
                target == object
                    && match scope {
                        PropertyScope::Object => true,
                        // A resource inspector also versions its Clip/Expression fields,
                        // whose default standalone scope is Object.
                        PropertyScope::Resource { revision } => {
                            *revision == self.model_generation()
                        }
                        _ => *scope == self.property_scope(object),
                    }
            })
    }

    pub(crate) fn validate_property_preview(
        &self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<()> {
        ensure!(
            patch.preview_key().is_some(),
            "Preview edits one property or the Warp grid group"
        );
        ensure!(
            patch.preview_write().is_some()
                && patch
                    .changes
                    .keys()
                    .all(|key| key.object_kind() == object.kind),
            "This property does not support preview"
        );
        self.validate_object_properties(object, patch)
    }

    pub(crate) fn begin_property_edit(
        &mut self,
        object: &ObjectRef,
        patch: &PropertyPatch,
    ) -> Result<u64> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.begin_property_candidate");
        self.validate_property_preview(object, patch)?;
        self.finish_edit()?;
        let original =
            if patch.preview_write() == Some(crate::property::PropertyWrite::DisplayColor) {
                patch.expected.clone()
            } else {
                Self::property_values_in(&self.session.document(), object, &patch.scope)?
            };
        self.next_property_edit += 1;
        let serial = self.next_property_edit;
        self.pending = Some(PendingEdit {
            kind: Gesture::Properties(serial),
            original: PendingOriginal::Properties(object.clone(), original, patch.scope.clone()),
            edit: self
                .session
                .begin_draft("Edit object property", None)?
                .interactive()?,
            preview: PreviewState::default(),
            changed: OnceLock::new(),
            topology_changed: !patch.preserves_structure(),
            draw_groups_changed: patch.affects_draw_groups(),
            property_write: patch.preview_write(),
        });
        Ok(serial)
    }

    pub(crate) fn update_property_edit(
        &mut self,
        object: &ObjectRef,
        serial: u64,
        patch: &PropertyPatch,
    ) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _benchmark_span = zipzi_core::benchmark::span("editor.update_property_candidate");
        ensure!(
            self.property_edit_matches(serial, object),
            "Property edit ended"
        );
        use crate::property::PropertyWrite;
        let write = self
            .pending
            .as_ref()
            .and_then(|p| p.property_write)
            .ok_or_else(|| anyhow!("Missing property preview strategy"))?;
        ensure!(
            patch.changes.is_empty() || patch.preview_write() == Some(write),
            "Property preview strategy changed"
        );
        let payload = if patch.changes.is_empty() {
            self.validate_property_baseline(object, patch)?;
            PropertyPayload::Unchanged
        } else {
            self.checked_payload(object, patch)?
        };
        let previous_revision = self.projection_revision;
        let pending = self.pending.as_mut().unwrap();
        if write == PropertyWrite::DisplayColor {
            let color = match payload {
                PropertyPayload::DisplayColor(color) => Some(color),
                PropertyPayload::Unchanged => None,
                _ => bail!("Invalid display color candidate"),
            };
            pending.edit.preview_from_baseline(|commands| {
                if let Some(color) = color {
                    display_color::apply(commands, object, color).map_err(|error| {
                        zipzi_core::Status::error("DISPLAY_COLOR", error.to_string())
                    })?;
                }
                Ok(())
            })?;
            pending.changed.take();
            self.invalidate_editor_state_projection();
            return Ok(());
        }
        match (write, payload) {
            // Returning to the baseline restores the captured snapshot, including
            // absent keyforms and neutral sentinels. No field write is needed.
            (_, PropertyPayload::Unchanged) => {
                pending.edit.preview_properties_from_baseline(
                    |_| Ok(()),
                    &mut pending.preview,
                    self.session.preview_values().clone(),
                )?;
            }
            (
                PropertyWrite::ExpressionEntry,
                PropertyPayload::Expression(zipzi_core::document::ExpressionEdit::PatchEntry {
                    id,
                    fields,
                    ..
                }),
            ) => {
                let expected = zipzi_contract::document::ExpressionEntryFields::from(
                    pending
                        .edit
                        .candidate_document()
                        .expression_entry(&id)
                        .unwrap()
                        .1,
                );
                pending.edit.preview(|commands| {
                    commands.edit_expression(zipzi_contract::document::ExpressionEdit::PatchEntry {
                        id,
                        expected,
                        fields,
                    })
                })?;
            }
            (PropertyWrite::Physics, PropertyPayload::Physics(patch)) => {
                // Validate before modifying the candidate so a rejected input keeps the gesture.
                let status = pending
                    .edit
                    .candidate_document()
                    .validate_physics_patch(&patch);
                ensure!(status.is_ok(), "{}: {}", status.code, status.message);
                pending.edit.patch_physics(&patch)?;
            }
            (PropertyWrite::MotionRegistration, PropertyPayload::Motion(intent)) => {
                pending
                    .edit
                    .preview_from_baseline(|commands| commands.edit_motion(intent))?;
                // Older libraries may gain missing root registrations on their first edit.
                pending.topology_changed |= pending.edit.candidate_document().motion_roots().len()
                    != self.session.document().motion_roots().len();
            }
            (PropertyWrite::ScalarPatch, PropertyPayload::Object(payload)) => {
                let scalar = Self::scalar_patch(&self.session.document(), object, patch, &payload)?;
                pending.edit.preview_property(
                    &scalar,
                    &mut pending.preview,
                    self.session.preview_values().clone(),
                )?;
            }
            (
                PropertyWrite::FromBaseline | PropertyWrite::BoneKeyformPose,
                payload @ PropertyPayload::Object(_),
            ) => {
                pending.edit.preview_properties_from_baseline(
                    |commands| Self::apply_properties(commands, object, patch, payload, None),
                    &mut pending.preview,
                    self.session.preview_values().clone(),
                )?;
            }
            _ => bail!("Property payload does not match its declared preview strategy"),
        }
        pending.changed.take();
        pending.draw_groups_changed |= patch.affects_draw_groups();
        pending.topology_changed |= !patch.preserves_structure();
        let structure_changed = pending.topology_changed;
        let keyform_order_changed = pending.draw_groups_changed;
        let bone_keyform = pending.edits_bone_keyform_values();
        if write == PropertyWrite::ExpressionEntry {
            let owner = self
                .session
                .document()
                .expression_entry(&object.id)
                .unwrap()
                .0
                .id
                .clone();
            self.invalidate_expression_projection();
            self.refresh_expression_index(previous_revision, &[owner]);
            return Ok(());
        }
        self.invalidate_projection(structure_changed);
        if bone_keyform {
            self.advance_object_index_revision(previous_revision);
        } else if !structure_changed {
            self.refresh_property_index(previous_revision, object, keyform_order_changed);
        }
        Ok(())
    }
}
