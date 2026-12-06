use super::*;
use zipzi_editor_core::property::{PreviewRefresh, PropertyPreview};

impl PropertiesPanel {
    pub(in super::super) fn begin_preview(&mut self, id: PropertyKey, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        let Some(target) = self.target.clone() else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let spec = self.field_spec(id).binding;
        let result = owner.update(cx, |state, cx| -> anyhow::Result<_> {
            let form = state
                .authoring
                .property_forms
                .entries
                .get(&target)
                .ok_or_else(|| anyhow::anyhow!("Form ended"))?;
            let mut patch = form.patch(target.object.kind, id)?;
            if spec.keyframed
                || matches!(
                    target.scope,
                    zipzi_editor_core::PropertyScope::Resource { .. }
                )
            {
                patch.scope = target.scope.clone();
            }
            patch.changes.insert(id, form.fields[&id].baseline.clone());
            let token = properties::begin_edit(&mut state.editor, &target, spec, &patch)?;
            if matches!(
                spec.preview,
                Some(PropertyPreview::Object(_, PreviewRefresh::Bone))
            ) {
                // Entering a draft changes command availability. Later moves update the preview.
                state.redraw(cx);
            }
            Ok(token)
        });
        match result {
            Ok(token) => self.preview = Some((id, token)),
            Err(error) => owner.update(cx, |state, cx| {
                if let Some(form) = state.authoring.property_forms.entries.get_mut(&target) {
                    form.reload_field(id);
                }
                state.set_edit_error(error.to_string(), cx);
            }),
        }
    }

    pub(super) fn update_preview(
        &mut self,
        id: PropertyKey,
        value: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let field = self.field_spec(id);
        let value = value / field.scale;
        let raw = if field.binding.value_type == zipzi_editor_core::PropertyType::Integer {
            (value as i64).to_string()
        } else if field.binding.value_type == zipzi_editor_core::PropertyType::Double {
            value.to_string()
        } else {
            (value as f32).to_string()
        };
        if let Ok(value) = field.binding.parse(&raw) {
            self.update_preview_value(id, value, window, cx);
        }
    }

    pub(in super::super) fn update_preview_value(
        &mut self,
        id: PropertyKey,
        value: PropertyValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.try_update_preview_value(id, value, Some(window), cx);
    }

    pub(super) fn try_update_preview_value(
        &mut self,
        id: PropertyKey,
        value: PropertyValue,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((field, token)) = self.preview.clone() else {
            return false;
        };
        if field != id {
            return false;
        }
        let Some(target) = self.target.clone() else {
            return false;
        };
        let spec = self.field_spec(id).binding;
        if let Some(owner) = self.owner.upgrade() {
            let mut notify_panel = true;
            let updated = owner.update(cx, |state, cx| {
                let Some(form) = state.authoring.property_forms.entries.get_mut(&target) else {
                    return false;
                };
                let previous = form.fields[&id].clone();
                // A live text edit already holds this value. Keep the draft
                // intact so the next keystroke can follow a decimal or trailing zero.
                if !previous.touched || previous.parsed.as_ref() != Ok(&value) {
                    form.set_value(&spec, value);
                }
                let result = form.patch(target.object.kind, id).and_then(|mut patch| {
                    if spec.keyframed
                        || matches!(
                            target.scope,
                            zipzi_editor_core::PropertyScope::Resource { .. }
                        )
                    {
                        patch.scope = target.scope.clone();
                    }
                    // A scrub back to the baseline must replace the previous candidate too.
                    patch
                        .changes
                        .insert(id, form.fields[&id].parsed.clone().unwrap());
                    properties::update_edit(&mut state.editor, &token, &patch)
                });
                if let Err(error) = result {
                    form.fields.insert(id, previous);
                    state.set_edit_error(error.to_string(), cx);
                    return false;
                }
                let field = &form.fields[&id];
                if let Some(window) = window.as_deref_mut()
                    && let Some(control) = self.controls.get_mut(&id)
                {
                    notify_panel =
                        previous.dirty() != field.dirty() || previous.conflict != field.conflict;
                    self.form.fields.insert(id, field.clone());
                    control.sync_draft(field, window, cx);
                }
                let panels = match spec.preview.expect("active gesture has a preview strategy") {
                    PropertyPreview::Timeline => {
                        // A retime or curve change can affect neighboring inspector fields.
                        notify_panel = true;
                        &[PanelKind::AnimationTimeline][..]
                    }
                    PropertyPreview::Object(_, PreviewRefresh::DisplayColor) => {
                        self.form.fields.insert(id, field.clone());
                        let parameter_group =
                            target.object.kind == zipzi_editor_core::ObjectKind::ParameterGroup;
                        if !parameter_group {
                            state.notify_canvas(cx);
                        }
                        if let Some(dock) = &state.dock {
                            let panels = if parameter_group {
                                &[PanelKind::Parameters][..]
                            } else {
                                &[
                                    PanelKind::BoneTree,
                                    PanelKind::Deformers,
                                    PanelKind::PartsTree,
                                ]
                            };
                            dock.notify_displayed(panels, cx);
                        }
                        return true;
                    }
                    PropertyPreview::Object(_, PreviewRefresh::Panels(panels)) => {
                        notify_panel |= !self.collapsed.contains("$details")
                            || self.definition.fields().any(|other| {
                                other.binding.key != id && spec.same_group(&other.binding)
                            });
                        panels
                    }
                    PropertyPreview::Object(_, PreviewRefresh::Bone) => {
                        if state
                            .editor
                            .document()
                            .is_some_and(|doc| doc.previews_bone_keyform_values())
                        {
                            state.refresh_modeling_pose_preview(
                                gpui_kit::frame_trace::current_input(),
                                window,
                                cx,
                            );
                            return true;
                        }
                        notify_panel |= !self.collapsed.contains("$details");
                        use zipzi_editor_core::property::bone;
                        let zero_length = |draft: &property_form::FieldDraft| {
                            draft.parsed.as_ref().ok().and_then(PropertyValue::number) == Some(0.)
                        };
                        if (id == bone::LENGTH.key && zero_length(&previous) != zero_length(field))
                            || [bone::COLOR.key, bone::OPACITY.key].contains(&id)
                        {
                            &[
                                PanelKind::BoneTree,
                                PanelKind::Deformers,
                                PanelKind::PartsTree,
                            ][..]
                        } else {
                            &[]
                        }
                    }
                };
                state.refresh_modeling_preview(Ok(()), cx);
                if target.context == zipzi_editor_core::EditingContext::Animation {
                    state.sync_animation_clock(cx);
                }
                if let Some(dock) = &state.dock {
                    dock.notify_displayed(panels, cx);
                }
                true
            });
            if notify_panel {
                cx.notify();
            }
            return updated;
        }
        false
    }

