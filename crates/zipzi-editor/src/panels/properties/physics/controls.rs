use super::*;
use crate::{
    properties::Choice,
    ui::slide_number_input::{
        SlideNumberChange, SlideNumberGesture, SlideNumberInput, SlideNumberOptions,
    },
};
use gpui_kit::component::{
    IndexPath,
    select::{Select, SelectEvent},
};

pub(super) struct NumberControl {
    input: Entity<InputState>,
    number: Entity<SlideNumberInput>,
    _events: Vec<Subscription>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum SelectField {
    Reuse,
    SharedRig,
}
pub(super) struct SelectControl {
    state: Entity<SelectState<SearchableVec<Choice>>>,
    choices: Vec<Choice>,
    _event: Subscription,
}

impl PhysicsInspectorView {
    pub(super) fn render_field_control(
        &self,
        field: zipzi_editor_core::PropertyKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.parent
            .update(cx, |panel, cx| {
                panel.render_field_control(field, window, cx)
            })
            .unwrap_or_else(|_| Empty.into_any_element())
    }

    pub(super) fn physics_number(
        &mut self,
        field: NumberField,
        label: String,
        rig: &PhysicsSetting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let control = self.physics_number_control(field, rig, window, cx);
        compact::inline_property_row(label, control, cx).into_any_element()
    }

    pub(super) fn physics_number_control(
        &mut self,
        field: NumberField,
        rig: &PhysicsSetting,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(SharedString::from(format!("physics-number-{field:?}")))
            .test_support()
            .min_w_0()
            .w_full()
            .child(self.render_field_control(field.spec(rig).key, window, cx))
            .into_any_element()
    }

