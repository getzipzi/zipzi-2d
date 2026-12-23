//! Candidate edits, commit/cancel and history reconciliation.
use super::*;

impl PendingEdit {
    pub(super) fn edits_bone_keyform_values(&self) -> bool {
        !self.topology_changed
            && !self.draw_groups_changed
            && self.property_write == Some(crate::property::PropertyWrite::BoneKeyformPose)
    }

    fn property_index_target(&self) -> Option<crate::ObjectRef> {
        match &self.original {
            PendingOriginal::Properties(object, _, _) => Some(object.clone()),
            PendingOriginal::Controls(crate::control_edit::EditOriginal::Mesh(mesh))
                if self.kind == Gesture::Opacity =>
            {
                Some(crate::ObjectRef::new(crate::ObjectKind::Mesh, &mesh.id))
            }
            _ => None,
        }
    }
}

impl Document {
    pub(crate) fn previews_display_color(&self) -> bool {
        self.gesture().is_some_and(|edit| {
            edit.property_write == Some(crate::property::PropertyWrite::DisplayColor)
        })
    }

    /// Both gestures can update inspector inputs in place. Only existing
    /// keyforms preserve the binding index across cancellation.
    pub fn previews_bone_keyform_values(&self) -> bool {
        self.gesture().is_some_and(|pending| {
            pending.edits_bone_keyform_values() || matches!(pending.kind, Gesture::ParameterBone(_))
        })
    }

    pub(crate) fn begin_rotation_length_edit(&mut self, object: &crate::ObjectRef) -> Result<()> {
        self.ensure_editable(std::slice::from_ref(object))?;
        ensure!(
            self.model()
                .transform(&object.id)
                .is_some_and(|t| t.rotation().is_some()),
            "Select a Rotation"
        );
        self.finish_edit()?;
        let original = self
            .model()
            .editor_state()
            .rotation_bone_lengths
            .get(&object.id)
            .copied();
        self.active_candidate = Some(ActiveCandidate::Edit(PendingEdit {
            kind: Gesture::Controls,
            original: PendingOriginal::RotationLength(object.id.clone(), original),
            edit: self
                .session
                .begin_draft("Adjust rotation bone length", None)?
                .interactive()?,
            preview: PreviewState::with_rig_pose(),
            changed: OnceLock::new(),
            topology_changed: false,
            draw_groups_changed: false,
            property_write: None,
        }));
        Ok(())
    }

    pub(crate) fn preview_rotation_length(
        &mut self,
        object: &crate::ObjectRef,
        length: f32,
    ) -> Result<()> {
        ensure!(length.is_finite() && length > 0., "Invalid bone length");
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .ok_or_else(|| anyhow!("No bone length edit"))?;
        let PendingOriginal::RotationLength(id, original) = &pending.original else {
            return Err(anyhow!("Another edit is active"));
        };
        ensure!(*id == object.id, "Bone length target changed");
        let mut state = pending.edit.candidate_document().editor_state().clone();
        // Returning to the original length must also preserve absence of an override.
        if original.is_none() && (length - crate::deformer::ROTATION_BONE_LENGTH).abs() < 0.0001 {
            state.rotation_bone_lengths.remove(id);
        } else {
            state.rotation_bone_lengths.insert(id.clone(), length);
        }
        pending.changed.take();
        pending
            .edit
            .apply(|edit| Ok(edit.replace_editor_state(state)?))?;
        self.invalidate_projection(false);
        Ok(())
    }

    fn begin_gesture(&mut self, kind: Gesture) -> Result<()> {
        self.ensure_editable(&self.context.selections)?;
        let mesh = self
            .selected
            .clone()
            .ok_or_else(|| anyhow!("Select a layer first"))?;
        self.begin_mesh_gesture(kind, &mesh)
    }

