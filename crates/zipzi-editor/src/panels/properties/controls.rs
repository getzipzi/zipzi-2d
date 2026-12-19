mod preview;
mod sync;
mod widgets;
use super::*;
use crate::properties::{
    self, Choice, FieldEditor, InspectorTarget,
    form::{self as property_form, PropertyForm},
};
use crate::ui::slide_number_input::SlideNumberInput;
use gpui_kit::component::{
    input::InputState,
    select::{SearchableVec, Select, SelectItem, SelectState},
};
use zipzi_editor_core::{PanelKind, PropertyKey, PropertyValue};

impl SelectItem for Choice {
    type Value = String;
    fn title(&self) -> SharedString {
        self.label.clone()
    }
    fn value(&self) -> &String {
        &self.value
    }
}

pub(super) use compact::property_select;

/// Only retain one inspector's raw candidates. Selection filtering and
/// unknown imported values are per-control and never enter the cache.
#[derive(Default)]
pub(super) struct TreeChoices {
    source: Option<(DocumentId, ObjectRef, u64, String)>,
    fields: std::collections::HashMap<PropertyKey, Vec<Choice>>,
}

fn hierarchy_field(target: &InspectorTarget, id: PropertyKey) -> bool {
    use zipzi_editor_core::{
        ObjectKind,
        property::{bone, deformer, mesh},
    };
    // MeshDeform also presents ordinary mesh fields. These object-scoped
    // keys exclude timeline-only vertex, influence and curve selectors.
    match target.object.kind {
        ObjectKind::Mesh => [mesh::PART.key, mesh::ATTACHED_TO.key, mesh::MASKS.key].contains(&id),
        ObjectKind::Deformer => [deformer::PART.key, deformer::PARENT.key].contains(&id),
        ObjectKind::Bone => id == bone::PARENT.key,
        _ => false,
    }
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
    #[cfg(all(feature = "benchmark", feature = "test-support"))]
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

    #[cfg(all(feature = "benchmark", feature = "test-support"))]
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

    #[cfg(all(feature = "benchmark", feature = "test-support"))]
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

    pub(super) fn allowed(&self, epoch: u64, window: &mut Window, cx: &mut App) -> bool {
        !self.disabled && self.target_allowed(epoch, window, cx)
    }

    fn target_allowed(&self, epoch: u64, window: &mut Window, cx: &mut App) -> bool {
        self.visible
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
                        target.motion_object()
                            || target.is_parameter_mapping()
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
                if let Some(form) = state.authoring.property_forms.entries.get_mut(&target) {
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
                                if let Some(form) =
                                    state.authoring.property_forms.entries.get_mut(&target)
                                {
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
                            if let Some(form) =
                                state.authoring.property_forms.entries.get_mut(&target)
                            {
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
            .authoring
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
                    state
                        .authoring
                        .property_forms
                        .commit(&mut state.editor, &target, id)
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
                if let Some(form) = state.authoring.property_forms.entries.get_mut(&target) {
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
                    state.authoring.property_forms.entries.get_mut(&target),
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

    pub(crate) fn current_target(&self) -> Option<&InspectorTarget> {
        self.target.as_ref()
    }

    /// Publish settled text back to controls before queued blur/change events.
    /// No owner access here: the edit coordinator holds the owner entity borrow.
    pub(crate) fn settled_inputs(
        &mut self,
        form: PropertyForm,
        force: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !force && self.form == form {
            return;
        }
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
    ) -> Option<(InspectorTarget, PropertyKey, properties::PreviewToken)> {
        if self.visible == visible {
            return None;
        }
        self.visible = visible;
        if !visible {
            self.physics = None;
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
    ) -> Option<(InspectorTarget, PropertyKey, String)> {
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
