use super::*;
mod activation;
mod links;
use crate::authoring::{AuthoringContext, animation::AnimationAction};
use crate::ui::object_reference;
use crate::ui::slide_number_input::{
    SlideNumberChange, SlideNumberGesture, SlideNumberInput, SlideNumberOptions, format_one_decimal,
};
use zipzi_core::document::ExpressionTarget;
use zipzi_editor_core::property::animation_entry::VALUE;
use zipzi_editor_core::{
    Editor, ObjectKind, ObjectRef, PropertyEditToken, PropertyPatch, PropertyValue,
};

#[derive(Default)]
pub(super) struct ExpressionTable {
    rows: Option<Rows>,
    pub(super) activation: Option<activation::KeyEditor>,
    pub(super) inputs: HashMap<String, ValueInput>,
}

pub(super) struct Rows {
    document: DocumentId,
    revision: u64,
    expression: String,
    search: String,
    collapsed: bool,
    rows: Arc<[TimelineRow]>,
}

pub(super) struct ValueInput {
    input: Entity<InputState>,
    pub(super) number: Entity<SlideNumberInput>,
    revision: u64,
    _events: [Subscription; 3],
}

pub(super) struct ValueEdit {
    pub(super) token: PropertyEditToken,
    pub(super) expression: String,
    patch: PropertyPatch,
}

pub(super) fn can_edit_expression(editor: &Editor) -> bool {
    editor.expression_target().is_some() && editor.animation().is_some_and(|a| !a.playing)
}

impl FunctionEditor {
    #[cfg(test)]
    pub(crate) fn expression_input(&self, id: &str) -> Entity<InputState> {
        self.expression_table_state.inputs[id].input.clone()
    }

    #[cfg(test)]
    pub(crate) fn expression_number(&self, id: &str) -> Entity<SlideNumberInput> {
        self.expression_table_state.inputs[id].number.clone()
    }

    #[cfg(test)]
    pub(crate) fn expression_row_name(&self, id: &str) -> &str {
        &self
            .visible_rows
            .iter()
            .find(|row| matches!(&row.id, TimelineRowId::Object(object) if object.id == id))
            .unwrap()
            .name
    }

    pub(super) fn expression_table(
        &mut self,
        editor: &Editor,
        id: &str,
        cx: &Context<Self>,
    ) -> AnyElement {
        let rows = self.expression_rows(&self.view.clone(), editor, id);
        self.visible_rows = rows.clone();
        if let Some(axis) = self.activation_axis(editor, id, cx) {
            return axis;
        }
        self.expression_table_state.activation = None;
        uniform_list(
            "expression-table",
            rows.len(),
            cx.processor(move |this, range: std::ops::Range<usize>, window, cx| {
                range
                    .map(|i| {
                        let row = &rows[i];
                        let TimelineRowId::Object(object) = &row.id else {
                            unreachable!()
                        };
                        this.expression_row(row, object, window, cx)
                    })
                    .collect::<Vec<_>>()
            }),
        )
        .size_full()
        .into_any_element()
    }

