//! Timeline layout, header and shared input attachment.
use super::*;

impl Timeline {
    // Header controls are siblings of the content now. Both regions must use
    // the same edit guards, commit-on-click behavior and keyboard actions.
    fn interactive_frame<E: StatefulInteractiveElement>(
        &self,
        frame: E,
        cx: &mut Context<Self>,
    ) -> E {
        let pointer_target = self.target(cx);
        let release_target = pointer_target.clone();
        frame
            .capture_any_mouse_down(cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                if this.target(cx) != pointer_target {
                    cx.stop_propagation();
                    return;
                }
                if this.selected_call.take().is_some()
                    && let Some(target) = this.target(cx)
                {
                    let _ = this.owner.update(cx, |o, _| {
                        o.editor.set_call_key_selection(target.binding, None)
                    });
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
                if !same {
                    cx.stop_propagation();
                }
            }))
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "k"
                    && event.keystroke.modifiers == Modifiers::default()
                    && this.focus.is_focused(window)
                {
                    if this.key_selected_call(window, cx) {
                        cx.stop_propagation();
                    } else if this.editable(window, cx)
                        && this
                            .owner
                            .upgrade()
                            .is_some_and(|o| o.read(cx).editor.function_editor_enabled())
                    {
                        let _ = this.owner.update(cx, |o, cx| {
                            let Some(doc) = o.editor.active_id() else {
                                return;
                            };
                            let result = o.editor.key_function_selection(doc);
                            o.complete_edit(result, cx);
                        });
                        cx.stop_propagation();
                    }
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
                    if matches!(action.id, CommitProperty | CancelProperty)
                        && this.finish_focused_expression_input(
                            action.id == CommitProperty,
                            window,
                            cx,
                        )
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
                    if this.allowed(window, cx) && (this.interaction.is_some()) {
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

impl crate::docking::header::PanelHeader for Timeline {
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

    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(host) = self.owner.upgrade() {
            let editor = &host.read(cx).editor;
            if editor.function_editor_enabled()
                && !matches!(
                    editor.edit_target(),
                    zipzi_editor_core::EditTarget::Motion | zipzi_editor_core::EditTarget::Result
                )
            {
                return div().child(t!("timeline.editor")).into_any_element();
            }
        }
        if self.modeling(cx) {
            return self.axis_header(cx);
        }
        self.sync(window, cx);
        let toolbar = self.toolbar(window, cx);
        self.interactive_frame(
            div()
                .id("timeline-header")
                .test_support()
                .flex()
                .items_center()
                .w_full()
                .h_full()
                .track_focus(&self.focus)
                .key_context("ZipziTimeline"),
            cx,
        )
        .child(toolbar)
        .into_any_element()
    }
}

impl Render for Timeline {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        if self.graph.get().size.height > px(0.) {
            self.body_height = self.graph.get().size.height.as_f32();
        }
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let editor = &owner.read(cx).editor;
        let unified = editor.function_editor_enabled();
        if unified {
            use zipzi_editor_core::EditTarget;
            let body = match editor.edit_target() {
                EditTarget::Character => Some(self.axis_body(cx)),
                EditTarget::Definition => Some(self.definition_body(cx)),
                EditTarget::ChooseFunction => Some(
                    div()
                        .p_3()
                        .child(t!("timeline.choose_function"))
                        .into_any_element(),
                ),
                EditTarget::Setup => {
                    Some(div().p_3().child(t!("timeline.setup")).into_any_element())
                }
                EditTarget::SetupWeights => Some(
                    div()
                        .p_3()
                        .child(t!("timeline.setup_weights"))
                        .into_any_element(),
                ),
                EditTarget::Unavailable => Some(
                    div()
                        .p_3()
                        .child(t!("timeline.call_stale"))
                        .into_any_element(),
                ),
                _ => None,
            };
            if let Some(body) = body {
                return div()
                    .relative()
                    .flex()
                    .flex_col()
                    .size_full()
                    .overflow_hidden()
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                        if this.scalar_active() && event.keystroke.key == "escape" {
                            this.cancel_scalar(cx);
                            cx.stop_propagation();
                        }
                    }))
                    .child(self.scalar_capture(cx))
                    .children(
                        self.error
                            .as_ref()
                            .map(|s| div().text_xs().child(s.clone())),
                    )
                    .child(self.function_tabs(cx))
                    .child(div().flex_1().min_h_0().child(body))
                    .into_any_element();
            }
        } else if self.modeling(cx) {
            return self.axis_body(cx);
        }
        let projection = owner.read(cx).editor.timeline_projection();
        let mut state = owner
            .read(cx)
            .editor
            .timeline_view()
            .cloned()
            .unwrap_or_default();
        let rows = owner
            .read(cx)
            .editor
            .timeline_visible_rows()
            .unwrap_or_else(|| Arc::from([]));
        let rows = self.rows_with_expression(rows, &state, &owner.read(cx).editor);
        self.visible_rows = rows.clone();
        state.scroll = state
            .scroll
            .min((rows.len() as f64 * self.row_height() as f64 - self.body_height as f64).max(0.));
        let time = owner.read(cx).editor.animation().map_or(0., |a| {
            if a.playing && !state.loop_range().is_some_and(|range| range.enabled) {
                a.presented
                    .as_ref()
                    .and_then(|frame| {
                        frame
                            .motion_positions
                            .iter()
                            .find(|p| a.motion.as_ref().is_some_and(|m| m.clip_id == p.motion_id))
                    })
                    .map_or(a.edit_time, |p| p.local_time)
            } else {
                a.edit_time
            }
        });
        let panel_entity = cx.weak_entity();
        let left_width = self.item_column_width();
        let panel = div()
            .id("animation-timeline")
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
        if unified
            && !owner
                .read(cx)
                .editor
                .document()
                .is_some_and(|doc| doc.skeletal_document().callable_functions_enabled())
        {
            panel = panel.child(self.function_tabs(cx));
        }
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
                            && timeline.read(cx).has_pointer_capture()
                        {
                            timeline.update(cx, |this, cx| {
                                #[cfg(test)]
                                {
                                    this.pointer_move_updates += 1;
                                }
                                if !this.move_item_divider(event, window, cx) {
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
                                timeline.has_pointer_capture() || timeline.interaction.is_some()
                            }
                        {
                            timeline.update(cx, |this, cx| {
                                if !this.release_item_divider(event, window, cx) {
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
        let Some(projection) = projection else {
            self.effects = effects::Plot::default();
            return panel
                .child(
                    div()
                        .flex_1()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(t!("timeline.empty")),
                )
                .into_any_element();
        };
        let duration = owner
            .read(cx)
            .editor
            .document()
            .and_then(|document| document.motion_duration(&projection.clip_id))
            .map_or(projection.duration, f64::from);
        if let Some(rows) = self.call_rows(&projection, &state, time, cx) {
            panel = panel.child(rows);
        }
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
            let scroll = index.map_or(state.scroll, |index| {
                let row_height = f64::from(self.row_height());
                let bottom = (index + 1) as f64 * row_height;
                let mut top = index as f64 * row_height;
                if rows[index].keys.iter().any(|key| state.keys.contains(key))
                    && let Some(parent) = rows[..index].iter().rposition(|row| row.depth == 0)
                    && matches!(rows[parent].id, TimelineRowId::Object(_))
                    && bottom - parent as f64 * row_height <= f64::from(self.body_height)
                {
                    top = parent as f64 * row_height;
                }
                if top < state.scroll {
                    top
                } else if bottom > state.scroll + f64::from(self.body_height) {
                    (bottom - f64::from(self.body_height)).max(0.)
                } else {
                    state.scroll
                }
            });
            if index.is_some()
                || matches!(
                    reveal,
                    TimelineRowId::Object(_)
                        | TimelineRowId::Channel(TimelineChannelId::Parameter(_))
                )
            {
                let scrolled = scroll != state.scroll;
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
        for (index, row) in rows.iter().enumerate().skip(first).take(count) {
            left = left.child(self.row(
                row,
                &state,
                &projection,
                axis_reference.map(|channel| &channel.id),
                f64::from(time),
                index as f32 * self.row_height() - state.scroll as f32,
                window,
                cx,
            ));
        }
        let range = self.value_range;
        // The sampled range may change while moving a bone handle. Keep the
        // graph and ruler on the scale captured for pointer-to-value conversion.
        let fixed_scale = match self.gesture() {
            Some(input::Gesture::Handle { end, scale, .. }) if state.normalized => projection
                .tracks
                .get(&end.track_id)
                .filter(|track| matches!(track.channel, TimelineChannelId::Bone { .. }))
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
        let graph = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .id("animation-seek")
                    .test_support()
                    .w_full()
                    .flex_shrink_0()
                    .border_b_1()
                    .border_color(cx.theme().border)
                    .child(self.time_ruler(projection.clone(), &state, duration, head, window, cx)),
            )
            .child(
                div()
                    .id("timeline-graph")
                    .test_support()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .overflow_hidden()
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::start_graph))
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
        let item_column_bounds = self.item_column.bounds.clone();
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
                    .on_prepaint(move |bounds, _, _| item_column_bounds.set(bounds))
                    .min_w_0()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(compact::scaled(RULER, cx) + px(1.))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .px_1()
                            .border_b_1()
                            .border_color(cx.theme().border)
                            .child(
                                crate::panels::toolbar::PanelToolbarSearch::new(&self.search)
                                    .id("timeline-search")
                                    .label(t!("timeline.search").into_owned()),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .on_scroll(cx.listener(Self::wheel))
                            .child(left),
                    )
                    .child(self.item_column_divider(cx)),
            )
            .child(graph);
        panel = panel.child(body);
        panel.into_any_element()
    }
}
