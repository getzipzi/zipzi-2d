//! Timeline layout, header and shared input attachment.
use super::*;
use gpui_kit::base::StyledExt as _;
use zipzi_core::function::PropertyKey as StateProperty;

fn fast_motion_key() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| {
        cfg!(target_os = "macos") && std::env::var("ZIPZI_FAST_KEY").as_deref() == Ok("1")
    })
}

// GPUI's paired-release optimization accepts a single static bare key.
// Remapped or multiple bindings still use the same selection writer.
fn paired_selection_key(cx: &App) -> Option<&'static str> {
    let command = zipzi_editor_core::CommandId::TimelineKeySelection;
    let &[default] = command.spec().keys else {
        return None;
    };
    let mut keys = cx
        .global::<crate::settings::Settings>()
        .bindings
        .iter()
        .filter(|b| b.command == command);
    (keys.next()?.key == default && keys.next().is_none()).then_some(default)
}

impl FunctionEditor {
    pub(crate) fn key_selection(
        &mut self,
        command: zipzi_editor_core::Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let zipzi_editor_core::CommandTarget::Timeline(target) = command.target else {
            return;
        };
        if command.id != zipzi_editor_core::CommandId::TimelineKeySelection
            || target.panel.is_none_or(|binding| binding.panel != self.id)
            || !self.focus.is_focused(window)
            || self.view.connections
            || self.axis_drag.is_some()
            || self.interaction.is_some()
            || !self.allowed(window, cx)
        {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        let host = owner.read(cx);
        if host.authoring_shortcut_blocked() || !host.editor.command_available(command) {
            return;
        }
        let local = self.numeric(cx);
        if local && host.editor.focused_function_curve().is_none() {
            if host.editor.edit_target() == zipzi_editor_core::EditTarget::Character {
                self.key_cell(window, cx);
            }
        } else if !self.key_selected_call(window, cx) && (local || self.editable(window, cx)) {
            let _ = self.owner.update(cx, |o, cx| {
                let Some(doc) = o.editor.active_id() else {
                    return;
                };
                let input = gpui_kit::frame_trace::current_input();
                gpui_kit::frame_trace::emit(input, "key_selection_begin", &[]);
                let result = o.editor.key_function_selection(doc);
                gpui_kit::frame_trace::emit(input, "key_selection_end", &[]);
                if fast_motion_key()
                    && result.is_ok()
                    && let Some(key) = paired_selection_key(cx)
                    && o.editor.edit_target() == zipzi_editor_core::EditTarget::Motion
                    && o.editor.timeline_edit().is_none()
                    && o.editor.animation().is_some_and(|a| {
                        !a.playing
                            && a.error.is_none()
                            && a.preview_mode == zipzi_editor_core::AnimationPreviewMode::Editing
                    })
                {
                    o.clear_edit_error(cx);
                    o.redraw_after_edit(input, true, cx);
                    window.pair_shortcut_release(&self.focus, key);
                    gpui_kit::frame_trace::emit(input, "key_commit_queued", &[]);
                } else {
                    o.complete_edit(result, cx);
                }
            });
        }
    }

    // Header controls are siblings of the content now. Both regions must use
    // the same edit guards, commit-on-click behavior and keyboard actions.
    fn interactive_frame<E: StatefulInteractiveElement>(
        &self,
        frame: E,
        cx: &mut Context<Self>,
    ) -> E {
        let pointer_target = self.target(cx);
        let release_target = pointer_target.clone();
        // Setup has navigation controls but no editable timeline target.
        let setup_context = |panel: &Self, cx: &App| {
            let owner = panel.owner.upgrade()?;
            let view = owner.read(cx);
            let editor = &view.editor;
            if view.modal || editor.edit_target() != zipzi_editor_core::EditTarget::Setup {
                return None;
            }
            Some((
                editor.timeline_binding(panel.id)?,
                editor.workspace_revision(),
                editor.editing_context_token()?,
            ))
        };
        let setup = pointer_target
            .is_none()
            .then(|| setup_context(self, cx))
            .flatten();
        frame
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if pointer_target.is_none() {
                    if setup.is_none() || setup_context(this, cx) != setup {
                        cx.stop_propagation();
                    }
                    return;
                }
                if this.target(cx) != pointer_target {
                    cx.stop_propagation();
                    return;
                }
                this.finish_number_outside(event.position, cx);
            }))
            .capture_any_mouse_up(cx.listener(move |this, _: &MouseUpEvent, _, cx| {
                let same = this
                    .target(cx)
                    .as_ref()
                    .zip(release_target.as_ref())
                    .is_some_and(|(a, b)| {
                        a.document == b.document
                            && a.binding == b.binding
                            && a.workspace == b.workspace
                            && a.clip == b.clip
                            && a.mode == b.mode
                    });
                if !same && (setup.is_none() || setup_context(this, cx) != setup) {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape"
                    && (this.dismiss_parameter_review(window, cx) || this.dismiss_add(window, cx))
                {
                    cx.stop_propagation();
                    return;
                }
                if event.keystroke.key == "escape" && this.axis_drag.is_some() {
                    this.cancel_axis_drag(window, cx);
                    cx.stop_propagation();
                } else if event.keystroke.key == "escape" && this.cancel_item_divider(cx) {
                    cx.stop_propagation();
                } else {
                    this.escape(event, window, cx);
                }
            }))
            .capture_action(
                cx.listener(|this, action: &crate::actions::RunCommand, window, cx| {
                    if !this.allowed(window, cx) {
                        cx.propagate();
                        return;
                    }
                    use zipzi_editor_core::CommandId::{CancelProperty, CommitProperty};
                    if action.id == CancelProperty
                        && (this.dismiss_parameter_review(window, cx)
                            || this.dismiss_add(window, cx))
                    {
                        cx.stop_propagation();
                        return;
                    }
                    if matches!(action.id, CommitProperty | CancelProperty)
                        && (this.finish_focused_sample(action.id == CommitProperty, window, cx)
                            || this.finish_focused_expression_input(
                                action.id == CommitProperty,
                                window,
                                cx,
                            ))
                    {
                        cx.stop_propagation();
                        return;
                    }
                    if let Some(command) = action.invocation {
                        if this
                            .owner
                            .upgrade()
                            .is_none_or(|owner| !owner.read(cx).editor.command_available(command))
                        {
                            cx.stop_propagation();
                            return;
                        }
                    }
                    match action.id {
                        zipzi_editor_core::CommandId::CancelProperty
                            if this.interaction.is_some() =>
                        {
                            this.cancel(window, cx);
                            window.focus(&this.focus, cx);
                            cx.stop_propagation();
                        }
                        zipzi_editor_core::CommandId::CommitProperty
                            if this.number_edit().is_some() =>
                        {
                            this.finish_number(cx);
                            window.focus(&this.focus, cx);
                            cx.stop_propagation();
                        }
                        _ => cx.propagate(),
                    }
                }),
            )
            .capture_action(cx.listener(
                |this, _: &gpui_kit::component::input::Escape, window, cx| {
                    if this.dismiss_parameter_review(window, cx) || this.dismiss_add(window, cx) {
                        cx.stop_propagation();
                    } else if this.allowed(window, cx) && this.interaction.is_some() {
                        this.cancel(window, cx);
                        window.focus(&this.focus, cx);
                        cx.stop_propagation();
                    } else {
                        cx.propagate();
                    }
                },
            ))
            .on_action(
                cx.listener(|this, action: &crate::actions::RunCommand, window, cx| {
                    if action.id.spec().scope == zipzi_editor_core::CommandScope::Timeline {
                        let command = action.invocation.or_else(|| {
                            this.target(cx).and_then(|target| {
                                this.owner.upgrade().map(|owner| {
                                    owner.read(cx).editor.command_for_timeline(
                                        action.id,
                                        target.binding,
                                        zipzi_editor_core::CommandSource::Direct,
                                    )
                                })
                            })
                        });
                        if let Some(command) = command {
                            this.user_invocation(command, window, cx);
                        }
                    } else {
                        cx.propagate();
                    }
                }),
            )
    }
}