    fn expression_rows(
        &mut self,
        state: &TimelineViewState,
        editor: &Editor,
        id: &str,
    ) -> Arc<[TimelineRow]> {
        let (Some(document), Some(doc)) = (editor.active_id(), editor.document()) else {
            return Arc::from([]);
        };
        let expression = ObjectRef::new(ObjectKind::Expression, id);
        let group = TimelineRowId::Object(expression);
        let collapsed = state.collapsed.contains(&group);
        let revision = doc.model_generation();
        if let Some(cached) = &self.expression_table_state.rows
            && cached.document == document
            && cached.revision == revision
            && cached.expression == id
            && cached.search == state.search
            && cached.collapsed == collapsed
        {
            return cached.rows.clone();
        }
        let Some(asset) = doc.expression_definition(id) else {
            self.expression_table_state.rows = None;
            return Arc::from([]);
        };
        if self
            .expression_table_state
            .rows
            .as_ref()
            .is_none_or(|previous| previous.document != document || previous.expression != id)
        {
            self.expression_table_state.inputs.clear();
        } else {
            self.expression_table_state
                .inputs
                .retain(|id, _| asset.entries.iter().any(|entry| &entry.id == id));
        }
        let model = doc.skeletal_document();
        let search = state.search.trim().to_lowercase();
        let group_matches = asset.name.to_lowercase().contains(&search);
        let entries: Vec<_> = asset
            .entries
            .iter()
            .filter_map(|entry| {
                let object = ObjectRef::new(ObjectKind::ExpressionEntry, &entry.id);
                let parameter = match &entry.target {
                    ExpressionTarget::Resolved { parameter_id } => model.parameter(parameter_id),
                    _ => None,
                };
                let runtime_id = match &entry.target {
                    ExpressionTarget::Unresolved { runtime_id } => runtime_id.as_str(),
                    _ => parameter.map_or("", |parameter| parameter.runtime_id.as_str()),
                };
                let name = parameter
                    .map(|parameter| parameter.name.trim())
                    .filter(|name| !name.is_empty())
                    .or_else(|| (!runtime_id.is_empty()).then_some(runtime_id))
                    .map_or_else(|| t!("authoring.unconfigured").into_owned(), str::to_owned);
                (group_matches
                    || name.to_lowercase().contains(&search)
                    || runtime_id.to_lowercase().contains(&search))
                .then(|| expression_row(TimelineRowId::Object(object), name, 1))
            })
            .collect();
        let rows = if group_matches || !entries.is_empty() {
            std::iter::once(expression_row(group, asset.name, 0))
                .chain(
                    entries
                        .into_iter()
                        .filter(|_| !collapsed || !search.is_empty()),
                )
                .collect()
        } else {
            Arc::from([])
        };
        self.expression_table_state.rows = Some(Rows {
            document,
            revision,
            expression: id.to_owned(),
            search: state.search.clone(),
            collapsed,
            rows: rows.clone(),
        });
        rows
    }