    pub(super) fn physics_manual_input(
        &mut self,
        parameter: &zipzi_editor_core::ParameterValue,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = parameter.value;
        let label = t!("physics.test_input").into_owned();
        let id = &parameter.id;
        let decimal = |value: f32| value.to_string().parse::<f64>().unwrap_or(value as f64);
        let options = SlideNumberOptions {
            value: decimal(value),
            min: decimal(parameter.minimum.min(value)),
            max: decimal(parameter.maximum.max(value)),
            step: 0.1,
            drag_distance: Some(400.),
            disabled: !self.physics_preview_allowed(self.physics.epoch, window, cx),
        };
        if !self.physics.numbers.contains_key(id) {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(value.to_string()));
            let number = cx
                .new(|cx| SlideNumberInput::new(input.clone(), label.clone(), options, window, cx));
            let epoch = self.physics.epoch;
            let key = id.clone();
            let text = cx.subscribe_in(
                &input,
                window,
                move |this, source, event: &InputEvent, window, cx| {
                    if !this.physics_preview_allowed(epoch, window, cx) {
                        return;
                    }
                    let change = matches!(event, InputEvent::Change)
                        && source.read(cx).focus_handle(cx).is_focused(window);
                    let finish = matches!(event, InputEvent::PressEnter { .. } | InputEvent::Blur);
                    if !(change || finish)
                        || this
                            .physics
                            .numbers
                            .get(&key)
                            .is_some_and(|c| c.number.read(cx).is_sliding())
                    {
                        return;
                    }
                    let raw = source.read(cx).value().to_string();
                    match raw.trim().parse::<f32>() {
                        Ok(value) if value.is_finite() => {
                            this.set_manual_physics_input(&key, value, cx);
                        }
                        _ => {
                            this.physics_cancel(cx);
                            this.physics.error = Some(t!("physics.invalid_number").into_owned());
                            cx.notify();
                        }
                    }
                },
            );
            let gesture = cx.subscribe_in(
                &number,
                window,
                move |this, _, event: &SlideNumberGesture, window, cx| {
                    if !this.physics_preview_allowed(epoch, window, cx) {
                        this.physics_cancel(cx);
                        return;
                    }
                    match event {
                        SlideNumberGesture::Cancel => {
                            this.physics_cancel(cx);
                            window.focus(&this.focus, cx);
                        }
                        SlideNumberGesture::End => window.focus(&this.focus, cx),
                        SlideNumberGesture::Begin => {}
                    }
                },
            );
            let key = id.clone();
            let change = cx.subscribe_in(
                &number,
                window,
                move |this, _, event: &SlideNumberChange, window, cx| {
                    if this.physics_preview_allowed(epoch, window, cx) {
                        this.set_manual_physics_input(&key, event.0 as f32, cx);
                    }
                },
            );
            self.physics.numbers.insert(
                id.clone(),
                NumberControl {
                    input,
                    number,
                    _events: vec![text, gesture, change],
                },
            );
        }
        let control = &self.physics.numbers[id];
        control.number.update(cx, |number, cx| {
            number.configure(label.clone(), options, cx)
        });
        if !control.input.read(cx).focus_handle(cx).is_focused(window)
            && !control.number.read(cx).is_sliding()
        {
            let text = value.to_string();
            if control.input.read(cx).value().as_ref() != text {
                control
                    .input
                    .update(cx, |input, cx| input.set_value(text, window, cx));
            }
        }
        let id = format!("physics-number-Manual({id:?})");
        div()
            .id(SharedString::from(id))
            .test_support()
            .min_w_0()
            .w_full()
            .child(control.number.clone())
            .into_any_element()
    }
    fn set_manual_physics_input(&mut self, id: &str, value: f32, cx: &mut Context<Self>) {
        let Some(context) = self.physics.context else {
            return;
        };
        let result = self.owner.update(cx, |owner, cx| {
            owner
                .editor
                .set_physics_input(context.document, id, value)?;
            owner.request_preview();
            owner.sync_animation_clock(cx);
            anyhow::Ok(())
        });
        self.physics.error = result.ok().and_then(Result::err).map(|e| e.to_string());
        cx.notify();
    }
    pub(super) fn physics_select(
        &mut self,
        key: SelectField,
        choices: Vec<(String, String)>,
        value: String,
        label: String,
        disabled: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut choices = choices
            .into_iter()
            .map(|(value, label)| Choice {
                value,
                label: label.into(),
            })
            .collect::<Vec<_>>();
        if !choices.iter().any(|c| c.value == value) {
            choices.push(Choice {
                value: value.clone(),
                label: "—".into(),
            });
        }
        if !self.physics.selects.contains_key(&key) {
            let selected = choices
                .iter()
                .position(|c| c.value == value)
                .map(IndexPath::new);
            let state = cx.new(|cx| {
                SelectState::new(SearchableVec::new(choices.clone()), selected, window, cx)
                    .searchable(true)
            });
            let epoch = self.physics.epoch;
            let event = cx.subscribe_in(
                &state,
                window,
                move |this, source, event: &SelectEvent<SearchableVec<Choice>>, window, cx| {
                    if !this.physics_allowed(epoch, window, cx)
                        || this
                            .physics
                            .selects
                            .get(&key)
                            .is_none_or(|c| &c.state != source)
                    {
                        return;
                    }
                    if let SelectEvent::Confirm(Some(value)) = event {
                        this.physics_select_change(key, value.clone(), cx);
                    }
                },
            );
            self.physics.selects.insert(
                key,
                SelectControl {
                    state,
                    choices: choices.clone(),
                    _event: event,
                },
            );
        }
        let control = self.physics.selects.get_mut(&key).unwrap();
        if control.choices != choices {
            control.state.update(cx, |state, cx| {
                state.set_items(SearchableVec::new(choices.clone()), window, cx)
            });
            control.choices = choices;
        }
        if control.state.read(cx).selected_value() != Some(&value) {
            control
                .state
                .update(cx, |state, cx| state.set_selected_value(&value, window, cx));
        }
        let control = div()
            .id(SharedString::from(format!("physics-select-{key:?}")))
            .test_support()
            .min_w_0()
            .w_full()
            .child(
                compact::select(Select::new(&control.state))
                    .w_full()
                    .h(compact::rem(compact::NUMBER_CONTROL))
                    .menu_width(compact::rem(260.))
                    .accessibility_label(label.clone())
                    .disabled(disabled),
            )
            .into_any_element();
        div()
            .flex()
            .flex_col()
            .min_w_0()
            .gap(compact::rem(2.))
            .child(
                div()
                    .id(match key {
                        SelectField::Reuse => "physics-reuse-label",
                        SelectField::SharedRig => "physics-share-label",
                    })
                    .test_support()
                    .text_color(cx.theme().muted_foreground)
                    .child(label),
            )
            .child(control)
            .into_any_element()
    }
    fn physics_select_change(&mut self, key: SelectField, value: String, cx: &mut Context<Self>) {
        if key == SelectField::SharedRig {
            if !value.is_empty() {
                self.change_physics_sharing(Some(value), cx);
            }
            return;
        }
        self.physics_cancel(cx);
        let source = self.physics_asset(cx).and_then(|asset| {
            asset
                .data
                .settings
                .iter()
                .flat_map(|g| &g.vertices)
                .find(|node| node.id == value)
                .cloned()
        });
        let (Some(source), Some(target)) = (source, self.target(cx)) else {
            return;
        };
        let Some(node_id) = self.physics_asset(cx).and_then(|a| {
            a.data
                .settings
                .iter()
                .find(|g| g.id == self.physics.group)
                .and_then(|g| g.vertices.get(self.physics.node))
                .map(|v| v.id.clone())
        }) else {
            return;
        };
        let result = self
            .owner
            .update(cx, |owner, cx| {
                let result = (|| {
                    use zipzi_editor_core::property::physics as schema;
                    use zipzi_editor_core::{PropertyPatch, PropertyValue};
                    let current = target.values(&owner.editor)?;
                    let changes: zipzi_editor_core::PropertyValues = [
                        (schema::RADIUS, source.radius),
                        (schema::MOBILITY, source.mobility),
                        (schema::DELAY, source.delay),
                        (schema::ACCELERATION, source.acceleration),
                    ]
                    .into_iter()
                    .map(|(spec, value)| {
                        (spec.key.for_entity(&node_id), PropertyValue::Float(value))
                    })
                    .collect();
                    let expected = changes
                        .keys()
                        .map(|key| {
                            current
                                .get(key)
                                .cloned()
                                .map(|value| (*key, value))
                                .ok_or_else(|| anyhow::anyhow!("Physics segment changed"))
                        })
                        .collect::<anyhow::Result<_>>()?;
                    target.commit(
                        &mut owner.editor,
                        PropertyPatch {
                            scope: target.scope.clone(),
                            expected,
                            changes,
                        },
                    )
                })();
                owner.presentation.animation_anchor = None;
                owner.redraw(cx);
                result
            })
            .unwrap_or_else(|error| Err(error.into()));
        self.physics.error = result.err().map(|error| error.to_string());
        cx.notify();
    }
    pub(super) fn physics_channel_actions(
        &self,
        output: bool,
        manual: bool,
        disabled: bool,
        preview_disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        use zipzi_editor_core::{ObjectKind, ObjectRef, PhysicsChannelAction as A};
        let index = if output {
            self.physics.output
        } else {
            self.physics.input
        };
        let owner = self.owner.upgrade();
        let doc = owner.as_ref().and_then(|o| o.read(cx).editor.document());
        let physics_asset = doc.and_then(|d| d.physics_definition());
        let rig = physics_asset
            .as_ref()
            .and_then(|a| a.data.settings.iter().find(|g| g.id == self.physics.group));
        let selected = rig.and_then(|g| {
            if output {
                g.outputs
                    .get(index)
                    .map(|v| ObjectRef::new(ObjectKind::PhysicsOutput, &v.id))
            } else {
                g.inputs
                    .get(index)
                    .map(|v| ObjectRef::new(ObjectKind::PhysicsInput, &v.id))
            }
        });
        let len = rig.map_or(0, |g| {
            if output {
                g.outputs.len()
            } else {
                g.inputs.len()
            }
        });
        let context = owner
            .as_ref()
            .and_then(|o| crate::authoring::AuthoringContext::capture(&o.read(cx).editor));
        let epoch = self.physics.epoch;
        let mut row = div().flex().items_center().gap(compact::rem(2.));
        for (action, icon, label) in [
            (0, IconName::Plus, "physics.add_channel"),
            (1, IconName::Trash, "physics.delete_channel"),
            (2, IconName::ArrowUp, "physics.up"),
            (3, IconName::ArrowDown, "physics.down"),
        ] {
            let operation = match action {
                0 => Some(if output {
                    A::CreateOutput
                } else {
                    A::CreateInput
                }),
                1 => selected.clone().map(A::Delete),
                _ => selected.clone().map(|object| A::Step {
                    object,
                    down: action == 3,
                }),
            };
            let availability = if let Some(A::Delete(object)) = &operation {
                doc.and_then(|d| {
                    crate::authoring::ActionAvailability::for_object(
                        d,
                        object,
                        zipzi_editor_core::AuthoringAction::Delete,
                    )
                })
            } else {
                doc.and_then(|d| {
                    operation
                        .as_ref()
                        .and_then(|a| d.physics_channel_capability(&self.physics.group, a).ok())
                })
                .and_then(|c| crate::authoring::ActionAvailability::from_core(&c))
            };
            let off = availability.as_ref().is_none_or(|c| !c.enabled);
            let tooltip = availability
                .and_then(|c| c.reason)
                .unwrap_or_else(|| t!(label).into());
            row = row.child(
                compact::header_button(Button::new(SharedString::from(format!(
                    "physics-channel-{output}-{action}"
                ))))
                .ghost()
                .icon(icon)
                .tooltip(tooltip)
                .accessibility_label(t!(label))
                .disabled((disabled && action != 1) || off)
                .on_click(cx.listener(move |this, _, window, cx| {
                    if !this.physics_allowed(epoch, window, cx) {
                        return;
                    }
                    let Some(operation) = &operation else {
                        return;
                    };
                    if let (A::Delete(object), Some(context)) = (operation, context) {
                        let owner = this.owner.clone();
                        let object = object.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = owner.update(cx, |view, cx| {
                                view.run_object_deletion(context, &[object], window, cx)
                            });
                        });
                        return;
                    }
                    let result = this.owner.upgrade().and_then(|o| {
                        let editor = &o.read(cx).editor;
                        (crate::authoring::AuthoringContext::capture(editor) == context).then(
                            || {
                                editor
                                    .document()
                                    .unwrap()
                                    .physics_channel_edit(&this.physics.group, operation)
                            },
                        )
                    });
                    let intent = match result {
                        Some(Ok(Some(intent))) => intent,
                        Some(Err(error)) => {
                            this.physics.error = Some(crate::authoring::authoring_error(&error));
                            cx.notify();
                            return;
                        }
                        _ => return,
                    };
                    if !this.physics_apply(intent, cx) {
                        return;
                    }
                    let next = match action {
                        0 => len,
                        1 | 2 => index.saturating_sub(1),
                        _ => index + 1,
                    };
                    if output {
                        this.physics.output = next;
                    } else {
                        this.physics.input = next;
                    }
                    this.physics_remember_selection(cx);
                    let selected = if output {
                        this.physics.output_id.clone()
                    } else {
                        this.physics.input_id.clone()
                    };
                    if let Some(id) = selected {
                        this.physics_inspect_child(
                            zipzi_editor_core::ObjectRef::new(
                                if output {
                                    zipzi_editor_core::ObjectKind::PhysicsOutput
                                } else {
                                    zipzi_editor_core::ObjectKind::PhysicsInput
                                },
                                id,
                            ),
                            cx,
                        );
                    } else {
                        this.physics_inspect_child(
                            ObjectRef::new(ObjectKind::PhysicsGroup, &this.physics.group),
                            cx,
                        );
                    }
                    cx.notify();
                })),
            );
        }
        if !output && manual {
            row = row.child(
                compact::header_button(
                    Button::new("physics-reset-inputs").label(t!("physics.reset_inputs")),
                )
                .disabled(preview_disabled)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.physics_session(window, cx, |editor, id| editor.reset_physics_inputs(id))
                })),
            );
        }
        row.into_any_element()
    }
    pub(super) fn physics_particle_actions(
        &self,
        rig: &PhysicsSetting,
        disabled: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let epoch = self.physics.epoch;
        let node = self.physics.node;
        let len = rig.vertices.len();
        let object = rig.vertices.get(node).map(|n| {
            zipzi_editor_core::ObjectRef::new(zipzi_editor_core::ObjectKind::PhysicsNode, &n.id)
        });
        let availability = self.owner.upgrade().and_then(|o| {
            object.as_ref().and_then(|object| {
                crate::authoring::ActionAvailability::for_object(
                    o.read(cx).editor.document()?,
                    object,
                    zipzi_editor_core::AuthoringAction::Delete,
                )
            })
        });
        let supported = availability.is_some();
        let unavailable = availability.as_ref().is_none_or(|c| !c.enabled);
        let reason = availability
            .and_then(|c| c.reason)
            .unwrap_or_else(|| t!("physics.delete_segment").into());
        let context = self
            .owner
            .upgrade()
            .and_then(|o| crate::authoring::AuthoringContext::capture(&o.read(cx).editor));
        let mut topology = div().flex().w_full().justify_end().gap(compact::rem(2.));
        if let Some(object) = &object {
            for (suffix, icon, label, action) in [
                (
                    "copy",
                    IconName::Copy,
                    "authoring.copy_chain_node",
                    zipzi_editor_core::BusinessAction::Copy(object.clone()),
                ),
                (
                    "earlier",
                    IconName::ArrowUp,
                    "authoring.chain_earlier",
                    zipzi_editor_core::BusinessAction::Step(object.clone(), false),
                ),
                (
                    "later",
                    IconName::ArrowDown,
                    "authoring.chain_later",
                    zipzi_editor_core::BusinessAction::Step(object.clone(), true),
                ),
            ] {
                let available = self.owner.upgrade().and_then(|o| {
                    crate::authoring::business::availability(&o.read(cx).editor, &action)
                });
                let Some(available) = available else { continue };
                let hint = available.reason.unwrap_or_else(|| t!(label).into());
                let owner = self.owner.clone();
                topology = topology.child(
                    compact::header_button(
                        Button::new(SharedString::from(format!("physics-node-{suffix}")))
                            .icon(icon)
                            .ghost()
                            .tooltip(hint)
                            .accessibility_label(t!(label)),
                    )
                    .disabled(disabled || !available.enabled)
                    .on_click(move |_, window, cx| {
                        if let Some(context) = context {
                            let owner = owner.clone();
                            let action = action.clone();
                            window.defer(cx, move |window, cx| {
                                let _ = owner.update(cx, |v, cx| {
                                    v.run_business_action(context, action, window, cx)
                                });
                            });
                        }
                    }),
                );
            }
        }
        div()
            .flex()
            .flex_wrap()
            .gap(compact::rem(2.))
            .items_center()
            .child(
                self.physics_note(format!("{} {}", t!("physics.segment"), node), cx)
                    .flex_1(),
            )
            .child(
                self.physics_button(
                    "physics-add-node",
                    IconName::Plus,
                    t!("physics.add_segment").into_owned(),
                    disabled,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.physics_allowed(epoch, window, cx) {
                        if let Some(asset) = this.physics_asset(cx) {
                            if let Some(g) = asset
                                .data
                                .settings
                                .iter()
                                .find(|g| g.id == this.physics.group)
                            {
                                let intent = this.owner.upgrade().and_then(|o| {
                                    let editor = &o.read(cx).editor;
                                    if crate::authoring::AuthoringContext::capture(editor)
                                        != context
                                    {
                                        return None;
                                    }
                                    editor.document()?.physics_append_node(&g.id).ok()
                                });
                                if let Some(intent) = intent
                                    && this.physics_apply(intent, cx)
                                {
                                    this.physics.node = len;
                                    this.physics_remember_selection(cx);
                                    if let Some(id) = this.physics.node_id.clone() {
                                        this.physics_inspect_child(
                                            zipzi_editor_core::ObjectRef::new(
                                                zipzi_editor_core::ObjectKind::PhysicsNode,
                                                id,
                                            ),
                                            cx,
                                        );
                                    }
                                }
                            }
                        }
                        cx.notify();
                    }
                })),
            )
            .child(topology)
            .when(supported, |row| {
                row.child(
                    self.physics_button(
                        "physics-delete-node",
                        IconName::Trash,
                        t!("physics.delete_segment").into_owned(),
                        unavailable,
                    )
                    .tooltip(reason)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.physics_allowed(epoch, window, cx) {
                            let current = this.owner.upgrade().is_some_and(|o| {
                                crate::authoring::AuthoringContext::capture(&o.read(cx).editor)
                                    == context
                            });
                            if current && let (Some(object), Some(context)) = (&object, context) {
                                let owner = this.owner.clone();
                                let object = object.clone();
                                window.defer(cx, move |window, cx| {
                                    let _ = owner.update(cx, |view, cx| {
                                        view.run_object_deletion(context, &[object], window, cx)
                                    });
                                });
                            }
                            cx.notify();
                        }
                    })),
                )
            })
            .into_any_element()
    }
}
