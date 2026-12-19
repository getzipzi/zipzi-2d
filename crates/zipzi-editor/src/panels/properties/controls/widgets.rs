use super::*;
use crate::ui::keyframe_mark::KeyframeMark;
use crate::ui::slide_number_input::{SlideNumberChange, SlideNumberGesture, SlideNumberOptions};
use gpui_kit::component::{
    IndexPath,
    checkbox::Checkbox,
    input::{Input, InputEvent},
    select::SelectEvent,
};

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

impl PropertiesPanel {
    pub(in super::super) fn ensure_control(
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
                                .authoring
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
            let disabled = self.field_disabled(spec.binding, window, cx);
            let number = cx.new(|cx| {
                let mut control = SlideNumberInput::new(
                    input.clone(),
                    t!(spec.label).into_owned(),
                    self.number_options(id, disabled),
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

    pub(in super::super) fn render_select(
        &mut self,
        id: PropertyKey,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let spec = self.field_spec(id);
        let kinds = crate::ui::object_reference::target_kinds(id);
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
        let hierarchy = self
            .target
            .as_ref()
            .filter(|target| hierarchy_field(target, id));
        let key = ChoiceKey {
            revision: self
                .owner
                .upgrade()
                .and_then(|owner| {
                    owner.read(cx).editor.document().map(|doc| {
                        if hierarchy.is_some() {
                            doc.hierarchy_choices_revision()
                        } else {
                            doc.model_generation()
                        }
                    })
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
            if let Some(target) = hierarchy {
                let source = (
                    target.document,
                    target.object.clone(),
                    key.revision,
                    key.locale.clone(),
                );
                if self.tree_choices.source.as_ref() != Some(&source) {
                    self.tree_choices.source = Some(source);
                    self.tree_choices.fields.clear();
                }
            }
            let cached = hierarchy.and_then(|_| self.tree_choices.fields.get(&id).cloned());
            let mut choices = if let Some(choices) = cached {
                gpui_kit::frame_trace::emit(
                    gpui_kit::frame_trace::next_id(),
                    "property_tree_reused",
                    &[],
                );
                choices
            } else {
                #[cfg(test)]
                {
                    self.choice_builds += 1;
                }
                gpui_kit::frame_trace::emit(
                    gpui_kit::frame_trace::next_id(),
                    "property_choices_built",
                    &[("tree", hierarchy.is_some() as u64)],
                );
                let candidates = self
                    .owner
                    .upgrade()
                    .and_then(|owner| {
                        owner.read(cx).editor.document().map(|document| {
                            self.target
                                .as_ref()
                                .and_then(|target| {
                                    if let Some(choices) = target
                                        .timeline()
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
                                    spec.choices.expect("Select requires a choices provider")(
                                        document,
                                    )
                                })
                        })
                    })
                    .unwrap_or_default();

                if hierarchy.is_some() {
                    self.tree_choices.fields.insert(id, candidates.clone());
                }
                candidates
            };

            // Retain imported unknown values until the user explicitly replaces them.
            if references {
                choices.retain(|choice| !selected.contains(&choice.value));
            }
            if !references && !choices.iter().any(|choice| choice.value == value) {
                let label = self
                    .owner
                    .upgrade()
                    .and_then(|owner| {
                        let index = owner.read(cx).editor.document()?.object_index();
                        kinds.iter().find_map(|kind| {
                            index
                                .get(&ObjectRef::new(*kind, &value))
                                .map(|info| info.name.clone())
                        })
                    })
                    .unwrap_or_else(|| value.clone());
                choices.push(Choice {
                    label: label.into(),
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
                        .searchable(spec.searchable || !kinds.is_empty())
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
        use crate::ui::object_reference as reference;

        let resolved = self.owner.upgrade().and_then(|owner| {
            if kinds.is_empty() || value.is_empty() {
                return None;
            }
            let view = owner.read(cx);
            let index = view.editor.document()?.object_index();
            kinds
                .iter()
                .map(|kind| ObjectRef::new(*kind, &value))
                .find(|r| index.get(r).is_some())
        });
        let owner = self.owner.clone();
        let context = owner
            .upgrade()
            .and_then(|v| crate::authoring::AuthoringContext::capture(&v.read(cx).editor));
        let panel = cx.weak_entity();
        let epoch = self.epoch;
        let can_clear =
            !value.is_empty() && control.choices.iter().any(|choice| choice.value.is_empty());
        let action_key = format!("property-select-{}", id.identity());
        property_select(
            Select::new(&control.state)
                .when(references, |select| {
                    select.prefix(move || {
                        let kind =
                            if zipzi_editor_core::property::document::is_motion_effect_field(id) {
                                zipzi_editor_core::ObjectKind::Parameter
                            } else {
                                zipzi_editor_core::ObjectKind::Mesh
                            };
                        reference::object_icon(kind).xsmall().into_any_element()
                    })
                })
                .when_some(
                    resolved
                        .as_ref()
                        .map(|r| r.kind)
                        .or_else(|| (kinds.len() == 1).then(|| kinds[0])),
                    |select, kind| select.prefix(move || reference::prefix(kind)),
                )
                .when(
                    can_clear || (resolved.is_some() && context.is_some()),
                    |select| {
                        select.suffix(move || {
                            let locate = resolved.clone().zip(context).map(|(r, c)| {
                                reference::locate_button(&action_key, owner.clone(), c, r)
                            });
                            let clear = can_clear.then(|| {
                                let panel = panel.clone();
                                reference::clear_button(&action_key, disabled).on_click(
                                    move |_, win, cx| {
                                        cx.stop_propagation();
                                        _ = panel.update(cx, |p, cx| {
                                            if p.allowed(epoch, win, cx) {
                                                p.set_value(
                                                    id,
                                                    PropertyValue::Text(String::new()),
                                                    cx,
                                                );
                                            }
                                        });
                                    },
                                )
                            });
                            reference::suffix(locate, clear)
                        })
                    },
                )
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

    fn field_disabled(
        &self,
        spec: zipzi_editor_core::PropertySpec,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.disabled || spec.readonly || window.has_active_dialog(cx)
    }

    fn number_options(&self, id: PropertyKey, disabled: bool) -> SlideNumberOptions {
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
            disabled,
        }
    }

    pub(in super::super) fn render_field(
        &mut self,
        id: PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_field_layout(id, FieldLayout::Row, window, cx)
    }
    pub(in super::super) fn render_inline_field(
        &mut self,
        id: PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_field_layout(id, FieldLayout::Inline, window, cx)
    }
    pub(in super::super) fn render_field_control(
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
        let Some(mut field) = self.form.fields.get(&id).cloned() else {
            return div().into_any_element();
        };
        let spec = self.field_spec(id);
        let epoch = self.epoch;
        let unavailable = spec.binding.keyframed
            && self
                .target
                .as_ref()
                .is_some_and(|target| !target.scope.shape_editable());
        let disabled = unavailable || self.field_disabled(spec.binding, window, cx);
        let body = if unavailable {
            use zipzi_editor_core::PropertyScope;
            let reason = match self.target.as_ref().map(|target| &target.scope) {
                Some(PropertyScope::UnavailableGlueBlendShape { reason }) => reason.clone(),
                Some(PropertyScope::BlendShapeBaseRequired) => {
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
            let mut options = self.number_options(id, disabled);
            if id == zipzi_editor_core::property::constraint::POSITION.key
                && let Some(owner) = self.owner.upgrade()
                && let Some(drag) = &owner.read(cx).authoring.path_position
                && let Some(target) = &self.target
                && let Some(value) = drag.value_for(&target.object)
            {
                options.value = f64::from(value);
                field.raw = value.to_string();
                field.parsed = Ok(PropertyValue::Float(value));
            }
            let duration_preview = if id == zipzi_editor_core::property::motion::DURATION.key
                && !field.touched
                && self.preview.is_none()
                && let Some(target) = &self.target
                && let Some(owner) = self.owner.upgrade()
                && let Some(value) = owner
                    .read(cx)
                    .editor
                    .document()
                    .and_then(|document| document.motion_duration(&target.object.id))
                && field.parsed.as_ref().ok() != Some(&PropertyValue::Float(value))
            {
                Some(value.to_string().into())
            } else {
                None
            };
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
                        number.configure(t!(spec.label).into_owned(), options, cx);
                        number.set_preview_text(duration_preview, cx);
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
        let motion_field = self.target.as_ref().and_then(|target| {
            let owner = self.owner.upgrade()?;
            let state = owner.read(cx);
            let editor = &state.editor;
            let channel = target.motion_key_channel(editor, id)?;
            let mark = KeyframeMark::from(editor.selection_motion_key_at_head(&channel));
            let reason = editor
                .toggle_selection_motion_key(&channel)
                .err()
                .map(|error| error.to_string());
            let blocked = state.modal || editor.is_busy() || editor.exiting();
            Some((target.clone(), channel, mark, blocked, reason))
        });
        let key_button = motion_field.map(|(target, channel, mark, blocked, reason)| {
            mark.button(
                SharedString::from(format!("motion-key-{}", id.identity())),
                blocked || window.has_active_dialog(cx),
                reason.as_deref(),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                if this.target_allowed(epoch, window, cx)
                    && let Some(owner) = this.owner.upgrade()
                {
                    owner.update(cx, |view, cx| {
                        if properties::target(&view.editor).as_ref() != Some(&target) {
                            return;
                        }
                        let result = view
                            .editor
                            .toggle_selection_motion_key(&channel)
                            .and_then(|cmd| view.editor.execute_timeline(target.document, cmd));
                        view.complete_edit(result, cx);
                    });
                }
            }))
        });
        let label = t!(spec.label).into_owned();
        let label = match (id.object_kind(), id.index()) {
            (zipzi_editor_core::ObjectKind::RigConstraint, Some(i)) if id.name() == "offset" => {
                format!("{label} · {}", ["R", "X", "Y", "SX", "SY", "Shear Y"][i])
            }
            (zipzi_editor_core::ObjectKind::RigConstraint, Some(i)) => {
                format!("{} {} · {label}", t!("skeletal.mapping_row"), i + 1)
            }
            _ => label,
        };
        let row = match layout {
            FieldLayout::Row => {
                compact::property_row_with_label_action(label, body, key_button, cx)
            }
            FieldLayout::Inline => {
                compact::inline_property_row_with_label_action(label, body, key_button, cx)
            }
            FieldLayout::Cell => div().min_w_0().w_full().child(body),
        };
        row.id(SharedString::from(format!(
            "object-property-{}",
            id.identity()
        )))
        .test_support()
        .into_any_element()
    }
}
