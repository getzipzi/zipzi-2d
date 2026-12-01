use super::*;
use crate::properties::{
    self, Choice, FieldEditor, PropertyTarget,
    form::{self as property_form, PropertyForm},
};
use crate::ui::slide_number_input::{
    SlideNumberChange, SlideNumberGesture, SlideNumberInput, SlideNumberOptions,
};
use gpui_kit::component::{
    IndexPath,
    checkbox::Checkbox,
    input::{Input, InputEvent, InputState},
    select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
};
use zipzi_editor_core::property::{PreviewRefresh, PropertyPreview};
use zipzi_editor_core::{PanelKind, PropertyKey, PropertyValue};

#[derive(Clone, Copy)]
enum FieldLayout {
    Row,
    Inline,
    Cell,
}

fn bone_inheritance_flags(value: &str) -> [bool; 3] {
    match value {
        "OnlyTranslation" => [false, false, false],
        "NoRotationOrReflection" => [false, true, false],
        "NoScale" => [true, false, true],
        "NoScaleOrReflection" => [true, false, false],
        _ => [true, true, true],
    }
}

impl SelectItem for Choice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &String {
        &self.value
    }
}

pub(super) fn property_select(select: Select<SearchableVec<Choice>>) -> Div {
    // Select's root fills its parent; constrain both the root and trigger.
    div()
        .w_full()
        .h(compact::rem(compact::NUMBER_CONTROL))
        .child(
            compact::select(select)
                .h(compact::rem(compact::NUMBER_CONTROL))
                .py(compact::rem(0.))
                .line_height(compact::rem(14.))
                .w_full(),
        )
}

#[derive(PartialEq, Eq)]
struct ChoiceKey {
    revision: u64,
    locale: String,
    value: String,
}

pub(super) struct SelectControl {
    pub(super) reference_scroll: UniformListScrollHandle,
    key: ChoiceKey,
    state: Entity<SelectState<SearchableVec<Choice>>>,
    choices: Vec<Choice>,
    _event: Subscription,
}

pub(super) struct FieldControl {
    pub input: Entity<InputState>,
    pub(super) displayed: String,
    pub(super) settled: u64,
    number: Option<Entity<SlideNumberInput>>,
    _events: Vec<Subscription>,
}

impl FieldControl {
    fn sync_draft(&mut self, field: &property_form::FieldDraft, window: &mut Window, cx: &mut App) {
        if self.input.read(cx).value().as_ref() != field.raw {
            self.input.update(cx, |input, cx| {
                input.set_value(field.raw.clone(), window, cx)
            });
        }
        self.displayed.clone_from(&field.raw);
        self.settled = field.revision;
    }
}

