//! Independently observed, virtualized parameter row views.
use super::track::parameter_pad_track;
use super::*;
use crate::ui::keyframe_mark::KeyframeMark;
use zipzi_core::function::PropertyKey as StateProperty;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum LinkedRole {
    Top,
    Bottom,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct LinkedPadState {
    pub(super) role: LinkedRole,
    pub(super) top_parameter: ParameterValue,
    pub(super) bottom_parameter: ParameterValue,
    pub(super) points: Arc<[zipzi_editor_core::ParameterGridPoint]>,
    pub(super) top_visual: ParameterVisual,
    pub(super) bottom_visual: ParameterVisual,
    pub(super) top_slider: Entity<SliderState>,
    pub(super) bottom_slider: Entity<SliderState>,
}

#[derive(PartialEq, Eq)]
pub(super) struct MotionRowState {
    pub(super) mark: KeyframeMark,
    pub(super) key_error: Option<String>,
    pub(super) value_disabled: bool,
}

// Each row owns its slider dependency so changing one thumb does not rebuild
// the other visible sliders (including their labels, tooltips and hover rings).
pub(super) struct ParameterRowView {
    pub(super) panel: WeakEntity<ParametersPanel>,
    pub(super) document_id: Option<DocumentId>,
    pub(super) parameter: ParameterValue,
    pub(super) applied: Option<f32>,
    pub(super) isolated: bool,
    pub(super) visual: ParameterVisual,
    pub(super) slider: Entity<SliderState>,
    pub(super) input: Entity<InputState>,
    pub(super) number_input: Entity<SlideNumberInput>,
    pub(super) disabled: bool,
    pub(super) motion: Option<MotionRowState>,
    pub(super) selected: bool,
    pub(super) cursor: bool,
    pub(super) depth: usize,
    pub(super) linked: Option<LinkedPadState>,
    pub(super) _observe: Subscription,
    pub(super) _partner_observe: Option<Subscription>,
    pub(super) sorting: Entity<SortState>,
}

impl Render for ParameterRowView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = crate::benchmark::parameter_overlay::ui_span("ui.parameter_row_render");
        let parameter = &self.parameter;
        let slider = &self.slider;
        let disabled = self.disabled
            || self.isolated
            || self.motion.as_ref().is_some_and(|m| m.value_disabled);
        let document_id = self.document_id;
        let value = match slider.read(cx).value() {
            SliderValue::Single(value) => value,
            _ => parameter.value,
        };
        self.number_input.update(cx, |input, cx| {
            input.configure(
                parameter.name.clone(),
                slide_number_options(parameter, value, disabled),
                cx,
            );
        });
        let theme = cx.theme();
        let parameter_id = parameter.id.clone();
        let focus_parameter_id = parameter_id.clone();
        let focus_panel = self.panel.clone();
        let mut tooltip = format!(
            "{} · {} {} · {} {}\n{} – {}\n{}",
            parameter.name,
            t!("editor.direct_bindings"),
            self.visual.direct_count,
            t!("editor.indirect_influences"),
            self.visual.indirect_count,
            parameter.minimum,
            parameter.maximum,
            t!("timeline.open_axis")
        );
        if self.visual.directly_related {
            tooltip.push_str(&format!("\n{}", t!("parameter.direct_selection")));
        }
        if self.visual.indirect_source.is_some() {
            tooltip.push_str(&format!("\n{}", t!("parameter.indirect_selection")));
        }
        if self.visual.directly_related
            && self.visual.function_sources.is_empty()
            && !self.visual.keys.iter().any(|k| k.selected)
        {
            tooltip.push_str(&format!("\n{}", t!("parameter.direct_no_samples")));
        }
        if let Some(result) = self.applied {
            tooltip.push_str(&format!(
                "\n{}   {} → {}",
                t!("timeline.control_applied"),
                format!("{:.*}", parameter.decimal_places, value),
                format!("{:.*}", parameter.decimal_places, result)
            ));
        }
        div()
            .id(SharedString::from(format!("parameter-row-{parameter_id}")))
            .test_support()
            .aria_selected(self.selected)
            .map(|element| {
                sorting::drop_target(
                    element,
                    &self.sorting,
                    SortItem::Parameter(parameter_id.clone()),
                    None,
                    cx,
                )
            })
            .capture_action(
                cx.listener(|this, action: &crate::actions::RunCommand, window, cx| {
                    use zipzi_editor_core::CommandId;
                    if this.input.read(cx).focus_handle(cx).is_focused(window)
                        && matches!(
                            action.id,
                            CommandId::CommitProperty | CommandId::CancelProperty
                        )
                    {
                        if let Some(id) = this.document_id {
                            let _ = this.panel.update(cx, |panel, cx| {
                                if action.id == CommandId::CancelProperty {
                                    panel.cancel_input(id, &this.parameter.id, window, cx);
                                } else {
                                    panel.commit_input(id, &this.parameter.id, window, cx);
                                }
                            });
                        }
                        cx.stop_propagation();
                    }
                }),
            )
            .capture_action(
                cx.listener(|this, _: &gpui_kit::base::input::Escape, window, cx| {
                    if this.input.read(cx).focus_handle(cx).is_focused(window) {
                        if let Some(id) = this.document_id {
                            let _ = this.panel.update(cx, |panel, cx| {
                                panel.cancel_input(id, &this.parameter.id, window, cx)
                            });
                        }
                        cx.stop_propagation();
                    }
                }),
            )
            .map(|element| row::style(element, cx))
            .bg(if self.selected {
                theme.primary.opacity(0.15)
            } else {
                gpui::transparent_black()
            })
            .border_1()
            .border_color(if self.cursor {
                theme.primary
            } else {
                gpui::transparent_black()
            })
            .child(
                row::name(self.depth)
                    .id(SharedString::from(format!("parameter-name-{parameter_id}")))
                    .when_some(document_id, |element, document| {
                        sorting::drag_source(
                            element,
                            &self.sorting,
                            document,
                            SortItem::Parameter(parameter_id.clone()),
                            parameter.name.clone(),
                            !disabled && self.motion.is_none(),
                        )
                    })
                    .test_support()
                    .aria_label(tooltip.clone())
                    .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                    .on_click(move |event, window, cx| {
                        if event.click_count() == 2
                            && let Some(id) = document_id
                        {
                            let owner = focus_panel.upgrade().map(|p| p.read(cx).owner.clone());
                            if let Some(owner) = owner {
                                let _ = owner.update(cx, |owner, cx| {
                                    owner.show_parameter_axis(id, &focus_parameter_id, window, cx)
                                });
                            }
                            return;
                        }
                        let _ = focus_panel.update(cx, |panel, cx| {
                            if let Some(id) = document_id {
                                panel.focus_parameter(id, &focus_parameter_id, window, cx);
                            }
                        });
                    })
                    .text_color(if self.visual.directly_related {
                        theme.primary
                    } else {
                        theme.foreground
                    })
                    .flex()
                    .items_center()
                    .gap(crate::ui::compact::rem(4.))
                    .h_full()
                    .child(
                        div()
                            .min_w_0()
                            .text_ellipsis()
                            .child(parameter.name.clone()),
                    )
                    .when_some(self.applied, |name, result| {
                        name.child(
                            div()
                                .id(SharedString::from(format!(
                                    "parameter-applied-{parameter_id}"
                                )))
                                .test_support()
                                .flex_shrink_0()
                                .text_color(theme.primary)
                                .child(format!("→ {:.*}", parameter.decimal_places, result)),
                        )
                    })
                    .when(self.visual.repeat, |name| {
                        name.child(
                            div()
                                .flex_shrink_0()
                                .text_color(theme.muted_foreground)
                                .child("↻"),
                        )
                    })
                    .when(self.visual.indirect_source.is_some(), |name| {
                        name.child(
                            crate::ui::compact::header_button(
                                Button::new(SharedString::from(format!(
                                    "parameter-indirect-{parameter_id}"
                                )))
                                .icon(IconName::Link)
                                .accessibility_label(t!("parameter.select_nearest_influence"))
                                .tooltip(format!(
                                    "{}\n{}",
                                    t!("parameter.indirect_selection"),
                                    t!("parameter.select_nearest_influence"),
                                ))
                                .disabled(disabled)
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if let Some(document) = this.document_id {
                                            let _ = this.panel.update(cx, |panel, cx| {
                                                panel.select_nearest_direct_influence(
                                                    document,
                                                    &this.parameter.id,
                                                    window,
                                                    cx,
                                                );
                                            });
                                        }
                                    },
                                )),
                            )
                            .ghost()
                            .text_color(theme.primary),
                        )
                    }),
            )
            .when_some(self.motion.as_ref(), |e, motion| {
                e.child(
                    motion
                        .mark
                        .button(
                            SharedString::from(format!("parameter-motion-key-{parameter_id}")),
                            self.disabled,
                            motion.key_error.as_deref(),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            if this.disabled || window.has_active_dialog(cx) {
                                return;
                            }
                            if let Some(doc) = this.document_id {
                                let _ = this.panel.update(cx, |panel, cx| {
                                    let _ = panel.owner.update(cx, |owner, cx| {
                                        if owner.modal {
                                            return;
                                        }
                                        let channel =
                                            zipzi_editor_core::TimelineChannelId::Property(
                                                StateProperty::Parameter {
                                                    parameter: this.parameter.id.clone(),
                                                },
                                            );
                                        let result = owner
                                            .editor
                                            .toggle_motion_key(&channel, None)
                                            .and_then(|cmd| {
                                                owner.editor.select_animation_parameter(
                                                    doc,
                                                    this.parameter.id.clone(),
                                                )?;
                                                owner.editor.execute_timeline(doc, cmd)
                                            });
                                        owner.complete_edit(result, cx);
                                    });
                                });
                            }
                        })),
                )
            })
            .child(row::track().child(if let Some(linked) = &self.linked {
                let top_value = match linked.top_slider.read(cx).value() {
                    SliderValue::Single(value) => value,
                    _ => linked.top_parameter.value,
                };
                let bottom_value = match linked.bottom_slider.read(cx).value() {
                    SliderValue::Single(value) => value,
                    _ => linked.bottom_parameter.value,
                };
                parameter_pad_track(
                    slider,
                    linked,
                    top_value,
                    bottom_value,
                    disabled,
                    theme,
                    self.panel.clone(),
                    document_id,
                )
            } else {
                parameter_track(
                    slider,
                    parameter,
                    &self.visual,
                    value,
                    self.motion.is_some(),
                    disabled,
                    theme,
                    self.panel.clone(),
                    document_id,
                )
            }))
            .child(
                row::value()
                    .id(SharedString::from(format!(
                        "parameter-value-{parameter_id}"
                    )))
                    .test_support()
                    .aria_label(parameter.name.clone())
                    .child(self.number_input.clone()),
            )
            .map(|element| {
                management::row_menu(
                    element,
                    self.panel.clone(),
                    document_id,
                    vec![
                        ParameterAction::CreateAt {
                            kind: zipzi_editor_core::ObjectKind::Parameter,
                            selection: vec![zipzi_editor_core::ObjectRef::new(
                                zipzi_editor_core::ObjectKind::Parameter,
                                &parameter_id,
                            )],
                        },
                        ParameterAction::CreateAt {
                            kind: zipzi_editor_core::ObjectKind::ParameterGroup,
                            selection: vec![zipzi_editor_core::ObjectRef::new(
                                zipzi_editor_core::ObjectKind::Parameter,
                                &parameter_id,
                            )],
                        },
                        ParameterAction::Edit(parameter_id.clone()),
                        ParameterAction::Delete(parameter_id),
                    ],
                )
            })
    }
}