    fn begin_mesh_gesture(&mut self, kind: Gesture, mesh: &str) -> Result<()> {
        let warp = kind == Gesture::BoneWeights && self.model().transform(mesh).is_some();
        self.ensure_editable(&[crate::ObjectRef::new(
            if warp {
                crate::ObjectKind::Deformer
            } else {
                crate::ObjectKind::Mesh
            },
            mesh,
        )])?;
        if self
            .gesture()
            .is_some_and(|pending| pending.kind == kind && pending.original.id() == mesh)
        {
            return Ok(());
        }
        self.finish_edit()?;
        let original = if warp {
            crate::control_edit::EditOriginal::Transform(
                self.model().transform(mesh).unwrap().clone(),
            )
        } else {
            crate::control_edit::EditOriginal::Mesh(
                self.session
                    .mesh(mesh)
                    .ok_or_else(|| anyhow!("Select a layer first"))?,
            )
        };
        let label = match kind {
            Gesture::Rename => "Rename layer",
            Gesture::Opacity => "Change opacity",
            Gesture::BoneWeights => "Edit bone weights",
            Gesture::Controls => "Edit canvas controls",
            Gesture::Properties(_)
            | Gesture::ExpressionEntry(_)
            | Gesture::ScalarCurve(..)
            | Gesture::ParameterBone(_)
            | Gesture::GlueWeights => {
                unreachable!()
            }
        };
        self.active_candidate = Some(ActiveCandidate::Edit(PendingEdit {
            kind,
            original: PendingOriginal::Controls(original),
            edit: self.session.begin_draft(label, None)?.interactive()?,
            preview: PreviewState::with_rig_pose(),
            changed: OnceLock::new(),
            topology_changed: false,
            draw_groups_changed: false,
            property_write: None,
        }));
        Ok(())
    }