    fn expression_row(
        &mut self,
        row: &TimelineRow,
        object: &ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut element = div()
            .id(SharedString::from(format!(
                "timeline-expression-row-{}",
                object.id
            )))
            .test_support()
            .w_full()
            .h(px(self.row_height()))
            .flex()
            .items_center()
            .gap_1()
            .pl(compact::rem(6. + row.depth as f32 * 12.))
            .pr_1()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.4));
        let Some(owner) = self.owner.upgrade() else {
            return element.into_any_element();
        };
        let group = object.kind == ObjectKind::Expression;
        let allowed = self.allowed(window, cx);
        let editor = &owner.read(cx).editor;
        if group {
            let id = row.id.clone();
            let collapsed = editor
                .function_view_state()
                .is_some_and(|view| view.collapsed.contains(&id));
            element = element.child(
                Button::new("timeline-collapse-expression")
                    .ghost()
                    .xsmall()
                    .icon(if collapsed {
                        IconName::ChevronRight
                    } else {
                        IconName::ChevronDown
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.change_view(
                            |view| {
                                if !view.collapsed.remove(&id) {
                                    view.collapsed.insert(id.clone());
                                }
                            },
                            cx,
                        );
                    })),
            );
        }
        let name = if group {
            format!("{} · {}", t!("editor.expressions"), row.name)
        } else {
            row.name.clone()
        };
        if editor
            .active_inspection()
            .and_then(|selection| selection.object())
            .as_ref()
            == Some(object)
        {
            element = element.bg(cx.theme().primary.opacity(0.1));
        }
        let inspect = object.clone();
        element = element.child(object_reference::prefix(object.kind)).child(
            div()
                .id(SharedString::from(format!("expression-name-{}", object.id)))
                .test_support()
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, w, cx| {
                    this.inspect_expression_key(inspect.clone(), w, cx)
                }))
                .flex_1()
                .max_w(compact::rem(300.))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .child(name),
        );
        let object = object.clone();
        if group {
            let name = row.name.clone();
            let can_add = allowed
                && can_edit_expression(editor)
                && editor
                    .document()
                    .is_some_and(|doc| doc.ensure_editable(std::slice::from_ref(&object)).is_ok());
            element = element.child(
                Button::new("timeline-add-expression-entry")
                    .ghost()
                    .xsmall()
                    .icon(IconName::Plus)
                    .tooltip(t!("authoring.new_expression_entry"))
                    .disabled(!can_add)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.finish_number(cx);
                        let owner = this.owner.clone();
                        let object = object.clone();
                        let Some(document) = owner
                            .upgrade()
                            .and_then(|owner| owner.read(cx).editor.active_id())
                        else {
                            return;
                        };
                        let name = name.clone();
                        window.open_alert_dialog(cx, move |dialog, _, _| {
                            let (owner, object) = (owner.clone(), object.clone());
                            dialog
                                .confirm()
                                .title(t!("authoring.new_expression_entry"))
                                .child(
                                    div()
                                        .id("expression-add-dialog")
                                        .test_support()
                                        .child(name.clone()),
                                )
                                .on_ok(move |_, window, cx| {
                                    let (owner, object) = (owner.clone(), object.clone());
                                    window.defer(cx, move |window, cx| {
                                        let _ = owner.update(cx, |owner, cx| {
                                            let editor = &owner.editor;
                                            if editor.active_id() != Some(document)
                                                || !can_edit_expression(editor)
                                                || editor.expression_target()
                                                    != Some(object.id.as_str())
                                            {
                                                return;
                                            }
                                            if let Some(context) = AuthoringContext::capture(editor)
                                            {
                                                owner.run_animation_action(
                                                    context,
                                                    AnimationAction::Create(
                                                        ObjectKind::ExpressionEntry,
                                                        Some(object),
                                                    ),
                                                    window,
                                                    cx,
                                                );
                                            }
                                        });
                                    });
                                    true
                                })
                        });
                    })),
            );
        } else if let Some(value) = editor.document().and_then(|doc| {
            doc.skeletal_document()
                .expression_entry(&object.id)
                .map(|(_, entry)| entry.value)
        }) {
            let doc = editor.document().unwrap();
            let disabled = !allowed
                || !can_edit_expression(editor)
                || doc.ensure_editable(std::slice::from_ref(&object)).is_err();
            let revision = doc.model_generation();
            let model = doc.skeletal_document();

            let linked = model
                .expression_calls(editor.expression_target().unwrap_or_default())
                .any(|l| l.outputs.contains_key(&object.id));
            element = element.children(links::button(
                self.owner.clone(),
                editor,
                &model,
                &object.id,
                disabled,
            ));
            let animated = model
                .expression_entry(&object.id)
                .is_some_and(|(a, _)| model.expression_curve(&a.id, &object.id).is_some());
            use zipzi_core::document::ExpressionBlend as Blend;
            let current = model
                .expression_entry(&object.id)
                .and_then(|(_, e)| e.blend)
                .unwrap_or(Blend::Add);
            let blend_name = |mode| match mode {
                Blend::Add => t!("workspace.blend_add").into_owned(),
                Blend::Multiply => t!("workspace.blend_multiply").into_owned(),
                Blend::Overwrite => t!("workspace.blend_overwrite").into_owned(),
            };
            let host = self.owner.clone();
            let token = editor.inspection_context_token();
            let entry = object.id.clone();
            element = element.child(
                Button::new(SharedString::from(format!("expression-blend-{entry}")))
                    .ghost()
                    .xsmall()
                    .label(blend_name(current))
                    .disabled(disabled)
                    .dropdown_menu(move |m, _, _| {
                        let mut menu = compact::menu(m);
                        for mode in [Blend::Add, Blend::Multiply, Blend::Overwrite] {
                            let host = host.clone();
                            let key = entry.clone();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div()
                                        .id(SharedString::from(format!("entry-blend-{mode:?}")))
                                        .test_support()
                                        .child(blend_name(mode))
                                })
                                .checked(mode == current)
                                .on_click(move |_, w, cx| {
                                    if mode == current {
                                        return;
                                    }
                                    let _ = host.update(cx, |o, cx| {
                                        let Some(id) = o.editor.active_id() else {
                                            return;
                                        };
                                        if !o.prepare_property_inputs(id, w, cx)
                                            || token.is_none()
                                            || token != o.editor.inspection_context_token()
                                            || !can_edit_expression(&o.editor)
                                        {
                                            return;
                                        }
                                        let result = (|| -> anyhow::Result<()> {
                                            let Some(doc) = o
                                                .editor
                                                .document()
                                                .filter(|d| d.model_generation() == revision)
                                            else {
                                                return Ok(());
                                            };
                                            let address = doc.expression_entry_address(&key)?;
                                            if address.owner.as_deref()
                                                != o.editor.expression_target()
                                            {
                                                return Ok(());
                                            }
                                            let mut fields = address.value.clone();
                                            fields.blend = Some(mode);
                                            let plan =
                                                doc.plan_expression_entry_patch(&address, fields)?;
                                            o.editor.execute_expression_authoring(id, &plan)?;
                                            Ok(())
                                        })();
                                        o.complete_edit(result, cx);
                                    });
                                }),
                            );
                        }
                        menu
                    }),
            );
            if linked {
                return element.into_any_element();
            }
            let entry = object.id.clone();
            let label = t!("timeline.contribution_curve").into_owned();
            element = element.child(
                Button::new(SharedString::from(format!("expression-curve-{entry}")))
                    .xsmall()
                    .ghost()
                    .label(if animated { "ƒ(t)" } else { "ƒ" })
                    .tooltip(label.clone())
                    .accessibility_label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.finish_number(cx);
                        this.activation_key(&entry, None, w, cx);
                    })),
            );

            element = element
                .child(self.expression_value_input(object, value, revision, disabled, window, cx));
        }
        element.into_any_element()
    }

    fn expression_value_input(
        &mut self,
        object: ObjectRef,
        value: f32,
        revision: u64,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let text = axis::number(f64::from(value));
        let label = t!("authoring.expression_value").into_owned();
        let options = SlideNumberOptions {
            value: f64::from(value),
            min: f64::from(f32::MIN),
            max: f64::from(f32::MAX),
            step: 0.01,
            drag_distance: None,
            disabled,
        };
        let control = self
            .expression_table_state
            .inputs
            .entry(object.id.clone())
            .or_insert_with(|| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(text.clone()));
                let number = cx.new(|cx| {
                    SlideNumberInput::new(input.clone(), label.clone(), options, window, cx)
                        .readout_format(format_one_decimal)
                });
                let entry = object.clone();
                let events =
                    cx.subscribe_in(&input, window, move |this, input, event, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur)
                            && this
                                .expression_table_state
                                .inputs
                                .get(&entry.id)
                                .is_some_and(|control| &control.input == input)
                        {
                            this.commit_expression_value(&entry.id, window, cx);
                        }
                    });
                let entry = object.clone();
                let gesture = cx.subscribe_in(
                    &number,
                    window,
                    move |this, number, event: &SlideNumberGesture, window, cx| {
                        if !this
                            .expression_table_state
                            .inputs
                            .get(&entry.id)
                            .is_some_and(|control| &control.number == number)
                        {
                            return;
                        }
                        match event {
                            SlideNumberGesture::Begin => {
                                this.begin_expression_drag(&entry, window, cx)
                            }
                            SlideNumberGesture::End => {
                                this.finish_expression_drag(&entry.id, true, window, cx)
                            }
                            SlideNumberGesture::Cancel => {
                                this.finish_expression_drag(&entry.id, false, window, cx)
                            }
                        }
                    },
                );
                let entry = object.clone();
                let slide = cx.subscribe_in(
                    &number,
                    window,
                    move |this, number, event: &SlideNumberChange, window, cx| {
                        if this
                            .expression_table_state
                            .inputs
                            .get(&entry.id)
                            .is_some_and(|control| &control.number == number)
                            && number.read(cx).is_sliding()
                        {
                            this.update_expression_drag(&entry.id, event.0 as f32, window, cx);
                        }
                    },
                );
                ValueInput {
                    input,
                    number,
                    revision,
                    _events: [events, gesture, slide],
                }
            });
        if disabled || !control.input.read(cx).focus_handle(cx).is_focused(window) {
            control.revision = revision;
            if control.input.read(cx).value().as_ref() != text {
                control
                    .input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        control
            .number
            .update(cx, |number, cx| number.configure(label, options, cx));
        div()
            .id(SharedString::from(format!(
                "timeline-expression-value-{}",
                object.id
            )))
            .test_support()
            .w(compact::rem(62.))
            .flex_shrink_0()
            .child(control.number.clone())
    }

    fn begin_expression_drag(
        &mut self,
        entry: &ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) || self.interaction.is_some() {
            return;
        }
        self.finish_number(cx);
        let revision = self.expression_table_state.inputs[&entry.id].revision;
        let result = self
            .owner
            .update(cx, |owner, _| -> anyhow::Result<Option<ValueEdit>> {
                let editor = &mut owner.editor;
                let Some(doc) = editor.document().filter(|doc| {
                    can_edit_expression(editor) && doc.model_generation() == revision
                }) else {
                    return Ok(None);
                };
                let model = doc.skeletal_document();
                let Some((expression, _)) = model.expression_entry(&entry.id) else {
                    return Ok(None);
                };
                if editor.expression_target() != Some(expression.id.as_str()) {
                    return Ok(None);
                }
                let expected = doc.property_values(entry)?;
                let patch = PropertyPatch {
                    scope: doc.property_scope(entry),
                    changes: [(VALUE.key, expected[&VALUE.key].clone())].into(),
                    expected,
                };
                let context = editor
                    .editing_context_token()
                    .ok_or_else(|| anyhow::anyhow!("Expression context changed"))?;
                let token = editor.begin_property_edit(context, entry.clone(), &patch)?;
                Ok(Some(ValueEdit {
                    token,
                    expression: expression.id.clone(),
                    patch,
                }))
            });
        match result {
            Ok(Ok(edit)) => {
                self.interaction = edit.map(TimelineInteraction::Expression);
            }
            Ok(Err(error)) => {
                self.error = Some(error.to_string());
                cx.notify();
            }
            Err(_) => {}
        }
    }

    fn update_expression_drag(
        &mut self,
        id: &str,
        value: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !value.is_finite() || !self.allowed(window, cx) {
            return;
        }
        let Some(operation @ TimelineOperation::Expression(..)) = self.operation() else {
            return;
        };
        let Some(edit) = TimelineInteraction::expression_mut(&mut self.interaction)
            .filter(|edit| edit.token.object.id == id)
        else {
            return;
        };
        edit.patch
            .changes
            .insert(VALUE.key, PropertyValue::Float(value));
        let result = self.owner.update(cx, |owner, cx| -> anyhow::Result<bool> {
            if !operation.valid(&owner.editor) {
                return Ok(false);
            }
            owner
                .editor
                .update_property_edit(&edit.token, &edit.patch)?;
            owner.refresh_motion_candidate(frame_trace::current_input(), cx);
            Ok(true)
        });
        if let Ok(Err(error)) = &result {
            self.error = Some(error.to_string());
            cx.notify();
        }
        if !matches!(result, Ok(Ok(true))) {
            self.finish_expression_drag(id, false, window, cx);
        }
    }

    fn finish_expression_drag(
        &mut self,
        id: &str,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let operation = self.operation();
        if self
            .expression_edit()
            .is_none_or(|edit| edit.token.object.id != id)
        {
            return;
        }
        let edit = self
            .take_expression_edit()
            .expect("validated expression drag");
        let commit = commit && self.allowed(window, cx);
        let _ = self.owner.update(cx, |owner, cx| {
            let result = if commit && operation.as_ref().is_some_and(|op| op.valid(&owner.editor)) {
                let result = owner.editor.finish_property_edit(&edit.token);
                if result.is_err() {
                    owner.editor.cancel_property_edit(&edit.token);
                }
                result
            } else {
                owner.editor.cancel_property_edit(&edit.token);
                Ok(())
            };
            owner.complete_edit(result, cx);
        });
        cx.notify();
    }

    pub(super) fn finish_focused_expression_input(
        &mut self,
        commit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((id, control)) = self
            .expression_table_state
            .inputs
            .iter()
            .find(|(_, control)| control.input.read(cx).focus_handle(cx).is_focused(window))
        else {
            return false;
        };
        if commit {
            self.commit_expression_value(&id.clone(), window, cx);
        } else {
            let value = self.owner.upgrade().and_then(|owner| {
                let model = owner.read(cx).editor.document()?.skeletal_document();
                model.expression_entry(id).map(|(_, entry)| entry.value)
            });
            if let Some(value) = value {
                control.input.update(cx, |input, cx| {
                    input.set_value(axis::number(f64::from(value)), window, cx)
                });
            }
            window.focus(&self.focus, cx);
        }
        true
    }

    fn commit_expression_value(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(window, cx) {
            return;
        }
        let control = &self.expression_table_state.inputs[id];
        let revision = control.revision;
        let value = control
            .input
            .read(cx)
            .value()
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite());
        let owner = self.owner.clone();
        let Some(context) = owner
            .upgrade()
            .and_then(|owner| AuthoringContext::capture(&owner.read(cx).editor))
        else {
            return;
        };
        let timeline = cx.weak_entity();
        let id = id.to_owned();
        // The shared authoring boundary inspects the Timeline's input capture.
        window.defer(cx, move |window, cx| {
            let updated = owner.update(cx, |owner, cx| {
                let result = (|| {
                    let editor = &owner.editor;
                    let Some(doc) = editor.document().filter(|doc| {
                        can_edit_expression(editor) && doc.model_generation() == revision
                    }) else {
                        return Ok(None);
                    };
                    let address = doc.expression_entry_address(&id)?;
                    if editor.expression_target() != address.owner.as_deref() {
                        return Ok(None);
                    }
                    let value = value.ok_or_else(|| {
                        anyhow::anyhow!(t!("timeline.invalid_number").into_owned())
                    })?;
                    if value == address.value.value {
                        return Ok(None);
                    }
                    owner.execute_authoring(context, window, cx, |editor, document| {
                        let doc = editor.document().unwrap();
                        let mut fields = address.value.clone();
                        fields.value = value;
                        let plan = doc.plan_expression_entry_patch(&address, fields)?;
                        editor.execute_expression_authoring(document, &plan)
                    })?;
                    Ok(Some(owner.editor.document().unwrap().model_generation()))
                })();
                let updated = result.as_ref().ok().copied().flatten();
                if !matches!(result, Ok(None)) {
                    owner.complete_edit(result.map(|_| ()), cx);
                }
                updated
            });
            if let Ok(Some(revision)) = updated {
                let _ = timeline.update(cx, |timeline, _| {
                    if let Some(control) = timeline.expression_table_state.inputs.get_mut(&id) {
                        control.revision = revision;
                    }
                });
            }
        });
    }

    pub(super) fn inspect_expression_key(
        &self,
        object: ObjectRef,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.target(cx).filter(|_| self.allowed(window, cx)) else {
            return;
        };
        let _ = self.owner.update(cx, |owner, cx| {
            let result = (|| {
                let Some(id) = owner.editor.expression_target() else {
                    return Ok(());
                };
                if object.kind == ObjectKind::Expression {
                    if object.id != id {
                        return Ok(());
                    }
                } else if !owner
                    .editor
                    .document()
                    .and_then(|d| d.expression_entry(&object.id))
                    .is_some_and(|(a, _)| a.id == id)
                {
                    return Ok(());
                }
                owner.inspect_panel_object(
                    target.document,
                    &object,
                    zipzi_editor_core::PanelKind::FunctionEditor,
                    window,
                    cx,
                )
            })();
            owner.presentation.animation_anchor = None;
            owner.complete_edit(result, cx);
        });
    }
}

fn expression_row(id: TimelineRowId, name: String, depth: usize) -> TimelineRow {
    TimelineRow {
        id,
        name,
        depth,
        channel: None,
        track_id: None,
        keys: vec![],
        summary: Arc::from([]),
    }
}