impl crate::docking::header::PanelHeader for FunctionEditor {
    fn header_filtered(&self, cx: &App) -> bool {
        !self.search.read(cx).value().is_empty()
    }

    fn header_min_width(&self) -> Pixels {
        px(184.)
    }

    fn header_resized(&mut self, width: Pixels, cx: &mut Context<Self>) {
        let compact = width < compact::scaled(COMPACT_WIDTH, cx);
        let tiny = width < crate::ui::compact::scaled(360., cx);
        if self.header_compact != compact || self.header_tiny != tiny {
            self.header_tiny = tiny;
            self.header_compact = compact;
            cx.notify();
        }
    }

    fn render_header(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let tabs = self.function_tabs(cx);
        self.interactive_frame(
            div()
                .id("function-navigation")
                .size_full()
                .min_w_0()
                .text_xs()
                .track_focus(&self.focus)
                .key_context("ZipziTimeline")
                .flex()
                .items_center()
                .when(!self.header_compact, |bar| {
                    bar.child(
                        div()
                            .flex_shrink_0()
                            .pr_2()
                            .font_semibold()
                            .child(t!("timeline.workbench")),
                    )
                })
                .child(div().flex_1().min_w_0().h_full().child(tabs)),
            cx,
        )
        .into_any_element()
    }
}