impl PropertiesPanel {
    #[cfg(feature = "test-support")]
    pub(crate) fn benchmark_isolate_pointers(&mut self, cx: &mut Context<Self>) {
        for control in self.controls.values() {
            if let Some(number) = &control.number {
                number.update(cx, |number, _| {
                    number.ignore_mouse_moves_when(Some(
                        crate::benchmark::ignore_native_pointer_event,
                    ))
                });
            }
        }
        for color in self.colors.values() {
            color
                .state
                .update(cx, |state, cx| state.benchmark_isolate_pointer(cx));
        }
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn benchmark_live_value(&self, id: PropertyKey, cx: &App) -> String {
        if let Some(color) = self.colors.get(&id) {
            return format!("{:?}", color.state.read(cx).benchmark_color());
        }
        self.controls.get(&id).map_or_else(String::new, |control| {
            if let Some(number) = &control.number {
                return number.read(cx).benchmark_value().to_string();
            }
            control.input.read(cx).value().to_string()
        })
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn benchmark_choices(&self, id: PropertyKey) -> Vec<(String, String)> {
        self.selects.get(&id).map_or_else(Vec::new, |control| {
            control
                .choices
                .iter()
                .map(|choice| (choice.label.to_string(), choice.value.clone()))
                .collect()
        })
    }

    #[cfg(test)]
    pub(crate) fn choice_labels(&self, id: PropertyKey) -> Vec<String> {
        self.selects[&id]
            .choices
            .iter()
            .map(|choice| choice.label.to_string())
            .collect()
    }

    #[cfg(test)]
    pub(crate) fn field_select(
        &self,
        id: PropertyKey,
    ) -> Entity<SelectState<SearchableVec<Choice>>> {
        self.selects[&id].state.clone()
    }

    pub(super) fn sync_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        let context = owner.read(cx).editor.editing_context_token();
        let mut reused_controls = false;
        if self.target != next || self.context != context {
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
                if let Some(previous) = self.target.clone() {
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
                        if let Some(form) = state.property_forms.entries.get_mut(&previous) {
                            for (id, raw, settled, composing) in inputs {
                                if composing {
                                    form.reload_field(id);
                                } else if form.fields[&id].revision == settled
                                    && form.fields[&id].raw != raw
                                {
                                    if let Some(spec) = self.definition.field(id) {
                                        form.edit(&spec.binding, raw);
                                    }
                                }
                            }
                        }
                        let pending: Vec<_> = state
                            .property_forms
                            .entries
                            .get(&previous)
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
                                    .property_forms
                                    .commit(&mut state.editor, &previous, id)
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
        let snapshot = state.editor.document().map(|doc| super::PropertySnapshot {
            target: target.clone(),
            model_generation: doc.model_generation(),
            sample_time: target.sample_time(&state.editor),
            modeling_pose: state
                .editor
                .canvas_modeling_pose_preview()
                .then(|| doc.properties_revision()),
            animation_pose: state.editor.canvas_pose_candidate(),
        });
        if snapshot == self.snapshot {
            if let Some(form) = state.property_forms.entries.get(&target) {
                if form != &self.form {
                    self.form.clone_from(form);
                }
            } else {
                self.form = PropertyForm::default();
            }
            return;
        }
        let definition = target.definition(&owner.read(cx).editor);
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
                if let Some(form) = state.property_forms.entries.get_mut(&target) {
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
        let values = target.values(&state.editor).ok();
        if let Some(values) = values {
            self.form = owner.update(cx, |state, _| {
                state
                    .property_forms
                    .sync(&target, target.definition(&state.editor), values)
                    .clone()
            });
            self.snapshot = snapshot;
        } else {
            self.form = PropertyForm::default();
        }
        if reused_controls {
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
        if self.preview.is_some() || self.disabled || editor.is_busy() || editor.exiting() {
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
        if !target.editable(editor) {
            return false;
        }
        let details_unaffected = matches!(
            target.scope,
            zipzi_editor_core::PropertyScope::BoneKeyform { .. }
        ) || self.collapsed.contains("$details");
        if !details_unaffected {
            return false;
        }
        let Some(doc) = editor.document() else {
            return false;
        };
        let snapshot = Some(super::PropertySnapshot {
            target: target.clone(),
            model_generation: doc.model_generation(),
            sample_time: target.sample_time(editor),
            modeling_pose: editor
                .canvas_modeling_pose_preview()
                .then(|| doc.properties_revision()),
            animation_pose: editor.canvas_pose_candidate(),
        });
        if snapshot == self.snapshot {
            return true;
        }
        let definition = target.definition(editor);
        if !self.definition.same_controls(&definition) {
            return false;
        }
        let Ok(values) = target.values(editor) else {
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

    pub(super) fn allowed(&self, epoch: u64, window: &mut Window, cx: &mut App) -> bool {
        self.visible
            && !self.disabled
            && self.epoch == epoch
            && !window.has_active_dialog(cx)
            && self.owner.upgrade().is_some_and(|owner| {
                let state = owner.read(cx);
                !state.modal
                    && !state.editor.is_busy()
                    && !state.editor.exiting()
                    && state.editor.editing_context_token() == self.context
                    && (self.resolved_target(&state.editor) == self.target
                        || self
                            .preview
                            .as_ref()
                            .is_some_and(|(_, token)| token.owned(&state.editor)))
                    && self.target.as_ref().is_some_and(|target| {
                        target.is_parameter_mapping()
                            || state.editor.document().is_some_and(|doc| {
                                doc.authoring_capabilities(&target.object).is_ok_and(|c| {
                                    c.state(zipzi_editor_core::AuthoringAction::Patch)
                                        == zipzi_contract::authoring::CapabilityState::Available
                                })
                            })
                    })
            })
    }

    pub(super) fn field_spec(&self, id: PropertyKey) -> properties::FieldSpec {
        self.definition.field(id).unwrap()
    }

    fn edit_text(&mut self, id: PropertyKey, raw: String, cx: &mut Context<Self>) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let spec = self.field_spec(id).binding;
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |state, _| {
                if let Some(form) = state.property_forms.entries.get_mut(&target) {
                    form.edit(&spec, raw.clone());
                }
            });
        }
        if self.field_spec(id).live_text {
            let value = self.form_value(id, cx);
            match value {
                Some(Ok(value)) => {
                    if self.preview.is_none() {
                        self.begin_preview(id, cx);
                    }
                    if !self.try_update_preview_value(id, value, None, cx) {
                        self.cancel_preview(cx);
                        if let Some(owner) = self.owner.upgrade() {
                            owner.update(cx, |state, _| {
                                if let Some(form) = state.property_forms.entries.get_mut(&target) {
                                    form.edit(&spec, raw);
                                }
                            });
                        }
                    }
                }
                Some(Err(raw)) => {
                    self.cancel_preview(cx);
                    if let Some(owner) = self.owner.upgrade() {
                        owner.update(cx, |state, _| {
                            if let Some(form) = state.property_forms.entries.get_mut(&target) {
                                form.edit(&spec, raw);
                            }
                        });
                    }
                }
                None => self.cancel_preview(cx),
            }
        }
        cx.notify();
    }

    fn form_value(&self, id: PropertyKey, cx: &App) -> Option<Result<PropertyValue, String>> {
        let owner = self.owner.upgrade()?;
        let field = &owner
            .read(cx)
            .property_forms
            .entries
            .get(self.target.as_ref()?)?
            .fields[&id];
        if !field.dirty() {
            return None;
        }
        Some(field.parsed.clone().map_err(|_| field.raw.clone()))
    }

    fn commit_field(&mut self, id: PropertyKey, cx: &mut Context<Self>) {
        if self.preview.as_ref().is_some_and(|(field, _)| *field == id) {
            self.finish_preview(cx);
            return;
        }
        let Some(target) = self.target.clone() else {
            return;
        };
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |state, cx| {
                match crate::worker::trace_operation("property_commit", || {
                    state.property_forms.commit(&mut state.editor, &target, id)
                }) {
                    Ok(()) => {
                        state.clear_edit_error(cx);
                        crate::worker::trace_operation("property_redraw", || state.redraw(cx));
                    }
                    Err(error) => {
                        state.set_edit_error(error.to_string(), cx);
                    }
                }
            });
        }
        cx.notify();
    }

    pub(super) fn set_value(
        &mut self,
        id: PropertyKey,
        value: PropertyValue,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.target.clone() else {
            return;
        };
        let spec = self.field_spec(id);
        if spec.binding.readonly {
            return;
        }
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |state, cx| {
                if let Some(form) = state.property_forms.entries.get_mut(&target) {
                    form.set_value(&spec.binding, value);
                }
                cx.notify();
            });
        }
        self.commit_field(id, cx);
        cx.notify();
    }

    pub(super) fn reload_field(&mut self, id: PropertyKey, cx: &mut Context<Self>) {
        self.cancel_preview(cx);
        let Some(target) = self.target.clone() else {
            return;
        };
        if let Some(owner) = self.owner.upgrade() {
            owner.update(cx, |state, cx| {
                if let (Some(values), Some(form)) = (
                    target.values(&state.editor).ok(),
                    state.property_forms.entries.get_mut(&target),
                ) {
                    form.sync_definition(target.definition(&state.editor), values);
                    form.reload_field(id);
                }
                state.clear_edit_error(cx);
                cx.notify();
            });
        }
        cx.notify();
    }

    pub(super) fn begin_preview(&mut self, id: PropertyKey, cx: &mut Context<Self>) {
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
                if let Some(form) = state.property_forms.entries.get_mut(&target) {
                    form.reload_field(id);
                }
                state.set_edit_error(error.to_string(), cx);
            }),
        }
    }

    fn update_preview(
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

    pub(super) fn update_preview_value(
        &mut self,
        id: PropertyKey,
        value: PropertyValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.try_update_preview_value(id, value, Some(window), cx);
    }

    fn try_update_preview_value(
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
                let Some(form) = state.property_forms.entries.get_mut(&target) else {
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

    pub(super) fn finish_text_preview(&mut self, cx: &mut Context<Self>) {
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

    pub(super) fn finish_preview(&mut self, cx: &mut Context<Self>) {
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
                state.property_forms.entries.get_mut(&target),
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

    pub(super) fn cancel_preview(&mut self, cx: &mut Context<Self>) {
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
                    if let Some(form) = state.property_forms.entries.get_mut(target) {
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
    ) -> Option<(PropertyTarget, PropertyKey, properties::PreviewToken, bool)> {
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

    pub(crate) fn current_target(&self) -> Option<&PropertyTarget> {
        self.target.as_ref()
    }

    /// Publish settled text back to controls before queued blur/change events.
    /// No owner access here: the edit coordinator holds the owner entity borrow.
    pub(crate) fn settled_inputs(
        &mut self,
        form: PropertyForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.form = form;
        self.sync_control_values(window, cx);
        self.snapshot = None;
        cx.notify();
    }

    fn sync_control_values(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (id, control) in &mut self.controls {
            if let Some(field) = self.form.fields.get(id) {
                control.sync_draft(field, window, cx);
            }
        }
    }

    pub(crate) fn focus_authoring_object(
        &mut self,
        context: Option<crate::authoring::AuthoringContext>,
        document: zipzi_editor_core::DocumentId,
        object: &zipzi_editor_core::ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.owner.upgrade().is_some_and(|owner| {
            let editor = &owner.read(cx).editor;
            crate::authoring::AuthoringContext::capture(editor) == context
                && editor.active_id() == Some(document)
                && editor
                    .active_inspection()
                    .and_then(|inspection| inspection.object())
                    .as_ref()
                    == Some(object)
        }) {
            return;
        }
        self.locked_target = None;
        self.sync_form(window, cx);
        let field = self
            .definition
            .fields()
            .find(|field| {
                field.editor == FieldEditor::Text
                    && !field.binding.readonly
                    && self.form.fields.contains_key(&field.binding.key)
            })
            .map(|field| field.binding.key);
        if field.is_none() {
            let first_select = self
                .definition
                .fields()
                .find(|field| field.editor == FieldEditor::Select)
                .map(|field| field.binding.key);
            if let Some(key) = first_select {
                self.render_select(key, false, window, cx);
                if let Some(control) = self.selects.get(&key) {
                    window.focus(&control.state.read(cx).focus_handle(cx), cx);
                }
            }
        }
        if let Some(field) = field {
            self.ensure_control(field, window, cx);
            let input = self.controls[&field].input.clone();
            window.focus(&input.read(cx).focus_handle(cx), cx);
            input.update(cx, |input, cx| input.select_all(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.visible
    }

    /// Return domain cleanup to the parent; never update EditorView while the
    /// parent's render holds its entity borrow.
    pub(crate) fn set_visible(
        &mut self,
        visible: bool,
        cx: &mut Context<Self>,
    ) -> Option<(PropertyTarget, PropertyKey, properties::PreviewToken)> {
        if self.visible == visible {
            return None;
        }
        self.visible = visible;
        if !visible {
            self.physics.visible = false;
            self.cursor_mapping = None;
        }
        if visible {
            return None;
        }
        let preview = self.preview.take();
        if let Some((id, _)) = &preview {
            if let Some(number) = self.controls.get(id).and_then(|c| c.number.clone()) {
                number.update(cx, |number, cx| number.reset_drag(cx));
            }
        }
        self.controls.clear();
        self.selects.clear();
        self.colors.clear();
        self.epoch += 1;
        self.snapshot = None;
        preview.and_then(|(id, token)| self.target.clone().map(|target| (target, id, token)))
    }

    pub(super) fn ensure_control(
        &mut self,
        id: PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.controls.contains_key(&id) {
            return;
        }
        let spec = self.field_spec(id);
        let epoch = self.epoch;
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .mask_pattern(gpui_kit::base::input::MaskPattern::None)
                .default_value(self.form.fields[&id].raw.clone())
        });
        let text = cx.subscribe_in(
            &input,
            window,
            move |this, source, event: &InputEvent, window, cx| {
                if !this.allowed(epoch, window, cx)
                    || this
                        .controls
                        .get(&id)
                        .is_none_or(|control| &control.input != source)
                {
                    return;
                }
                match event {
                    InputEvent::Change if source.read(cx).focus_handle(cx).is_focused(window) => {
                        let raw = source.read(cx).value().to_string();
                        let matches_draft = this.owner.upgrade().is_some_and(|owner| {
                            owner
                                .read(cx)
                                .property_forms
                                .entries
                                .get(this.target.as_ref().unwrap())
                                .is_some_and(|form| form.fields[&id].raw == raw)
                        });
                        if !matches_draft {
                            this.edit_text(id, raw, cx);
                        }
                    }
                    InputEvent::PressEnter { .. } | InputEvent::Blur => {
                        if !this.composing(id, window, cx) {
                            let raw = source.read(cx).value().to_string();
                            if this.form.fields[&id].touched || this.form.fields[&id].raw != raw {
                                this.edit_text(id, raw, cx);
                                this.commit_field(id, cx);
                            }
                            if matches!(event, InputEvent::PressEnter { .. }) {
                                this.finish_number_text(id, window, cx);
                            }
                        }
                    }
                    _ => {}
                }
            },
        );
        let focus = input.read(cx).focus_handle(cx);
        let blur = cx.on_blur(&focus, window, move |this, _, cx| {
            if this.epoch == epoch
                && this.preview.as_ref().is_some_and(|(field, _)| *field == id)
                && this
                    .controls
                    .get(&id)
                    .and_then(|control| control.number.as_ref())
                    .is_none_or(|number| !number.read(cx).is_sliding())
            {
                this.finish_text_preview(cx);
            }
        });
        let mut events = vec![text, blur];
        let number = matches!(
            spec.editor,
            FieldEditor::Number | FieldEditor::OptionalNumber
        )
        .then(|| {
            let number = cx.new(|cx| {
                let mut control = SlideNumberInput::new(
                    input.clone(),
                    t!(spec.label).into_owned(),
                    self.number_options(id),
                    window,
                    cx,
                );
                if spec.binding.preview.is_none() {
                    control = control.bind_text(window, cx);
                }
                if spec.scale == 100. {
                    control = control.suffix("%");
                }
                if spec.binding.value_type == zipzi_editor_core::PropertyType::Integer {
                    control.truncate_to_integer()
                } else {
                    control
                }
            });
            events.push(cx.subscribe_in(
                &number,
                window,
                move |this, source, event: &SlideNumberGesture, window, cx| {
                    if this.epoch != epoch
                        || this.controls.get(&id).and_then(|c| c.number.as_ref()) != Some(source)
                    {
                        return;
                    }
                    if !this.allowed(epoch, window, cx) {
                        this.cancel_preview(cx);
                        return;
                    }
                    if spec.binding.preview.is_none() {
                        if matches!(event, SlideNumberGesture::End) {
                            let raw = this.controls[&id].input.read(cx).value().to_string();
                            if this.form.fields[&id].raw != raw {
                                this.edit_text(id, raw, cx);
                                this.commit_field(id, cx);
                            }
                        }
                        return;
                    }
                    match event {
                        SlideNumberGesture::Begin => this.begin_preview(id, cx),
                        SlideNumberGesture::End => this.finish_preview(cx),
                        SlideNumberGesture::Cancel => this.cancel_preview(cx),
                    }
                },
            ));
            events.push(cx.subscribe_in(
                &number,
                window,
                move |this, _, event: &SlideNumberChange, window, cx| {
                    if spec.binding.preview.is_some() && this.allowed(epoch, window, cx) {
                        this.update_preview(id, event.0, window, cx);
                    }
                },
            ));
            number
        });
        self.controls.insert(
            id,
            FieldControl {
                input,
                displayed: self.form.fields[&id].raw.clone(),
                settled: self.form.fields[&id].revision,
                number,
                _events: events,
            },
        );
    }

    fn render_bone_inheritance(
        &self,
        id: PropertyKey,
        value: &str,
        disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let epoch = self.epoch;
        let [rotation, scale, reflection] = bone_inheritance_flags(value);
        // Reflection is independent only when rotation is inherited without scale.
        let controls = [
            ("rotation", "skeletal.inherit_rotation", rotation, false),
            ("scale", "skeletal.inherit_scale", scale, false),
            (
                "reflection",
                "skeletal.inherit_reflection",
                reflection,
                !rotation || scale,
            ),
        ];
        div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(compact::rem(8.))
            .children(controls.into_iter().enumerate().map(
                |(index, (name, label, checked, derived))| {
                    Checkbox::new(SharedString::from(format!("property-inherit-{name}")))
                        .xsmall()
                        .label(t!(label).into_owned())
                        .checked(checked)
                        .disabled(disabled || derived)
                        .on_click(cx.listener(move |this, checked, window, cx| {
                            if !this.allowed(epoch, window, cx) {
                                return;
                            }
                            let mut flags = bone_inheritance_flags(&this.form.fields[&id].raw);
                            flags[index] = *checked;
                            let mode = match flags {
                                [false, false, _] => "OnlyTranslation",
                                [false, true, _] => "NoRotationOrReflection",
                                [true, true, _] => "Normal",
                                [true, false, true] => "NoScale",
                                [true, false, false] => "NoScaleOrReflection",
                            };
                            this.set_value(id, PropertyValue::Text(mode.into()), cx);
                        }))
                },
            ))
            .into_any_element()
    }

    pub(super) fn render_select(
        &mut self,
        id: PropertyKey,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = self.field_spec(id);
        let references = spec.editor == FieldEditor::References;
        let draft = &self.form.fields[&id];
        let selected = match &draft.parsed {
            Ok(PropertyValue::References(ids)) => ids.clone(),
            _ => vec![],
        };
        let value = if references {
            String::new()
        } else {
            draft.raw.clone()
        };
        let desired = (!references).then_some(&value);
        let key = ChoiceKey {
            revision: self
                .owner
                .upgrade()
                .and_then(|owner| {
                    owner
                        .read(cx)
                        .editor
                        .document()
                        .map(|doc| doc.model_generation())
                })
                .unwrap_or_default(),
            locale: rust_i18n::locale().to_string(),
            value: draft.raw.clone(),
        };
        if self
            .selects
            .get(&id)
            .is_none_or(|control| control.key != key)
        {
            #[cfg(test)]
            {
                self.choice_builds += 1;
            }
            let mut choices = self
                .owner
                .upgrade()
                .and_then(|owner| {
                    owner.read(cx).editor.document().map(|document| {
                        self.target
                            .as_ref()
                            .and_then(|target| {
                                if let Some(choices) = target
                                    .timeline
                                    .as_ref()
                                    .and_then(|timeline| timeline.choices(document, id))
                                {
                                    return Some(choices);
                                }
                                (properties::provider(target.object.kind).choices)(
                                    document,
                                    &target.object,
                                    id,
                                )
                            })
                            .unwrap_or_else(|| {
                                spec.choices.expect("Select requires a choices provider")(document)
                            })
                    })
                })
                .unwrap_or_default();

            // Retain imported unknown values until the user explicitly replaces them.
            if references {
                choices.retain(|choice| !selected.contains(&choice.value));
            }
            if !references && !choices.iter().any(|choice| choice.value == value) {
                choices.push(Choice {
                    label: value.clone().into(),
                    value: value.clone(),
                });
            }
            if !self.selects.contains_key(&id) {
                let selected = choices
                    .iter()
                    .position(|choice| choice.value == value)
                    .map(IndexPath::new);
                let state = cx.new(|cx| {
                    SelectState::new(SearchableVec::new(choices.clone()), selected, window, cx)
                        .searchable(spec.searchable)
                });
                let epoch = self.epoch;
                let event = cx.subscribe_in(
                    &state,
                    window,
                    move |this, source, event: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                        if !this.allowed(epoch, window, cx)
                            || this
                                .selects
                                .get(&id)
                                .is_none_or(|control| &control.state != source)
                        {
                            return;
                        }
                        if let SelectEvent::Confirm(Some(value)) = event {
                            if references {
                                let mut ids = match &this.form.fields[&id].parsed {
                                    Ok(PropertyValue::References(ids)) => ids.clone(),
                                    _ => vec![],
                                };
                                if !ids.contains(value) {
                                    ids.push(value.clone());
                                }
                                this.set_value(id, PropertyValue::References(ids), cx);
                            } else {
                                this.set_value(id, PropertyValue::Text(value.clone()), cx);
                            }
                        }
                    },
                );
                self.selects.insert(
                    id,
                    SelectControl {
                        reference_scroll: UniformListScrollHandle::new(),
                        key: ChoiceKey {
                            revision: key.revision,
                            locale: key.locale.clone(),
                            value: key.value.clone(),
                        },
                        state,
                        choices: choices.clone(),
                        _event: event,
                    },
                );
            }
            let control = self.selects.get_mut(&id).unwrap();
            if control.choices != choices {
                control.state.update(cx, |state, cx| {
                    state.set_items(SearchableVec::new(choices.clone()), window, cx);
                    state.set_selected_value(&value, window, cx);
                });
                control.choices = choices;
            } else if control.state.read(cx).selected_value() != desired {
                control
                    .state
                    .update(cx, |state, cx| state.set_selected_value(&value, window, cx));
            }
            control.key = key;
        }
        let control = &self.selects[&id];
        // A rejected selection can leave the widget ahead of the restored form,
        // even when the cached choices and committed value did not change.
        if control.state.read(cx).selected_value() != desired {
            control
                .state
                .update(cx, |state, cx| state.set_selected_value(&value, window, cx));
        }
        property_select(
            Select::new(&control.state)
                .id(SharedString::from(format!(
                    "property-select-{}",
                    id.identity()
                )))
                .accessibility_label(t!(self.field_spec(id).label))
                .disabled(disabled)
                .when(references, |select| {
                    let label = if zipzi_editor_core::property::document::is_motion_effect_field(id)
                    {
                        "properties.add_effect_parameter"
                    } else {
                        "properties.add_mask"
                    };
                    select.placeholder(t!(label))
                }),
        )
        .into_any_element()
    }

    fn number_options(&self, id: PropertyKey) -> SlideNumberOptions {
        let field = self.field_spec(id);
        let spec = field.binding;
        let (min, max) = self
            .field_spec(id)
            .number_bounds(self.form.committed_values());
        SlideNumberOptions {
            value: self.form.fields[&id]
                .parsed
                .as_ref()
                .ok()
                .and_then(|value| value.text().parse::<f64>().ok())
                .unwrap_or(0.)
                * field.scale,
            min: min * field.scale,
            max: max * field.scale,
            step: if spec.value_type == zipzi_editor_core::PropertyType::Integer {
                spec.step.max(1.)
            } else {
                spec.step * field.scale
            },
            drag_distance: field.drag_distance,
            disabled: self.disabled || spec.readonly,
        }
    }

    pub(super) fn render_field(
        &mut self,
        id: PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_field_layout(id, FieldLayout::Row, window, cx)
    }
    pub(super) fn render_inline_field(
        &mut self,
        id: PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_field_layout(id, FieldLayout::Inline, window, cx)
    }
    pub(super) fn render_field_control(
        &mut self,
        id: PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_field_layout(id, FieldLayout::Cell, window, cx)
    }
    fn render_field_layout(
        &mut self,
        id: PropertyKey,
        layout: FieldLayout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(field) = self.form.fields.get(&id).cloned() else {
            return div().into_any_element();
        };
        let spec = self.field_spec(id);
        let epoch = self.epoch;
        let unavailable = spec.binding.keyframed
            && self
                .target
                .as_ref()
                .is_some_and(|target| !target.scope.shape_editable());
        let disabled =
            self.disabled || spec.binding.readonly || unavailable || window.has_active_dialog(cx);
        let body = if unavailable {
            use zipzi_editor_core::PropertyScope;
            let reason = match self.target.as_ref().map(|target| &target.scope) {
                Some(PropertyScope::UnavailableGlueBlendShape { reason }) => reason.clone(),
                Some(PropertyScope::DeformerBlendShape | PropertyScope::OffscreenBlendShape) => {
                    t!("properties.deformer_blend_base").into_owned()
                }
                _ => t!("properties.select_keyform").into_owned(),
            };
            div()
                .text_color(cx.theme().muted_foreground)
                .child(reason)
                .into_any_element()
        } else if spec.editor == FieldEditor::Color {
            self.render_color(id, disabled, window, cx)
        } else if spec.editor == FieldEditor::References {
            self.render_references(id, disabled, window, cx)
        } else if spec.editor == FieldEditor::Toggle {
            let checked = matches!(field.parsed, Ok(PropertyValue::Bool(true)));
            Checkbox::new(SharedString::from(format!(
                "property-toggle-{}",
                id.identity()
            )))
            .xsmall()
            .accessibility_label(t!(spec.label))
            .checked(checked)
            .disabled(disabled)
            .on_click(cx.listener(move |this, checked, window, cx| {
                if this.allowed(epoch, window, cx) {
                    this.set_value(id, PropertyValue::Bool(*checked), cx);
                }
            }))
            .into_any_element()
        } else if spec.editor == FieldEditor::BoneIcon {
            use crate::ui::bone_icon_picker::BoneIconPicker;
            use zipzi_editor_core::property::bone::LENGTH;
            let panel = cx.entity().downgrade();
            let picker =
                window.use_keyed_state(("bone-icon-picker", epoch as usize), cx, |window, cx| {
                    BoneIconPicker::new(
                        move |name, window, cx| {
                            let _ = panel.update(cx, |panel, cx| {
                                if panel.allowed(epoch, window, cx) {
                                    panel.set_value(id, PropertyValue::Text(name.to_owned()), cx);
                                }
                            });
                        },
                        window,
                        cx,
                    )
                });
            let point_bone = self
                .form
                .fields
                .get(&LENGTH.key)
                .and_then(|f| f.parsed.as_ref().ok()?.number())
                == Some(0.);
            picker.update(cx, |picker, cx| {
                picker.configure(&field.raw, point_bone, disabled, cx)
            });
            picker.into_any_element()
        } else if spec.editor == FieldEditor::Select {
            self.render_select(id, disabled, window, cx)
        } else if spec.editor == FieldEditor::BoneInheritance {
            self.render_bone_inheritance(id, &field.raw, disabled, cx)
        } else {
            self.ensure_control(id, window, cx);
            let options = self.number_options(id);
            let control = self.controls.get_mut(&id).unwrap();
            let input = control.input.clone();
            if control.displayed != field.raw || control.settled != field.revision {
                control.sync_draft(&field, window, cx);
            }
            let number = control.number.clone();
            let mut body = div()
                .flex()
                .items_center()
                .w_full()
                .min_w_0()
                .gap(compact::rem(compact::GAP));
            if spec.editor == FieldEditor::OptionalNumber {
                let custom = self.form.numeric_visible(id);
                body = body.child(
                    Checkbox::new(SharedString::from(format!(
                        "property-custom-{}",
                        id.identity()
                    )))
                    .label(t!("properties.custom").into_owned())
                    .xsmall()
                    .checked(custom)
                    .disabled(disabled)
                    .on_click(cx.listener(
                        move |this, custom: &bool, window, cx| {
                            if this.allowed(epoch, window, cx) {
                                this.set_value(
                                    id,
                                    PropertyValue::OptionalFloat(custom.then_some(0.)),
                                    cx,
                                );
                            }
                        },
                    )),
                );
            }
            if self.form.numeric_visible(id) {
                let editor = if let Some(number) = &number {
                    number.update(cx, |number, cx| {
                        number.configure(t!(spec.label).into_owned(), options, cx)
                    });
                    number.clone().into_any_element()
                } else {
                    compact::input(Input::new(&input))
                        .map(|input| Styled::h(input, compact::rem(compact::NUMBER_CONTROL)))
                        .line_height(compact::rem(14.))
                        .disabled(disabled)
                        .aria_label(t!(spec.label))
                        .into_any_element()
                };
                body = body.child(
                    div()
                        .id(SharedString::from(format!(
                            "property-input-{}",
                            id.identity()
                        )))
                        .test_support()
                        .flex_1()
                        .min_w_0()
                        .w_full()
                        .child(editor),
                );
            }
            body.into_any_element()
        };
        let label = t!(spec.label).into_owned();
        let row = match layout {
            FieldLayout::Row => compact::property_row(label, body, cx),
            FieldLayout::Inline => compact::inline_property_row(label, body, cx),
            FieldLayout::Cell => div().min_w_0().w_full().child(body),
        };
        row.id(SharedString::from(format!(
            "object-property-{}",
            id.identity()
        )))
        .test_support()
        .into_any_element()
    }

    pub(super) fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.allowed(self.epoch, window, cx) {
            return false;
        }
        if self.composing_input(window, cx) {
            return false;
        }
        if self.preview.is_some() {
            let text_preview = self
                .preview
                .as_ref()
                .is_some_and(|(id, _)| self.field_spec(*id).live_text);
            self.cancel_preview(cx);
            if text_preview {
                window.focus(&self.focus, cx);
            }
            return true;
        }
        if let Some(color) = self
            .colors
            .values()
            .find(|color| color.state.read(cx).owns_focus(window, cx))
            .map(|color| color.state.clone())
        {
            color.update(cx, |state, cx| state.cancel(cx));
            return true;
        }
        let Some((&id, _)) = self
            .controls
            .iter()
            .find(|(_, control)| control.input.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        if self.composing(id, window, cx) {
            return false;
        }
        self.reload_field(id, cx);
        window.focus(&self.focus, cx);
        true
    }

    pub(crate) fn active_property_edit(
        &self,
        forms: &property_form::PropertyForms,
        window: &Window,
        cx: &App,
    ) -> bool {
        if self.focused_slot_color(window, cx).is_some() {
            return true;
        }
        if !self.visible || self.disabled {
            return false;
        }
        if self.preview.is_some() {
            return true;
        }
        let Some(target) = &self.target else {
            return false;
        };
        let Some((&id, control)) = self
            .controls
            .iter()
            .find(|(_, control)| control.input.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        let live_raw = control.input.read(cx).value();
        forms
            .entries
            .get(target)
            .is_some_and(|form| form.field_active(id, live_raw.as_ref()))
    }

    fn composing(&self, id: PropertyKey, window: &mut Window, cx: &mut App) -> bool {
        use gpui_kit::EntityInputHandler;
        self.controls[&id].input.update(cx, |input, cx| {
            input.marked_text_range(window, cx).is_some()
        })
    }

    pub(crate) fn composing_input(&self, window: &mut Window, cx: &mut App) -> bool {
        self.colors.values().any(|control| {
            control
                .state
                .update(cx, |state, cx| state.composing(window, cx))
        }) || self
            .controls
            .iter()
            .find(|(_, control)| control.input.read(cx).focus_handle(cx).is_focused(window))
            .map(|(&id, _)| id)
            .is_some_and(|id| self.composing(id, window, cx))
    }

    pub(crate) fn focused_input_snapshot(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(PropertyTarget, PropertyKey, String)> {
        if !self.visible {
            return None;
        }
        let (id, raw) = self
            .controls
            .iter()
            .find(|(_, control)| control.input.read(cx).focus_handle(cx).is_focused(window))
            .map(|(&id, control)| (id, control.input.read(cx).value().to_string()))
            .or_else(|| {
                self.colors.iter().find_map(|(&id, color)| {
                    color
                        .state
                        .read(cx)
                        .inline_text(window, cx)
                        .map(|raw| (id, raw))
                })
            })?;
        Some((self.target.clone()?, id, raw))
    }

    pub(super) fn property_action(
        &mut self,
        action: zipzi_editor_core::CommandId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use zipzi_editor_core::CommandId::{CancelProperty, CommitProperty};
        if let Some(color) = self.focused_slot_color(window, cx) {
            if window.has_active_dialog(cx) {
                return false;
            }
            match action {
                CommitProperty => color.update(cx, |s, cx| s.accept(window, cx)),
                CancelProperty => color.update(cx, |s, cx| s.cancel(cx)),
                _ => return false,
            }
            return true;
        }
        if !matches!(action, CommitProperty | CancelProperty)
            || !self.allowed(self.epoch, window, cx)
        {
            return false;
        }
        if action == CancelProperty {
            return self.escape(window, cx);
        }
        if let Some(color) = self
            .colors
            .values()
            .find(|color| color.state.read(cx).owns_focus(window, cx))
            .map(|color| color.state.clone())
        {
            color.update(cx, |state, cx| state.accept(window, cx));
            return true;
        }
        if self.preview.is_some() {
            if let Some(color) = self
                .preview
                .as_ref()
                .and_then(|(id, _)| self.colors.get(id))
                .map(|control| control.state.clone())
            {
                color.update(cx, |state, cx| state.accept(window, cx));
                return true;
            }
            let id = self.preview.as_ref().unwrap().0;
            self.finish_text_preview(cx);
            self.finish_number_text(id, window, cx);
            return true;
        }
        let Some((&id, _)) = self
            .controls
            .iter()
            .find(|(_, control)| control.input.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        if self.composing(id, window, cx) {
            return true;
        }
        let raw = self.controls[&id].input.read(cx).value().to_string();
        self.edit_text(id, raw, cx);
        self.commit_field(id, cx);
        self.finish_number_text(id, window, cx);
        true
    }

    fn finish_number_text(&self, id: PropertyKey, window: &mut Window, cx: &mut App) {
        // Kept widgets must still leave text-edit mode on Enter, so the next
        // pointer gesture scrubs rather than selecting text.
        if self.controls.get(&id).is_some_and(|control| {
            control.number.is_some() && control.input.read(cx).focus_handle(cx).is_focused(window)
        }) {
            window.focus(&self.focus, cx);
        }
    }
}