    pub(crate) fn has_bone_weight_edit(&self) -> bool {
        self.gesture()
            .is_some_and(|p| p.kind == Gesture::BoneWeights)
    }
    pub(crate) fn preview_bone_weights(
        &mut self,
        mesh: &str,
        binding: zipzi_core::skeleton::MeshSkinning,
    ) -> Result<()> {
        self.begin_mesh_gesture(Gesture::BoneWeights, mesh)?;
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        let before = pending.edit.read_snapshot()?;
        let grid = before
            .snapshot
            .document()
            .transform(mesh)
            .and_then(|t| t.warp())
            .map(|w| [w.rows, w.columns]);
        let same_relations = before
            .snapshot
            .document()
            .geometry_skinning(mesh)
            .is_some_and(|old| old.referenced_bones() == binding.referenced_bones());
        ensure!(pending.original.id() == mesh, "Weight target changed");
        pending
            .edit
            .apply(|c| Ok(c.set_geometry_weights(mesh, Some(binding), grid)?))?;
        pending.changed.take();
        let after = pending.edit.read_snapshot()?;
        self.invalidate_projection(false);
        if same_relations {
            self.update_object_index(before.snapshot.content_id(), &after, |_, _| true);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn begin_control_edit(
        &mut self,
        targets: &[crate::control_edit::ControlEdit],
    ) -> Result<()> {
        self.begin_sampled_control_edit(targets, None)
    }

    pub(crate) fn begin_sampled_control_edit(
        &mut self,
        targets: &[crate::control_edit::ControlEdit],
        sampled: Option<crate::runtime_host::HostedDraft>,
    ) -> Result<()> {
        self.ensure_editable(&self.context.selections)?;
        self.ensure_editable(&targets.iter().map(|t| t.object.clone()).collect::<Vec<_>>())?;
        self.finish_edit()?;
        self.active_candidate = Some(ActiveCandidate::Edit(PendingEdit {
            kind: Gesture::Controls,
            original: PendingOriginal::Controls(crate::control_edit::EditOriginal::Batch(
                targets
                    .iter()
                    .map(|t| t.kept_children.as_ref().unwrap_or(&t.original).clone())
                    .collect(),
            )),
            edit: match sampled {
                Some(draft) => draft,
                None => self
                    .session
                    .begin_draft("Edit canvas controls", None)?
                    .interactive()?,
            },
            preview: PreviewState::with_rig_pose(),
            changed: OnceLock::new(),
            topology_changed: false,
            draw_groups_changed: false,
            property_write: None,
        }));
        Ok(())
    }
    pub(crate) fn preview_control_edit(
        &mut self,
        targets: &[crate::control_edit::ControlEdit],
        selected: &[crate::ComponentRef],
        change: crate::control_edit::ControlChange,
    ) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.preview_control_edit");
        let mesh_positions = crate::mesh_edit::positions(targets, selected, change)
            .map_err(|e| crate::mesh_edit::PreviewConstraint(e.to_string()))?;
        self.preview_controls_with(targets, mesh_positions, |target, sdk| {
            let ids = selected
                .iter()
                .filter(|c| c.object == target.object)
                .map(|c| c.id)
                .collect::<Vec<_>>();
            target.preview(sdk, &ids, change)
        })
    }

    pub(crate) fn preview_brush_edit(
        &mut self,
        targets: &[crate::control_edit::ControlEdit],
        displacement: &std::collections::HashMap<crate::ComponentRef, crate::ModelVector>,
    ) -> Result<()> {
        let mesh_positions = crate::mesh_edit::positions_with(targets, |target, id, _| {
            displacement
                .get(&crate::ComponentRef {
                    object: target.object.clone(),
                    id,
                })
                .copied()
        })
        .map_err(|e| crate::mesh_edit::PreviewConstraint(e.to_string()))?;
        self.preview_controls_with(targets, mesh_positions, |target, sdk| {
            target.preview_lattice_displacements(sdk, displacement)
        })
    }

    fn preview_controls_with(
        &mut self,
        targets: &[crate::control_edit::ControlEdit],
        mut mesh_positions: std::collections::HashMap<usize, Vec<zipzi_core::Vec2>>,
        preview: impl Fn(&crate::control_edit::ControlEdit, &mut zipzi_sdk::Commands<'_>) -> Result<()>,
    ) -> Result<()> {
        let pending = self.gesture().ok_or_else(|| anyhow!("No canvas edit"))?;
        ensure!(pending.kind == Gesture::Controls, "Another edit is active");
        self.invalidate_projection(targets.iter().any(|target| target.kept_children.is_some()));
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        pending.changed.take();
        let warp_shapes = |document: &zipzi_core::state::DocumentState| {
            targets
                .iter()
                .filter(|t| t.mesh().is_none())
                .map(|target| {
                    document
                        .transform(&target.object.id)
                        .and_then(|t| t.warp())
                        .map(|w| (w.rows, w.columns))
                })
                .collect::<Vec<_>>()
        };
        let before = pending.edit.read_snapshot()?;
        let before_warps = targets
            .iter()
            .any(|target| target.mesh().is_none())
            .then(|| warp_shapes(before.snapshot.document()));
        let mut apply = |sdk: &mut zipzi_sdk::Commands<'_>| -> Result<()> {
            for (index, target) in targets.iter().enumerate() {
                if let Some(positions) = mesh_positions.remove(&index) {
                    target.write_mesh(sdk, positions)?;
                } else {
                    preview(target, sdk)?;
                }
            }
            Ok(())
        };
        if targets
            .iter()
            .any(|target| target.mesh().is_some_and(|m| m.has_base_dependencies))
        {
            // Recompute bone-local points and sequence frames from the press values
            // so repeated previews cannot accumulate rounding or create no-op edits.
            pending.edit.preview_from_baseline(|sdk| {
                apply(sdk).map_err(|error| {
                    error
                        .downcast_ref::<zipzi_core::Status>()
                        .cloned()
                        .unwrap_or_else(|| {
                            zipzi_core::Status::error("EDITOR_COMMAND", error.to_string())
                        })
                })
            })?;
        } else {
            pending.edit.apply(apply)?;
        }
        let after = pending.edit.read_snapshot()?;
        if before_warps.is_some_and(|before| before != warp_shapes(after.snapshot.document())) {
            pending.topology_changed = true;
            let old = self.canvas_topology.get_mut().unwrap().take();
            let old_source = self.canvas_topology_source.get_mut().unwrap().take();
            if let Some(old) = old {
                *self.previous_canvas_topology.get_mut().unwrap() = Some(old);
                *self.previous_canvas_source.get_mut().unwrap() =
                    old_source.map(|(source, _)| source);
            }
            *self.changed_canvas_meshes.get_mut().unwrap() = None;
        }
        self.update_object_index(before.snapshot.content_id(), &after, |_, _| true);
        Ok(())
    }
    pub fn preview_name(&mut self, name: &str) -> Result<()> {
        self.begin_gesture(Gesture::Rename)?;
        self.invalidate_projection(true);
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        pending.changed.take();
        let result = pending.edit.rename_mesh(pending.original.id(), name);
        if result.is_err() {
            self.take_gesture();
        }
        Ok(result?)
    }

    pub fn preview_opacity(&mut self, opacity: f32) -> Result<()> {
        ensure!(
            opacity.is_finite() && (0.0..=1.0).contains(&opacity),
            "Opacity must be between 0 and 1"
        );
        self.begin_gesture(Gesture::Opacity)?;
        self.invalidate_projection(false);
        let pending = self
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        let before = pending.edit.read_snapshot()?;
        let draft = pending.edit.source();
        let object = crate::ObjectRef::new(crate::ObjectKind::Mesh, pending.original.id());
        pending.changed.take();
        let result = pending
            .edit
            .set_mesh_opacity(pending.original.id(), opacity);
        match result {
            Ok(()) => {
                let after = pending.edit.read_snapshot()?;
                self.refresh_property_index(before.snapshot.content_id(), &after, &object, false);
                Ok(())
            }
            Err(error) => {
                self.take_gesture();
                if let Some(after) = self.published_at(draft.base) {
                    self.refresh_property_index(draft, &after, &object, false);
                }
                Err(error.into())
            }
        }
    }

    pub(super) fn pending_changed(&self) -> bool {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.pending_changed");
        if self.manual_gesture().is_some_and(|pending| pending.changed) {
            return true;
        }
        self.gesture()
            .filter(|pending| pending.edit.is_active())
            .is_some_and(|pending| {
                *pending.changed.get_or_init(|| {
                    !pending
                        .original
                        .unchanged(&pending.edit.candidate_document())
                })
            })
    }

    pub fn finish_edit(&mut self) -> Result<()> {
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("editor.finish_edit");
        self.clear_mesh_generation_preview();
        if self.has_manual_mesh_gesture() {
            self.finish_manual_mesh_gesture()?;
        }
        if self
            .gesture()
            .is_some_and(|pending| !pending.edit.is_active())
        {
            self.cancel_edit();
            return Err(
                zipzi_core::Status::error("DRAFT_ENDED", "Edit candidate has ended").into(),
            );
        }
        if let Some(token) = self.expression_edit_token() {
            self.commit_expression_entry_edit(token)?;
            return Ok(());
        }
        let changed = self.pending_changed();
        let Some(mut pending) = self.take_gesture() else {
            return Ok(());
        };
        if !changed {
            self.restore_cancelled_gesture(&pending);
            return Ok(());
        }

        let before = self.session.document();
        let receipt = match pending.edit.commit_to(&mut self.session) {
            Ok(receipt) => receipt,
            Err(error) => {
                if pending.edit.is_active() {
                    self.active_candidate = Some(ActiveCandidate::Edit(pending));
                } else {
                    self.restore_cancelled_gesture(&pending);
                }
                return Err(error.into());
            }
        };
        self.consume_authoring_receipt(&receipt, Some(&before));
        if matches!(&pending.original, PendingOriginal::Properties(object, _, _) if object.kind == crate::ObjectKind::Parameter)
        {
            self.reconcile_parameter_preview()?;
        }
        Ok(())
    }

    pub fn cancel_edit(&mut self) {
        self.clear_mesh_generation_preview();
        if self.has_manual_mesh_gesture() {
            self.cancel_manual_mesh_gesture();
            return;
        }
        if let Some(pending) = self.take_gesture() {
            self.restore_cancelled_gesture(&pending);
        }
    }

    fn restore_cancelled_gesture(&mut self, pending: &PendingEdit) {
        if pending.property_write == Some(crate::property::PropertyWrite::DisplayColor) {
            self.invalidate_editor_state_projection();
        } else if matches!(pending.original, PendingOriginal::ExpressionEntry(_)) {
            self.invalidate_expression_projection();
        } else {
            self.invalidate_projection(
                matches!(pending.kind, Gesture::Rename) || pending.topology_changed,
            );
        }
        self.restore_gesture_index(pending);
    }

    fn restore_gesture_index(&self, pending: &PendingEdit) {
        let draft = pending.edit.source();
        let Some(after) = self.published_at(draft.base) else {
            return;
        };
        if pending.property_write == Some(crate::property::PropertyWrite::DisplayColor)
            || matches!(pending.kind, Gesture::ScalarCurve(..))
            || pending.edits_bone_keyform_values()
        {
            self.update_object_index(draft, &after, |_, _| true);
        } else if let PendingOriginal::ExpressionEntry(address) = &pending.original {
            let same_target = pending.edit.read_snapshot().ok().is_some_and(|snapshot| {
                snapshot
                    .snapshot
                    .document()
                    .expression_entry(&address.id)
                    .is_some_and(|(_, entry)| entry.target == address.value.target)
            });
            if same_target {
                self.refresh_expression_index(
                    draft,
                    &after,
                    address.owner.as_deref().expect("expression owner"),
                );
            }
        } else if let Some(object) = pending
            .property_index_target()
            .filter(|_| !pending.topology_changed)
        {
            self.refresh_property_index(draft, &after, &object, pending.draw_groups_changed);
        }
    }

    pub fn undo(&mut self) -> Result<()> {
        self.apply_history(false).map(|_| ())
    }

    pub fn redo(&mut self) -> Result<()> {
        self.apply_history(true).map(|_| ())
    }

    /// Returns whether the publication changed only object locks, which lets the canvas reuse its frame.
    pub(crate) fn apply_history(&mut self, redo: bool) -> Result<bool> {
        self.finish_edit()?;
        let before = self.model();
        let receipt = if redo {
            self.session.redo()?
        } else {
            self.session.undo()?
        };
        self.refresh_textures()?;
        self.reconcile_parameter_preview()?;
        self.consume_authoring_receipt(&receipt, Some(&before));
        // Visibility affects Editor preview even though it is not a runtime
        // evaluation input. Lock-only history keeps the current playback source.
        let after = self.model();
        let diff = zipzi_core::state::EditorStateDiff::between(
            before.editor_state(),
            after.editor_state(),
        );
        if !diff.visibility.is_empty() {
            self.animation_input_revision = self.session.version().revision;
            return Ok(false);
        }
        Ok(receipt.writes.only_editor_state_changed() && diff.only_locks())
    }

    pub(super) fn after_history(&mut self, topology_changed: bool) {
        self.invalidate_projection(topology_changed);
        self.session.acknowledge_receipts();
        let index = self.object_index();
        self.context.reconcile(&index);
        self.selected = self
            .context
            .selection
            .as_ref()
            .filter(|r| r.kind == crate::ObjectKind::Mesh)
            .map(|r| r.id.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ObjectKind, ObjectRef};
    use std::sync::atomic::Ordering;
    use zipzi_core::Vec2;

    #[test]
    fn display_color_history_does_not_take_the_lock_only_path() -> Result<()> {
        let mut doc = Document::new_blank()?;
        let id = uuid::Uuid::new_v4().to_string();
        doc.session.edit("Part", None, |edit| {
            edit.create_part(zipzi_core::Part {
                id: id.clone(),
                runtime_id: id.clone(),
                name: "Part".into(),
                ..Default::default()
            })
        })?;
        let part = ObjectRef::new(ObjectKind::Part, &id);
        let color = [30, 80, 120];
        doc.set_object_property(
            &part,
            crate::property::display_color::PATH,
            serde_json::json!(color),
        )?;
        assert!(!doc.apply_history(false)?);
        assert_eq!(doc.display_color(&part), None);
        assert!(!doc.apply_history(true)?);
        assert_eq!(doc.display_color(&part), Some(color));

        doc.set_objects_locked(std::slice::from_ref(&part), true)?;
        assert!(doc.apply_history(false)?);
        assert!(!doc.object_state(&part).locked());
        assert!(doc.apply_history(true)?);
        assert!(doc.object_state(&part).locked());

        let mut flags = doc.model().editor_state().clone();
        let state = flags.objects.get_mut(&id).unwrap();
        state.locked = false;
        state.display_color = None;
        doc.session.edit("Unlock and clear color", None, |edit| {
            edit.replace_editor_state(flags)
        })?;
        assert!(!doc.apply_history(false)?);
        assert!(doc.object_state(&part).locked());
        assert_eq!(doc.display_color(&part), Some(color));
        assert!(!doc.apply_history(true)?);
        assert!(!doc.object_state(&part).locked());
        assert_eq!(doc.display_color(&part), None);
        Ok(())
    }

    #[test]
    fn opacity_gestures_refresh_indexes_and_restore_committed_values_on_every_exit() -> Result<()> {
        for outcome in ["cancel", "commit", "failed_commit", "unchanged"] {
            let mut doc = Document::new_blank()?;
            let mesh = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::new_v4().to_string());
            let peer = ObjectRef::new(ObjectKind::Mesh, uuid::Uuid::new_v4().to_string());
            doc.session.edit("Fixture", None, |edit| {
                for object in [&mesh, &peer] {
                    crate::test_sdk::insert_fixture_mesh(
                        edit,
                        zipzi_core::Mesh {
                            id: object.id.clone(),
                            runtime_id: object.id.clone(),
                            name: "Mesh".into(),
                            vertex_ids: vec![0, 1, 2],
                            base_positions: vec![
                                Vec2::new(0., 0.),
                                Vec2::new(1., 0.),
                                Vec2::new(0., 1.),
                            ],
                            uvs: vec![Vec2::default(); 3],
                            triangles: vec![[0, 1, 2]],
                            ..Default::default()
                        },
                    )?;
                }
                Ok(())
            })?;
            doc.invalidate_projection(true);
            doc.select(&mesh.id)?;
            let original_view = doc.view();
            let original = original_view.object_index();
            let original_payload = original_view.object_details_json(&mesh).unwrap().clone();
            let topology = doc.canvas_topology();
            let builds = doc.projections.object_index_builds.load(Ordering::Relaxed);
            let history = doc.history_lengths();
            for sample in 1..=12 {
                let opacity = sample as f32 / 16.;
                doc.preview_opacity(opacity)?;
                let index_view = doc.view();
                let index = index_view.object_index();
                assert_eq!(
                    doc.projections.object_index_builds.load(Ordering::Relaxed),
                    builds
                );
                assert_eq!(
                    index_view.object_details_json(&mesh).unwrap()["appearance"]["opacity"],
                    serde_json::json!(opacity)
                );
                assert_eq!(
                    original_view.object_details_json(&mesh).unwrap(),
                    original_payload
                );
                assert!(std::ptr::eq(
                    original.get(&peer).unwrap(),
                    index.get(&peer).unwrap()
                ));
                assert_eq!(original.bindings.as_ptr(), index.bindings.as_ptr());
                for (a, b) in original.relations().zip(index.relations()) {
                    assert!(std::ptr::eq(a, b));
                }
                assert!(Arc::ptr_eq(&topology, &doc.canvas_topology()));
                assert_eq!(
                    index_view.object_details_json(&mesh).unwrap(),
                    crate::ObjectIndex::build(&doc.model())
                        .details_json(&doc.model(), &mesh)
                        .unwrap()
                );
            }
            let candidate_view = doc.view();
            let candidate = candidate_view.object_index();
            assert!(Arc::ptr_eq(&original, &candidate));
            let candidate_payload = candidate_view.object_details_json(&mesh).unwrap();
            let expected = match outcome {
                "cancel" => {
                    doc.cancel_edit();
                    1.
                }
                "failed_commit" => {
                    assert!(
                        doc.active_candidate
                            .as_mut()
                            .and_then(ActiveCandidate::gesture_mut)
                            .unwrap()
                            .edit
                            .set_mesh_opacity(&mesh.id, f32::NAN)
                            .is_err()
                    );
                    assert!(doc.finish_edit().is_err());
                    1.
                }
                "unchanged" => {
                    doc.preview_opacity(1.)?;
                    doc.finish_edit()?;
                    1.
                }
                _ => {
                    doc.finish_edit()?;
                    0.75
                }
            };
            assert!(doc.gesture().is_none());
            let restored_view = doc.view();
            let restored = restored_view.object_index();
            assert_eq!(
                doc.projections.object_index_builds.load(Ordering::Relaxed),
                builds
            );
            assert_eq!(
                restored_view.object_details_json(&mesh).unwrap()["appearance"]["opacity"],
                serde_json::json!(expected)
            );
            assert_eq!(
                restored_view.object_details_json(&mesh).unwrap(),
                crate::ObjectIndex::build(&doc.model())
                    .details_json(&doc.model(), &mesh)
                    .unwrap()
            );
            assert_eq!(
                original_view.object_details_json(&mesh).unwrap(),
                original_payload
            );
            assert_eq!(
                candidate_view.object_details_json(&mesh).unwrap(),
                candidate_payload
            );
            assert!(std::ptr::eq(
                original.get(&peer).unwrap(),
                restored.get(&peer).unwrap()
            ));
            assert_eq!(
                doc.history_lengths(),
                if outcome == "commit" {
                    (history.0 + 1, 0)
                } else {
                    history
                }
            );
        }
        Ok(())
    }
}