    pub(in super::super) fn finish_text_preview(&mut self, cx: &mut Context<Self>) {
        if let Some((id, _)) = self.preview.as_ref() {
            let id = *id;
            if self.field_spec(id).live_text {
                if let Some(control) = self.controls.get(&id) {
                    let raw = control.input.read(cx).value().to_string();
                    self.edit_text(id, raw, cx);
                }
            }
        }
        self.finish_preview(cx);
    }

    pub(in super::super) fn finish_preview(&mut self, cx: &mut Context<Self>) {
        let Some((id, token)) = self.preview.take() else {
            return;
        };
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let Some(target) = self.target.clone() else {
            return;
        };
        owner.update(cx, |state, cx| {
            let result = token.finish(&mut state.editor);
            if let (Some(values), Some(form)) = (
                target.values(&state.editor).ok(),
                state.authoring.property_forms.entries.get_mut(&target),
            ) {
                form.sync_definition(target.definition(&state.editor), values);
                form.reload_field(id);
            }
            if let Err(error) = result {
                state.set_edit_error(error.to_string(), cx);
            }
            state.redraw(cx);
        });
        cx.notify();
    }

    pub(in super::super) fn cancel_preview(&mut self, cx: &mut Context<Self>) {
        let Some((id, token)) = self.preview.take() else {
            return;
        };
        if let Some(color) = self.colors.get_mut(&id) {
            color
                .state
                .update(cx, |state, cx| state.cancel_silently(cx));
        }
        if let Some(control) = self.controls.get(&id).and_then(|c| c.number.clone()) {
            control.update(cx, |number, cx| number.reset_drag(cx));
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |state, cx| {
                token.cancel(&mut state.editor);
                if let Some(target) = &self.target {
                    if let Some(form) = state.authoring.property_forms.entries.get_mut(target) {
                        form.reload_field(id);
                    }
                }
                state.redraw(cx);
            });
        }
    }

    pub(crate) fn take_preview(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<(InspectorTarget, PropertyKey, properties::PreviewToken, bool)> {
        let (id, token) = self.preview.take()?;
        let text = self.field_spec(id).live_text
            || self
                .colors
                .get(&id)
                .is_some_and(|color| color.state.read(cx).inline_text(window, cx).is_some());
        if let Some(color) = self.colors.get(&id) {
            color
                .state
                .update(cx, |state, cx| state.cancel_silently(cx));
        }
        if let Some(number) = self.controls.get(&id).and_then(|c| c.number.clone()) {
            number.update(cx, |number, cx| number.reset_drag(cx));
        }
        self.target.clone().map(|target| (target, id, token, text))
    }
}
