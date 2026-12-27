use super::*;

impl PropertiesPanel {
    pub(in super::super) fn sync_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if self
            .locked_target
            .as_ref()
            .is_some_and(|(context, target)| {
                let state = owner.read(cx);
                state.editor.inspection_context_token() != Some(*context)
                    || state
                        .editor
                        .document()
                        .is_some_and(|doc| doc.object_index().get(&target.object).is_none())
            })
        {
            self.locked_target = None;
        }
        let next = if self
            .preview
            .as_ref()
            .is_some_and(|(_, token)| token.retains_target(&owner.read(cx).editor))
        {
            self.target.clone()
        } else {
            self.resolved_target(&owner.read(cx).editor)
        };
        if !next
            .as_ref()
            .is_some_and(InspectorTarget::is_parameter_mapping)
        {
            self.mapping_context = None;
        }
        let context = owner.read(cx).editor.editing_context_token();
        let mut reused_controls = false;
        let target_changed = self.target != next || self.context != context;
        if target_changed {
            let same_resource = self.preview.is_none()
                && self.context == context
                && !self.selects.values().any(|c| c.state.read(cx).is_open())
                && !self.colors.values().any(|c| c.state.read(cx).is_open())
                && self
                    .target
                    .as_ref()
                    .zip(next.as_ref())
                    .is_some_and(|(previous, next)| previous.same_resource(next));
            if self.preview.is_none() {
                if let Some(previous) = self.target.as_ref() {
                    self.settle_previous_form(previous, &owner, window, cx);
                }
            }
            self.cancel_preview(cx);
            let definition = next.as_ref().map_or_else(Default::default, |target| {
                target.definition(&owner.read(cx).editor)
            });
            reused_controls = same_resource && self.definition.same_controls(&definition);
            if !reused_controls {
                self.controls.clear();
                self.selects.clear();
                self.colors.clear();
                self.epoch += 1;
            }
            self.definition = definition;
            if next.as_ref().is_some_and(|target| {
                target.motion_object() && target.object.kind == zipzi_editor_core::ObjectKind::Bone
            }) && self.target.as_ref().map(|target| &target.object)
                != next.as_ref().map(|target| &target.object)
            {
                self.collapsed.remove(properties::bone::TRANSFORM_SECTION);
            }
            self.target = next;
            self.context = context;
            self.snapshot = None;
        }
        if self
            .preview
            .as_ref()
            .is_some_and(|(_, token)| !token.owned(&owner.read(cx).editor))
        {
            self.cancel_preview(cx);
        }
        let Some(target) = self.target.clone() else {
            self.form = PropertyForm::default();
            return;
        };
        let state = owner.read(cx);
        self.disabled = state.modal
            || state.editor.is_busy()
            || state.editor.exiting()
            || !target.editable(&state.editor);
        let snapshot = state.editor.document().map(|doc| PropertySnapshot {
            target: target.clone(),
            model_generation: doc.model_generation(),
            sample_time: target.sample_time(&state.editor),
            modeling_pose: (state.editor.canvas_modeling_pose_preview()
                || state.input_router.draw_order.is_some())
            .then(|| doc.properties_revision()),
            animation_pose: state.editor.timeline_edit().map(|edit| edit.identity),
        });
        // Hidden number controls retain their text even when their row is
        // outside the viewport. Synchronize them on canvas updates and
        // again when a gesture ends (including cancellation).
        let pose_changed = snapshot.as_ref().and_then(|s| s.modeling_pose)
            != self.snapshot.as_ref().and_then(|s| s.modeling_pose);
        if snapshot == self.snapshot {
            if let Some(form) = state.authoring.property_forms.entries.get(&target) {
                if form != &self.form {
                    self.form.clone_from(form);
                }
            } else {
                self.form = PropertyForm::default();
            }
            return;
        }
        let definition = if target_changed {
            self.definition.clone()
        } else {
            target.definition(&owner.read(cx).editor)
        };
        if !self.definition.same_controls(&definition) {
            // Optional components can change the form without changing its
            // target. Retire subscriptions before a hidden input can receive
            // another key or a queued blur/drag/color event.
            let removed: Vec<_> = self
                .definition
                .fields()
                .filter_map(|field| {
                    let key = field.binding.key;
                    definition.field(key).is_none().then_some(key)
                })
                .collect();
            let had_input_focus = self
                .controls
                .values()
                .any(|control| control.input.read(cx).focus_handle(cx).is_focused(window));
            self.cancel_preview(cx);
            self.epoch += 1;
            self.controls.clear();
            self.selects.clear();
            self.colors.clear();
            if had_input_focus {
                window.focus(&self.focus, cx);
            }
            owner.update(cx, |state, _| {
                if let Some(form) = state.authoring.property_forms.entries.get_mut(&target) {
                    for key in removed {
                        form.reload_field(key);
                    }
                }
            });
            self.snapshot = None;
            reused_controls = false;
        }
        self.definition = definition;
        let state = owner.read(cx);
        let values = target
            .values_with_definition(&state.editor, &self.definition)
            .ok();
        if let Some(mut values) = values {
            // A Timeline gesture reads its own candidate. Keep the edited
            // field's committed value until release so it can accept more input.
            if let Some((id, properties::PreviewToken::Timeline { .. })) = &self.preview
                && let Some(baseline) = state
                    .authoring
                    .property_forms
                    .entries
                    .get(&target)
                    .and_then(|form| form.committed_values().get(id))
            {
                values.insert(*id, baseline.clone());
            }
            if let Some(held) = state.input_router.draw_order.as_ref()
                && let Some(doc) = state.editor.document()
                && doc.draw_order_owner(&target.object) == held.nudge.token.object
            {
                let (mut key, value) = held.nudge.displayed_value();
                if target.object != held.nudge.token.object {
                    key = key.for_entity(&held.nudge.token.object.id);
                }
                values.insert(key, value);
            }
            self.form = owner.update(cx, |state, _| {
                state
                    .authoring
                    .property_forms
                    .sync(&target, self.definition.clone(), values)
                    .clone()
            });
            self.snapshot = snapshot;
        } else {
            self.form = PropertyForm::default();
        }
        if reused_controls
            || (pose_changed && target.object.kind == zipzi_editor_core::ObjectKind::Bone)
        {
            // A new revision has a fresh form. Reset even unsubmitted widget
            // text, so queued events cannot carry an old draft into that form.
            self.sync_control_values(window, cx);
        }
    }

    /// Update live modeling pose numeric inputs directly without re-rendering
    /// the entire PropertiesPanel or stamping a retained-dependency write on
    /// EditorView during draw.
    pub(crate) fn sync_modeling_pose_in_place(
        &mut self,
        editor: &zipzi_editor_core::Editor,
        forms: &mut crate::properties::form::PropertyForms,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.preview.is_some() || editor.is_busy() || editor.exiting() {
            return false;
        }
        let next = self.resolved_target(editor);
        let context = editor.editing_context_token();
        if self.target != next || self.context != context {
            return false;
        }
        let Some(target) = self.target.as_ref() else {
            return false;
        };
        // Interpolated and unbound bones have read-only inspector fields. A
        // canvas preview still updates those fields without enabling input.
        let canvas = editor.canvas_modeling_pose_preview()
            && target.object.kind == zipzi_editor_core::ObjectKind::Bone
            && editor.workspace_selection().last() == Some(&target.object);
        if !canvas && (self.disabled || !target.editable(editor)) {
            return false;
        }
        let details_unaffected = canvas
            || matches!(target.scope, zipzi_editor_core::PropertyScope::Shape { .. })
            || self.collapsed.contains("$details");
        if !details_unaffected {
            return false;
        }
        let Some(doc) = editor.document() else {
            return false;
        };
        let snapshot = Some(PropertySnapshot {
            target: target.clone(),
            model_generation: doc.model_generation(),
            sample_time: target.sample_time(editor),
            modeling_pose: editor
                .canvas_modeling_pose_preview()
                .then(|| doc.properties_revision()),
            animation_pose: editor.timeline_edit().map(|edit| edit.identity),
        });
        if snapshot == self.snapshot {
            return true;
        }
        let definition = target.definition(editor);
        if !self.definition.same_controls(&definition) {
            return false;
        }
        let Ok(values) = target.values_with_definition(editor, &definition) else {
            return false;
        };
        // Only take the in-place path when every changed value already has a
        // live text/number control and none of those controls are focused.
        let mut any_changed = false;
        for (key, value) in &values {
            if self
                .form
                .fields
                .get(key)
                .is_some_and(|field| field.baseline == *value)
            {
                continue;
            }
            any_changed = true;
            let Some(control) = self.controls.get(key) else {
                return false;
            };
            if control.input.read(cx).focus_handle(cx).is_focused(window) {
                return false;
            }
        }
        self.definition = definition;
        self.form = forms.sync(target, self.definition.clone(), values).clone();
        self.snapshot = snapshot;
        if any_changed {
            self.sync_control_values(window, cx);
        }
        true
    }

    fn settle_previous_form(
        &self,
        previous: &InspectorTarget,
        owner: &Entity<EditorView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inputs: Vec<_> = self
            .controls
            .iter()
            .map(|(&id, control)| {
                (
                    id,
                    control.input.read(cx).value().to_string(),
                    control.settled,
                    self.composing(id, window, cx),
                )
            })
            .collect();
        owner.update(cx, |state, cx| {
            if let Some(form) = state.authoring.property_forms.entries.get_mut(previous) {
                for (id, raw, settled, composing) in inputs {
                    if composing {
                        form.reload_field(id);
                    } else if form.fields[&id].revision == settled && form.fields[&id].raw != raw {
                        if let Some(spec) = self.definition.field(id) {
                            form.edit(&spec.binding, raw);
                        }
                    }
                }
            }
            let pending: Vec<_> = state
                .authoring
                .property_forms
                .entries
                .get(previous)
                .map(|form| {
                    form.fields
                        .iter()
                        .filter(|(_, f)| f.touched)
                        .map(|(&id, _)| id)
                        .collect()
                })
                .unwrap_or_default();
            let changed = !pending.is_empty();
            for id in pending {
                if let Err(error) =
                    state
                        .authoring
                        .property_forms
                        .commit(&mut state.editor, previous, id)
                {
                    state.set_edit_error(error.to_string(), cx);
                }
            }
            if changed {
                state.redraw(cx);
            }
        });
    }
}