impl FunctionEditor {
    fn editing_tools(
        &mut self,
        add: Option<AnyElement>,
        primary: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let row = div()
            .id("timeline-header")
            .test_support()
            .flex()
            .items_center()
            .min_w_0()
            .flex_1()
            .h_full();
        if let Some(host) = self.owner.upgrade() {
            if self.numeric(cx) {
                let (modes, tools) = self.header_tools(None, add, window, cx);
                return Some(
                    row.gap(compact::rem(4.))
                        .child(modes)
                        .child(
                            div()
                                .id("function-primary-actions")
                                .flex()
                                .flex_1()
                                .min_w_0()
                                .items_center()
                                .overflow_x_scroll()
                                .children(primary),
                        )
                        .children(tools)
                        .into_any_element(),
                );
            }
            let editor = &host.read(cx).editor;
            if !matches!(
                editor.edit_target(),
                zipzi_editor_core::EditTarget::Motion | zipzi_editor_core::EditTarget::Result
            ) && !(editor.edit_target() == zipzi_editor_core::EditTarget::ChooseFunction
                && editor.animation().is_some_and(|a| a.expression.is_some()))
            {
                return None;
            }
        }
        Some(row.child(self.toolbar(add, window, cx)).into_any_element())
    }
}

impl Render for FunctionEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        static DEFER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if (fast_motion_key()
            || *DEFER
                .get_or_init(|| std::env::var("ZIPZI_DEFER_KEY_STYLING").as_deref() == Ok("1")))
            && let Some(key) = paired_selection_key(cx)
        {
            window.defer_shortcut_styling(&self.focus, key);
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        if self.viewport.get().size.height > px(0.) {
            self.body_height = self.viewport.get().size.height.as_f32();
        }
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        use zipzi_editor_core::EditTarget;
        let panel_entity = cx.weak_entity();
        let left_width = self.item_column_width();
        let panel = div()
            .id("function-editor")
            .test_support()
            .relative()
            .size_full()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .text_xs()
            .track_focus(&self.focus)
            .key_context("ZipziTimeline")
            .on_prepaint(move |bounds, window, cx| {
                let compact = bounds.size.width < compact::scaled(COMPACT_WIDTH, cx);
                if panel_entity
                    .upgrade()
                    .is_some_and(|panel| panel.read(cx).compact != compact)
                {
                    window.defer(cx, move |_, cx| {
                        let _ = panel_entity.update(cx, |panel, cx| {
                            if panel.compact != compact {
                                panel.compact = compact;
                                cx.notify();
                            }
                        });
                    });
                }
            });
        let mut panel = self.interactive_frame(panel, cx);
        panel = panel.child(self.input_region.marker());
        let weak = cx.weak_entity();
        let resizing_items = self.item_column_resizing();
        panel = panel.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    if resizing_items {
                        window.set_window_cursor_style(CursorStyle::ResizeColumn);
                    }
                    let pressing = weak.clone();
                    window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && event.button == MouseButton::Left
                            && !bounds.contains(&event.position)
                        {
                            let _ = pressing.update(cx, |this, cx| {
                                if this.allowed(window, cx) {
                                    this.finish_number_outside(event.position, cx);
                                }
                            });
                        }
                    });
                    let moving = weak.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && let Some(timeline) = moving.upgrade()
                            && (timeline.read(cx).has_pointer_capture()
                                || timeline.read(cx).axis_drag.is_some())
                        {
                            timeline.update(cx, |this, cx| {
                                #[cfg(test)]
                                {
                                    this.pointer_move_updates += 1;
                                }
                                if this.axis_drag.is_some() {
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        this.move_axis(event.position, window, cx);
                                    } else {
                                        this.cancel_axis_drag(window, cx);
                                    }
                                } else if matches!(
                                    this.interaction,
                                    Some(TimelineInteraction::Onion(_))
                                ) {
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        this.move_pin(event.position.x, false, cx);
                                    } else {
                                        this.cancel(window, cx);
                                    }
                                } else if !this.move_item_divider(event, window, cx) {
                                    this.move_pointer(event, window, cx);
                                }
                            });
                        }
                    });
                    let releasing = weak.clone();
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture
                            && matches!(event.button, MouseButton::Left | MouseButton::Middle)
                            && let Some(timeline) = releasing.upgrade()
                            && {
                                let timeline = timeline.read(cx);
                                timeline.has_pointer_capture()
                                    || timeline.interaction.is_some()
                                    || timeline.axis_drag.is_some()
                            }
                        {
                            timeline.update(cx, |this, cx| {
                                if this.axis_drag.is_some() && event.button == MouseButton::Left {
                                    this.move_axis(event.position, window, cx);
                                    this.axis_drag = None;
                                } else if matches!(
                                    this.interaction,
                                    Some(TimelineInteraction::Onion(_))
                                ) && event.button == MouseButton::Left
                                {
                                    this.move_pin(event.position.x, true, cx);
                                } else if !this.release_item_divider(event, window, cx) {
                                    this.release_pointer(event, window, cx);
                                }
                            });
                        }
                    });
                },
            )
            .absolute()
            .inset_0()
            .size_full(),
        );
        self.sync(window, cx);
        let toolbar = div()
            .bg(cx.theme().background)
            .border_b_1()
            .border_color(cx.theme().border)
            .flex()
            .items_center()
            .flex_shrink_0()
            .w_full()
            .h(compact::rem(compact::DOCK_HEADER))
            .px(compact::header_padding(cx));
        use zipzi_editor_core::FunctionChannels;
        if self
            .call_form
            .as_ref()
            .is_some_and(|form| !form.read(cx).valid(owner.read(cx)))
        {
            self.call_form = None
        }
        let outputs = if self.add_panel.is_none() {
            self.output_preview(cx)
        } else {
            None
        };
        if self.add_panel.as_ref().is_some_and(|panel| {
            panel.connections != self.view.connections || !panel.address.valid(owner.read(cx))
        }) {
            self.dismiss_add(window, cx);
        }
        let editor = &owner.read(cx).editor;
        if self.view.connections || editor.edit_target() != EditTarget::Character {
            self.parameter_review = None;
        }
        let Some(active) = editor.function_projection() else {
            self.parameter_review = None;
            self.view.connections = false;
            self.axis = None;
            self.visible_rows = Arc::from([]);
            self.effects = effects::Plot::default();
            let target = editor.edit_target();
            let controls = self.editing_tools(None, None, window, cx);
            return panel
                .children(self.source_bar(None, cx))
                .when_some(controls, |panel, controls| {
                    panel.child(toolbar.child(controls))
                })
                .child(self.start_view(target, cx))
                .into_any_element();
        };
        let markers = if active.view.connections {
            None
        } else {
            editor.onion_markers(&active)
        };
        self.view = active.view;
        self.axis = active.axis;
        let time = active.cursor;
        if self.view.connections {
            self.link_form = None;
            self.visible_rows = Arc::from([]);
            self.effects = effects::Plot::default();
            self.channel_height = 0.;
            let label = if matches!(&active.channels, FunctionChannels::Expression(_)) {
                t!("timeline.entries")
            } else if self.view.mode == TimelineDisplayMode::Curves {
                t!("timeline.curves")
            } else {
                t!("timeline.overview")
            };
            return panel
                .children(self.source_bar(None, cx))
                .child(
                    toolbar
                        .gap_2()
                        .child(
                            compact::header_button(Button::new("flow-back"))
                                .icon(IconName::ChevronLeft)
                                .label(label)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.call_form = None;
                                    this.output_form = None;
                                    this.change_view(|v| v.connections = false, cx)
                                })),
                        )
                        .child(self.flow_button(false, cx))
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .child(editor.current_function_name().unwrap_or_default()),
                        ),
                )
                .children(self.call_form.clone())
                .children(outputs)
                .child(self.connections(&active.channels, time, cx))
                .into_any_element();
        }
        let mut drivers = None;
        let mut channels = Channels::new(self, cx);
        let mut rows = Arc::from([]);
        let mut motion = None;
        let id = match active.channels {
            FunctionChannels::Expression(id) => {
                self.effects = effects::Plot::default();
                self.channel_height = 0.;
                return panel
                    .children(self.source_bar(None, cx))
                    .child(
                        toolbar
                            .gap_2()
                            .child(t!("timeline.entries").into_owned())
                            .child(self.flow_button(self.compact, cx))
                            .child(
                                div().w(compact::rem(180.)).child(
                                    crate::panels::toolbar::PanelToolbarSearch::new(&self.search)
                                        .id("timeline-search")
                                        .label(t!("timeline.search").into_owned()),
                                ),
                            ),
                    )
                    .when_some(self.error.clone(), |p, e| p.child(e))
                    .child(self.expression_table(editor, &id, cx))
                    .into_any_element();
            }
            FunctionChannels::Motion(p) => {
                rows = editor
                    .timeline_visible_rows()
                    .unwrap_or_else(|| Arc::from([]));
                let state = self.view.clone();

                let duration = editor
                    .document()
                    .and_then(|d| d.motion_duration(&p.clip_id))
                    .map_or(p.duration, f64::from);
                self.motion_channels(&mut channels, &p, &state, time, window, cx);
                motion = Some((p, duration));
                "motion-channels"
            }
            FunctionChannels::Character(view) => {
                let document = editor.active_id().unwrap();
                self.character_channels(&mut channels, document, &view, cx);
                if let Some(list) = self.parameter_drivers(document, &view, cx) {
                    let toggle = compact::header_button(compact::toggle(
                        Button::new("parameter-drivers"),
                        self.parameter_drivers_open,
                    ))
                    .icon(IconName::GitBranch)
                    .when(!self.header_compact, |b| {
                        b.label(t!("timeline.flow_driver"))
                    })
                    .tooltip(t!("timeline.flow_driver"))
                    .on_click(cx.listener(|this, _, w, cx| {
                        this.dismiss_add(w, cx);
                        this.parameter_drivers_open = !this.parameter_drivers_open;
                        cx.notify();
                    }));
                    channels.add = Some(
                        add::tool_group()
                            .children(channels.add.take())
                            .child(toggle)
                            .into_any_element(),
                    );
                    if self.parameter_drivers_open
                        && self
                            .output_form
                            .as_ref()
                            .is_none_or(|form| form.accepts_more_routes())
                        && self.link_form.is_none()
                        && self.call_form.is_none()
                        && self.parameter_review.is_none()
                    {
                        drivers = Some(list);
                    }
                }
                "parameter-timeline"
            }
            FunctionChannels::Definition(view) => {
                self.definition_channels(&mut channels, &view, cx);
                "definition-editor"
            }
        };
        if motion.is_none() {
            self.effects = effects::Plot::default();
        }
        self.visible_rows = rows.clone();
        self.channel_height = channels.height;
        let height = channels.height + rows.len() as f32 * self.row_height();
        let scroll = (self.view.scroll as f32).min((height - self.body_height).max(0.));
        let mut state = self.view.clone();
        state.scroll = (scroll - channels.height).max(0.) as f64;
        let visible = (channels.height - scroll).max(0.);
        let mut tools = channels.tools.into_iter();
        let primary = if self.header_compact {
            None
        } else {
            tools.next()
        };
        let onion_row = markers
            .as_ref()
            .map(|m| self.onion_row(m, left_width, time, cx));
        let toolbar = toolbar
            .gap(compact::rem(4.))
            .children(self.editing_tools(channels.add, primary, window, cx))
            .when(self.axis.is_some(), |row| {
                row.children(self.onion_buttons(markers.map(|m| m.axis), cx))
            });
        panel = panel
            .children(self.source_bar(channels.context, cx))
            .child(toolbar)
            .when(self.add_panel.is_none(), |panel| {
                panel.children(self.parameter_review_strip(cx))
            })
            .children(outputs)
            .children(drivers)
            .children(self.call_form.clone());
        if tools.len() > 0 {
            panel = panel.child(
                div()
                    .id("function-actions")
                    .gap(compact::rem(4.))
                    .px(compact::header_padding(cx))
                    .h(compact::rem(compact::DOCK_HEADER))
                    .test_support()
                    .flex()
                    .items_center()
                    .overflow_x_scroll()
                    .flex_shrink_0()
                    .w_full()
                    .children(tools),
            );
        }
        if let Some(error) = &self.error
            && motion.is_none()
        {
            panel = panel.child(
                div()
                    .text_xs()
                    .text_color(cx.theme().danger)
                    .child(error.clone()),
            );
        }
        let ruler = match &motion {
            Some((p, duration)) => div()
                .id("animation-seek")
                .test_support()
                .w_full()
                .child(self.time_ruler(p.clone(), &state, *duration, time, window, cx))
                .into_any_element(),
            None => self
                .axis
                .as_ref()
                .map(|axis| self.input_ruler(axis, time, cx))
                .unwrap_or_else(|| div().into_any_element()),
        };
        let column = self.item_column.bounds.clone();
        let header = div()
            .flex()
            .bg(cx.theme().foreground.opacity(0.025))
            .h(compact::scaled(RULER, cx) + px(1.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                div()
                    .relative()
                    .flex()
                    .items_center()
                    .px_1()
                    .w(left_width)
                    .max_w(relative(self.item_column_max_share()))
                    .flex_shrink_0()
                    .min_w_0()
                    .on_prepaint(move |bounds, _, _| column.set(bounds))
                    .children(self.preview_status(cx))
                    .child(
                        crate::panels::toolbar::PanelToolbarSearch::new(&self.search)
                            .id("timeline-search")
                            .label(t!("timeline.search").into_owned()),
                    )
                    .child(self.item_column_divider(cx)),
            )
            .child(div().min_w_0().flex_1().child(ruler));
        let viewport = self.viewport.clone();
        let mut body = div()
            .id(id)
            .test_support()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .on_prepaint(move |bounds, _, _| viewport.set(bounds))
            .overflow_hidden();
        if visible > 0. {
            let rows = div()
                .absolute()
                .top(px(-scroll))
                .w_full()
                .h(px(channels.height))
                .children(channels.rows);
            let block = div()
                .flex_shrink_0()
                .relative()
                .h(px(visible))
                .w_full()
                .overflow_hidden()
                .on_scroll(cx.listener(Self::wheel))
                .on_mouse_down(MouseButton::Middle, cx.listener(Self::start_pan));
            body = body.child(if let Some((projection, _)) = &motion {
                // All motion calls share the parent clock, including rows without a curve.
                let ruler = self.ruler.clone();
                let plot = move |mut bounds: Bounds<Pixels>, _: &mut Window, _: &mut App| {
                    let ruler = ruler.get();
                    bounds.origin.x = ruler.left();
                    bounds.size.width = ruler.size.width;
                    bounds
                };
                let range = state.time_range;
                let fps = projection.fps;
                let seconds = self.seconds;
                block
                    .child(
                        canvas(plot.clone(), move |_, bounds, w, cx| {
                            drawing::paint_grid(bounds, range, fps, seconds, w, cx);
                        })
                        .absolute()
                        .size_full(),
                    )
                    .child(rows)
                    .child(
                        canvas(plot, move |_, bounds, w, cx| {
                            drawing::paint_head(bounds, range, time, None, cx.theme().primary, w);
                        })
                        .absolute()
                        .size_full(),
                    )
            } else {
                block.child(rows)
            });
        }
        if let Some((projection, duration)) = motion {
            body = body.child(
                self.motion_tracks(owner, projection, state, rows, time, duration, window, cx),
            );
        } else if height == 0. {
            let editor = &owner.read(cx).editor;
            let hint = if !self.view.search.trim().is_empty() {
                t!("timeline.channel_none")
            } else if editor.edit_target() == EditTarget::Definition {
                t!("timeline.definition_empty")
            } else if editor.document().is_some() {
                t!("timeline.axis_start")
            } else {
                t!("timeline.axis_empty")
            };
            body = body.child(
                div()
                    .p_2()
                    .text_color(cx.theme().muted_foreground)
                    .child(hint),
            );
        }
        panel
            .child(header)
            .children(onion_row)
            .child(body)
            .into_any_element()
    }
}

impl FunctionEditor {
    fn motion_tracks(
        &mut self,
        owner: Entity<EditorView>,
        projection: Arc<TimelineProjection>,
        state: TimelineViewState,
        rows: Arc<[TimelineRow]>,
        time: f32,
        duration: f64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left_width = self.item_column_width();
        self.update_range(&projection, &state);
        if let Some(reveal) = &state.reveal_row
            && let Some(target) = &self.context
        {
            let index = rows.iter().position(|row| {
                &row.id == reveal
                    && match reveal {
                        TimelineRowId::Object(object) => {
                            owner.read(cx).editor.workspace_selection().contains(object)
                        }
                        _ => true,
                    }
            });
            let current = self.view.scroll;
            let scroll = index.map_or(current, |index| {
                let row_height = f64::from(self.row_height());
                let offset = f64::from(self.channel_height);
                let bottom = offset + (index + 1) as f64 * row_height;
                let mut top = offset + index as f64 * row_height;
                if rows[index].keys.iter().any(|key| state.keys.contains(key))
                    && let Some(parent) = rows[..index].iter().rposition(|row| row.depth == 0)
                    && matches!(rows[parent].id, TimelineRowId::Object(_))
                    && bottom - offset - parent as f64 * row_height <= f64::from(self.body_height)
                {
                    top = offset + parent as f64 * row_height;
                }
                if top < current {
                    top
                } else if bottom > current + f64::from(self.body_height) {
                    (bottom - f64::from(self.body_height)).max(0.)
                } else {
                    current
                }
            });
            if index.is_some()
                || matches!(
                    reveal,
                    TimelineRowId::Object(_)
                        | TimelineRowId::Channel(TimelineChannelId::Property(
                            StateProperty::Parameter { .. }
                        ))
                )
            {
                let scrolled = scroll != current;
                let binding = target.binding;
                let clip = projection.clip_id.clone();
                let timeline = cx.entity_id();
                let weak = self.owner.clone();
                let reveal = reveal.clone();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |owner, cx| {
                        if owner.editor.timeline_binding_valid(binding)
                            && owner
                                .editor
                                .animation()
                                .and_then(|a| a.motion.as_ref())
                                .is_some_and(|motion| motion.clip_id == clip)
                            && owner
                                .editor
                                .acknowledge_timeline_reveal(binding.document, &reveal, scroll)
                                .is_ok()
                            && scrolled
                        {
                            App::notify(cx, timeline);
                        }
                    });
                });
            }
        }
        let mut left = div()
            .id("timeline-rows")
            .test_support()
            .w_full()
            .h_full()
            .relative()
            .overflow_hidden()
            .flex_shrink_0();
        let first = (state.scroll as f32 / self.row_height()).floor() as usize;
        let count = (self.body_height / self.row_height()).ceil() as usize + 2;
        let axis_channels = axis::channels(&projection, &state);
        let axis_reference = axis::reference(&axis_channels, &state);
        let layout = tree::RowLayout::new(self, cx);
        for (index, row) in rows.iter().enumerate().skip(first).take(count) {
            let controls = self.motion_row(
                row,
                &state,
                &projection,
                axis_reference.map(|channel| &channel.id),
                f64::from(time),
                window,
                cx,
            );
            let top = index as f32 * self.row_height() - state.scroll as f32;
            left = left.child(
                layout
                    .frame(controls, None)
                    .absolute()
                    .left_0()
                    .top(px(top))
                    .h(px(self.row_height())),
            );
        }
        let range = self.value_range;
        // The sampled range may change while moving a bone handle. Keep the
        // graph and ruler on the scale captured for pointer-to-value conversion.
        let fixed_scale = match self.gesture() {
            Some(input::Gesture::Handle { end, scale, .. }) if state.normalized => projection
                .tracks
                .get(&end.track_id)
                .filter(|track| {
                    matches!(
                        track.channel,
                        TimelineChannelId::Property(StateProperty::Bone { .. })
                    )
                })
                .map(|track| (track.channel.clone(), *scale)),
            _ => None,
        };
        let head = time;
        let seconds = self.seconds;
        let head_range = state.time_range;
        let marquee = self.gesture().and_then(|gesture| match gesture {
            input::Gesture::Marquee {
                origin, current, ..
            } => Some((*origin, *current)),
            _ => None,
        });
        let primary = cx.theme().primary;
        let graph_bounds = self.graph.clone();
        let weak_selection = owner.read(cx).editor.active_inspection().is_some_and(|i| {
            matches!(
                i.source,
                zipzi_editor_core::InspectionSource::Animation {
                    object: Some(_),
                    ..
                }
            )
        });
        let composed = self.composed_curves(&owner, &projection, &state, duration, cx);
        self.tracks.update(cx, |tracks, cx| {
            tracks.configure(
                projection.clone(),
                state.clone(),
                rows.clone(),
                composed,
                range,
                fixed_scale,
                duration,
                seconds,
                graph_bounds,
                weak_selection,
                cx,
            )
        });
        let axis_caption = axis_reference.map_or_else(
            || {
                if state.normalized {
                    t!("timeline.normalized_axis").into_owned()
                } else {
                    t!("timeline.value").into_owned()
                }
            },
            |channel| channel.name.clone(),
        );
        let axis_color = axis_reference.map_or(cx.theme().muted_foreground, |channel| {
            drawing::channel_color(&projection, &channel.id)
        });
        let context_panel = cx.weak_entity();
        let curve_popup = self.graph_curve_popup(window, cx);
        let graph = div().flex_1().min_w_0().h_full().flex().flex_col().child(
            div()
                .id("timeline-graph")
                .test_support()
                .flex_1()
                .min_h_0()
                .relative()
                .overflow_hidden()
                .on_mouse_down(MouseButton::Left, cx.listener(Self::start_graph))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, ev: &MouseDownEvent, w, cx| {
                        if !this.allowed(w, cx) || this.interaction.is_some() {
                            return;
                        }
                        let local = this.local(ev.position);
                        let hit =
                            this.scene.borrow().scene.as_ref().and_then(|s| {
                                s.hit(point(px(local.x), px(local.y))).ok().flatten()
                            });
                        if let Some(drawing::Hit::Key(key)) = hit {
                            w.focus(&this.focus, cx);
                            if !this.view.keys.contains(&key) {
                                this.select_keys(vec![key], false, false, cx);
                            }
                        }
                    }),
                )
                .on_mouse_down(MouseButton::Middle, cx.listener(Self::start_pan))
                .when(self.pan_tool, |graph| graph.cursor(CursorStyle::ClosedHand))
                .on_scroll(cx.listener(Self::wheel))
                .context_menu(move |menu, window, cx| {
                    Self::curve_context_menu(menu, window, cx, context_panel.clone())
                })
                .child(
                    self.tracks
                        .clone()
                        .cached(StyleRefinement::default().size_full()),
                )
                .when(
                    state.mode == TimelineDisplayMode::Curves && !axis_channels.is_empty(),
                    |graph| {
                        graph.child(
                            div()
                                .id("timeline-axis-units")
                                .test_support()
                                .absolute()
                                .top(compact::rem(4.))
                                .right(compact::rem(8.))
                                .max_w(compact::rem(180.))
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_size(compact::rem(10.))
                                .text_color(axis_color)
                                .bg(cx.theme().background)
                                .child(axis_caption),
                        )
                    },
                )
                .child(
                    div()
                        .id("timeline-overlay")
                        .test_support()
                        .absolute()
                        .inset_0()
                        .size_full()
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |bounds, _, window, _| {
                                    drawing::paint_head(
                                        bounds, head_range, head, marquee, primary, window,
                                    )
                                },
                            )
                            .size_full(),
                        ),
                )
                .children(curve_popup),
        );
        let body = div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .overflow_hidden()
            .child(
                div()
                    .relative()
                    .w(left_width)
                    .max_w(relative(self.item_column_max_share()))
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .on_scroll(cx.listener(Self::wheel))
                            .child(left),
                    ),
            )
            .child(graph)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    if let Some(target) = this.target(cx) {
                        let _ = this
                            .owner
                            .update(cx, |o, _| o.editor.focus_motion_call(target.binding, None));
                    }
                }),
            );
        body.into_any_element()
    }
}
