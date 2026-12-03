use super::*;

impl Timeline {
    pub(super) fn tools(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let owner = self.owner.upgrade().unwrap();
        let state = owner
            .read(cx)
            .editor
            .timeline_view()
            .cloned()
            .unwrap_or_default();
        let preview_mode = owner
            .read(cx)
            .editor
            .animation()
            .map_or(AnimationPreviewMode::default(), |a| a.preview_mode);
        let looping = owner
            .read(cx)
            .editor
            .animation()
            .is_some_and(|a| a.preview_loop);
        let allowed = self.allowed(window, cx);
        let editable = self.editable(window, cx);
        let mut actions = [
            (
                "timeline-previous-frame",
                IconName::ChevronLeft,
                t!("timeline.previous_frame").into_owned(),
                false,
                allowed,
            ),
            (
                "timeline-next-frame",
                IconName::ChevronRight,
                t!("timeline.next_frame").into_owned(),
                false,
                allowed,
            ),
            (
                "timeline-view",
                IconName::ChartLine,
                t!("timeline.curves").into_owned(),
                state.mode == TimelineDisplayMode::Curves,
                allowed,
            ),
            (
                "timeline-snap",
                IconName::Magnet,
                t!("timeline.snap_hint").into_owned(),
                state.snap,
                allowed,
            ),
            (
                "timeline-fit",
                IconName::Scan,
                t!("timeline.fit").into_owned(),
                false,
                allowed,
            ),
            (
                "timeline-seconds",
                if self.seconds {
                    IconName::Clock
                } else {
                    IconName::Film
                },
                t!("timeline.units").into_owned(),
                self.seconds,
                allowed,
            ),
            (
                "timeline-normalized",
                IconName::Percent,
                t!("timeline.normalize_hint").into_owned(),
                state.normalized,
                allowed && state.mode == TimelineDisplayMode::Curves,
            ),
            (
                "timeline-add-event",
                IconName::MessageSquarePlus,
                t!("timeline.add_event").into_owned(),
                false,
                editable,
            ),
            (
                "timeline-retime",
                IconName::ArrowLeftRight,
                t!("timeline.retime").into_owned(),
                self.retime.open,
                allowed && owner.read(cx).editor.timeline_projection().is_some(),
            ),
        ];
        for (id, _, _, _, enabled) in &mut actions {
            if let Some(command) = tool_command(id) {
                *enabled = allowed
                    && owner
                        .read(cx)
                        .editor
                        .command_state(owner.read(cx).editor.command(command))
                        .enabled;
            }
        }
        let mut edit_buttons = Vec::new();
        let mut view_buttons = Vec::new();
        let mut curve_button = None;
        let mut tools = div()
            .id("timeline-tools")
            .test_support()
            .flex()
            .items_center()
            .gap(compact::rem(compact::GAP * 3.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex_shrink_0();
        for (id, icon, label, selected, enabled) in &actions {
            if !self.header_compact
                && matches!(*id, "timeline-previous-frame" | "timeline-next-frame")
            {
                continue;
            }
            if self.header_compact {
                continue;
            }
            let id = *id;
            let button = compact::header_button(Button::new(id).selected(*selected).when(
                !matches!(
                    id,
                    "timeline-previous-frame"
                        | "timeline-next-frame"
                        | "timeline-fit"
                        | "timeline-add-event"
                ),
                |button| button.toggled(*selected),
            ))
            .icon(tool_icon(id, *icon))
            .accessibility_label(label.clone())
            .tooltip(label.clone())
            .selected(*selected)
            .disabled(!enabled)
            .on_click(cx.listener(move |this, _, window, cx| this.activate_tool(id, window, cx)));
            if id == "timeline-view" {
                curve_button = Some(button);
            } else if matches!(
                id,
                "timeline-snap" | "timeline-add-event" | "timeline-retime"
            ) {
                edit_buttons.push(button);
            } else {
                view_buttons.push(button);
            }
        }
        let settings = self.current_curve_settings(cx);
        self.sync_curve_settings(settings.as_ref(), editable, window, cx);
        tools = tools.child(compact::group(
            "timeline-edit-tools",
            t!("timeline.edit_group"),
            Axis::Horizontal,
            edit_buttons,
        ));
        if let Some(curve_button) = curve_button {
            let settings_enabled = editable
                && settings
                    .as_ref()
                    .is_some_and(zipzi_editor_core::TimelineCurveSettings::enabled);
            let hint = self.curve_settings_hint(settings.as_ref(), cx);
            let label = t!("timeline.interval_curve_settings").into_owned();
            let open = settings_enabled && self.curve_popover.is_some();
            let arrow = compact::header_button(Button::new("timeline-curve-menu"))
                .icon(IconName::ChevronDown)
                .accessibility_label(label.clone())
                .tooltip(format!("{label} · {hint}"))
                .open(open)
                .disabled(!settings_enabled)
                .rounded_tl(px(0.))
                .rounded_bl(px(0.))
                .ml(-px(1.))
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.curve_popover.is_some() {
                        this.close_curve_settings(window, cx);
                    } else {
                        this.show_curve_settings(window, cx);
                    }
                }));
            tools = tools.child(
                div()
                    .flex()
                    .items_center()
                    .child(curve_button.rounded_tr(px(0.)).rounded_br(px(0.)))
                    .child(self.curve_settings_popup(arrow, settings, true, window, cx)),
            );
            tools = tools.child(compact::group(
                "timeline-view-tools",
                t!("timeline.view_group"),
                Axis::Horizontal,
                view_buttons,
            ));
        } else if self.header_compact {
            let weak = cx.weak_entity();
            let tiny = self.header_tiny;
            let more = compact::header_button(Button::new("timeline-more"))
                .icon(IconName::Ellipsis)
                .accessibility_label(t!("timeline.more_tools").into_owned())
                .tooltip(t!("timeline.more_tools"))
                .disabled(!allowed)
                .dropdown_menu(move |mut menu, window, cx| {
                    menu = crate::ui::compact::menu(menu);
                    for (id, icon, label, selected, enabled) in &actions {
                        let id = *id;
                        let label = label.clone();
                        let tool_panel = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div()
                                    .id(SharedString::from(format!(
                                        "timeline-menu-{}",
                                        id.trim_start_matches("timeline-")
                                    )))
                                    .test_support()
                                    .child(label.clone())
                            })
                            .icon(tool_icon(id, *icon))
                            .checked(*selected)
                            .disabled(!enabled)
                            .on_click(move |_, window, cx| {
                                let _ = tool_panel
                                    .update(cx, |this, cx| this.activate_tool(id, window, cx));
                            }),
                        );
                        if id == "timeline-view" {
                            menu =
                                menu.item(Self::curve_settings_menu_item(weak.clone(), window, cx));
                        }
                    }
                    if tiny {
                        for (id, label, command) in [
                            ("timeline-start", t!("timeline.jump_start"), "start"),
                            (
                                "timeline-previous-key",
                                t!("timeline.previous_key"),
                                "previous",
                            ),
                            ("timeline-next-key", t!("timeline.next_key"), "next"),
                            ("timeline-end", t!("timeline.jump_end"), "end"),
                            (
                                "animation-preview-loop",
                                t!("timeline.loop_playback"),
                                "loop",
                            ),
                            (
                                "animation-preview-mode",
                                t!("timeline.preview_effect"),
                                "preview",
                            ),
                        ] {
                            let weak = weak.clone();
                            let label = label.into_owned();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id(id).test_support().child(label.clone())
                                })
                                .checked(
                                    (command == "loop" && looping)
                                        || (command == "preview"
                                            && preview_mode == AnimationPreviewMode::Result),
                                )
                                .disabled(
                                    !allowed
                                        || tool_command(command).is_some_and(|id| {
                                            !owner
                                                .read(cx)
                                                .editor
                                                .command_state(owner.read(cx).editor.command(id))
                                                .enabled
                                        }),
                                )
                                .on_click(move |_, window, cx| {
                                    _ = weak.update(cx, |this, cx| {
                                        this.activate_tool(command, window, cx)
                                    });
                                }),
                            );
                        }
                    }
                    menu
                });
            tools = tools.child(self.curve_settings_popup(more, settings, false, window, cx));
        }
        tools.into_any_element()
    }

    #[cfg(test)]
    pub(crate) fn toggle_pan_tool_for_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.activate_tool("timeline-pan", window, cx);
    }

    pub(super) fn activate_tool(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !self.allowed(window, cx) {
            return;
        }
        self.finish_number(cx);
        window.focus(&self.focus, cx);
        if let Some(command) = tool_command(id) {
            self.user_command(command, window, cx);
            return;
        }
        match id {
            "timeline-retime" => self.toggle_retime_controls(cx),
            "loop" | "preview" => {
                _ = self.owner.update(cx, |owner, cx| {
                    let Some(document) = owner.editor.active_id() else {
                        return;
                    };
                    let Some(animation) = owner.editor.animation() else {
                        return;
                    };
                    let result = if id == "loop" {
                        owner
                            .editor
                            .set_animation_preview_loop(document, !animation.preview_loop)
                    } else {
                        let mode = if animation.preview_mode == AnimationPreviewMode::Editing {
                            AnimationPreviewMode::Result
                        } else {
                            AnimationPreviewMode::Editing
                        };
                        owner.editor.set_animation_preview_mode(document, mode)
                    };
                    owner.animation_anchor = None;
                    owner.complete_edit(result, cx);
                });
            }
            "timeline-view" => {
                self.close_curve_settings(window, cx);
                self.change_view(
                    |view| {
                        view.mode = if view.mode == TimelineDisplayMode::Curves {
                            TimelineDisplayMode::Overview
                        } else {
                            TimelineDisplayMode::Curves
                        }
                    },
                    cx,
                );
            }
            "timeline-pan" => {
                self.cancel(window, cx);
                self.pan_tool = !self.pan_tool;
                self.sync_status_bar(cx);
            }
            "timeline-snap" => self.change_view(|view| view.snap = !view.snap, cx),
            "timeline-fit" => self.fit(cx),
            "timeline-seconds" => self.seconds = !self.seconds,
            "timeline-normalized" => {
                self.change_view(|view| view.normalized = !view.normalized, cx)
            }
            "timeline-add-event" => self.add_event(window, cx),
            _ => unreachable!(),
        }
        cx.notify();
    }

    pub(super) fn row(
        &mut self,
        row: &TimelineRow,
        state: &TimelineViewState,
        projection: &TimelineProjection,
        axis_reference: Option<&zipzi_editor_core::TimelineChannelId>,
        time: f64,
        top: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let id = row.id.clone();
        let related = self.owner.upgrade().is_some_and(|owner| {
            let editor = &owner.read(cx).editor;
            match &id {
                TimelineRowId::Object(object) => editor.workspace_selection().contains(object),
                TimelineRowId::Channel(channel) => {
                    editor.animation().and_then(|a| a.inspected_field.as_ref()) == Some(channel)
                }
                _ => false,
            }
        });
        let selected = state.channels.contains(&id) || related;
        let channel = row.channel.clone();
        let focused = state.mode == TimelineDisplayMode::Curves
            && channel.is_some()
            && channel.as_ref() == axis_reference;
        let group = row.channel.is_none() && row.id != TimelineRowId::Events
            || row
                .channel
                .as_ref()
                .is_some_and(|id| projection.channel(id).is_some_and(|c| c.tracks.len() > 1))
                && row.track_id.is_none();
        let expanded = !state.collapsed.contains(&id);
        let name = match &id {
            TimelineRowId::Group(None) => t!("parameter.ungrouped").into_owned(),
            TimelineRowId::Category(TimelineCategory::Model) => t!("timeline.model").into_owned(),
            TimelineRowId::Category(TimelineCategory::Parts) => t!("timeline.parts").into_owned(),
            TimelineRowId::Category(TimelineCategory::Skeletal) => {
                t!("timeline.skeleton").into_owned()
            }
            TimelineRowId::Category(TimelineCategory::MeshDeforms) => {
                t!("timeline.mesh_deforms").into_owned()
            }
            TimelineRowId::Category(TimelineCategory::Unresolved) => {
                t!("timeline.unresolved").into_owned()
            }
            TimelineRowId::Parameters => t!("editor.parameters").into_owned(),
            TimelineRowId::Events => t!("timeline.events").into_owned(),
            _ => row.name.clone(),
        };
        let mut element = div()
            .id(SharedString::from(format!("timeline-row-{id:?}")))
            .test_support()
            .absolute()
            .top(px(top))
            .left_0()
            .w_full()
            .h(px(self.row_height()))
            .flex()
            .items_center()
            .gap_1()
            .pl(compact::rem(6. + row.depth as f32 * 12.))
            .pr_1()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.4))
            .when(selected, |e| e.bg(cx.theme().primary.opacity(0.18)));
        if group {
            let id = row.id.clone();
            element = element.child(
                Button::new(SharedString::from(format!("timeline-toggle-{id:?}")))
                    .ghost()
                    .xsmall()
                    .icon(if expanded {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    })
                    .on_click(cx.listener(move |this, _, window, cx| {
                        if this.allowed(window, cx) {
                            let id = id.clone();
                            this.change_view(
                                move |view| {
                                    if !view.collapsed.remove(&id) {
                                        view.collapsed.insert(id);
                                    }
                                },
                                cx,
                            );
                        }
                    })),
            );
        }
        let mut title = div()
            .id(SharedString::from(format!("timeline-label-{:?}", row.id)))
            .test_support()
            .h_full()
            .justify_center()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    if !this.allowed(window, cx) {
                        return;
                    }
                    window.focus(&this.focus, cx);
                    let id = id.clone();
                    let channel = channel.clone();
                    let additive = event.modifiers.shift || event.modifiers.secondary();
                    this.finish_number(cx);
                    if id == TimelineRowId::Parameters {
                        this.change_view(
                            move |view| {
                                if !view.collapsed.remove(&id) {
                                    view.collapsed.insert(id);
                                }
                            },
                            cx,
                        );
                        return;
                    }
                    let clicked = id.clone();
                    this.change_view(
                        move |view| {
                            if !additive {
                                if view.mode != TimelineDisplayMode::Curves
                                    || !view.channels.contains(&id)
                                {
                                    view.channels.clear();
                                }
                                view.keys.clear();
                                view.events.clear();
                            }
                            view.curve_focus = if additive { None } else { channel };
                            if !view.channels.insert(id.clone()) && additive {
                                view.channels.remove(&id);
                            }
                        },
                        cx,
                    );
                    let _ = this.owner.update(cx, |owner, cx| {
                        if let Some(document) = owner.editor.active_id() {
                            let result = if additive {
                                owner.editor.inspect_timeline_selection(document)
                            } else {
                                owner.editor.inspect_timeline_row(document, &clicked)
                            };
                            if !additive
                                && result.is_ok()
                                && let Some(object) = match &clicked {
                                    TimelineRowId::Object(o) => Some(o.clone()),
                                    _ => owner
                                        .editor
                                        .animation()
                                        .and_then(|a| a.inspected_field.as_ref())
                                        .and_then(|c| c.object()),
                                }
                            {
                                owner.reveal_animation_channel_owner(document, object, window, cx);
                            }
                            owner.complete_edit(result, cx);
                        }
                    });
                }),
            )
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(
                div()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_xs()
                    .when(
                        state.mode == TimelineDisplayMode::Curves && selected,
                        |title| title.line_height(compact::rem(12.)),
                    )
                    .when(focused, |title| {
                        title.text_color(drawing::channel_color(
                            projection,
                            row.channel.as_ref().unwrap(),
                        ))
                    })
                    .child(name),
            );
        if state.mode == TimelineDisplayMode::Curves && selected {
            if let Some((min, max)) = row
                .channel
                .as_ref()
                .and_then(|id| projection.channel(id))
                .and_then(|channel| channel.range)
            {
                title = title.child(
                    div()
                        .text_size(compact::rem(9.))
                        .line_height(compact::rem(10.))
                        .text_color(cx.theme().muted_foreground)
                        .child(format!(
                            "{} … {}",
                            axis::number(f64::from(min)),
                            axis::number(f64::from(max))
                        )),
                );
            }
        }
        element = element.child(title);
        if row.id == TimelineRowId::Events {
            let (count, hint) = self.owner.upgrade().map_or_else(
                || (0, String::new()),
                |owner| {
                    let owner = owner.read(cx);
                    if state.loop_range().is_some_and(|range| range.enabled) {
                        let events = owner.editor.animation().unwrap().range_events();
                        let mut lines: Vec<_> =
                            events.tail.iter().map(|e| e.value.clone()).collect();
                        if events.full_cycles > 0 && !events.cycle_events.is_empty() {
                            lines.push(
                                t!("timeline.loop_event_cycles", count = events.full_cycles)
                                    .into_owned(),
                            );
                            lines.extend(events.cycle_events.iter().map(|e| e.value.clone()));
                        }
                        lines.extend(events.head.iter().map(|e| e.value.clone()));
                        return (events.count(), lines.join("\n"));
                    }
                    let fired: Vec<_> = owner
                        .displayed_animation()
                        .into_iter()
                        .flat_map(|frame| &frame.fired_events)
                        .filter(|event| event.motion_id == projection.clip_id)
                        .map(|event| event.value.as_str())
                        .collect();
                    (fired.len() as u128, fired.join("\n"))
                },
            );
            if count > 0 {
                element = element.child(
                    div()
                        .id("timeline-fired-events")
                        .test_support()
                        .flex_shrink_0()
                        .text_color(cx.theme().primary)
                        .child(t!("workspace.frame_events_count", count = count))
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(hint.clone())
                                .build(window, cx)
                        }),
                );
            }
        }
        if let Some(channel) = row
            .channel
            .as_ref()
            .filter(|id| {
                !matches!(
                    id,
                    zipzi_editor_core::TimelineChannelId::Skeletal(_)
                        | zipzi_editor_core::TimelineChannelId::ObjectTrack { .. }
                )
            })
            .and_then(|id| projection.channel(id))
        {
            if row.track_id.is_some() || channel.tracks.len() <= 1 {
                let editable = self.editable(window, cx)
                    && self.owner.upgrade().is_some_and(|owner| {
                        owner
                            .read(cx)
                            .editor
                            .motion_field_command_for_track(
                                &channel.id,
                                row.track_id.as_deref(),
                                None,
                            )
                            .is_ok()
                    });
                if channel.id.has_scalar_value() {
                    let presented = self.owner.upgrade().and_then(|owner| {
                        let editor = &owner.read(cx).editor;
                        (!editor.motion_head_editable())
                            .then(|| editor.motion_field_value(&channel.id))
                            .flatten()
                    });
                    let value = presented
                        .or_else(|| {
                            projection
                                .raw_value(&channel.id, row.track_id.as_deref(), time)
                                .ok()
                        })
                        .unwrap_or(channel.default_value);
                    element = element.child(
                        div().w(compact::rem(62.)).flex_shrink_0().child(
                            self.number(
                                values::Field::RowValue(row.id.clone()),
                                value as f64,
                                channel
                                    .input_range()
                                    .map(|(a, b)| (a as f64, b as f64))
                                    .unwrap_or((-1e9, 1e9)),
                                !editable,
                                window,
                                cx,
                            ),
                        ),
                    );
                }
                let row = row.clone();
                let current = row
                    .keys
                    .iter()
                    .find(|key| {
                        projection
                            .key(key)
                            .is_some_and(|key| key.time == f64::from(time as f32))
                    })
                    .cloned();
                element = element.child(
                    Button::new(SharedString::from(format!("timeline-insert-{:?}", row.id)))
                        .xsmall()
                        .ghost()
                        .label(if current.is_some() { "◆" } else { "◇" })
                        .disabled(!editable)
                        .tooltip(t!("timeline.insert"))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            let channel = row.channel.clone().unwrap();
                            let Some(command) = this.owner.upgrade().and_then(|owner| {
                                owner
                                    .read(cx)
                                    .editor
                                    .motion_field_command_for_track(
                                        &channel,
                                        row.track_id.as_deref(),
                                        None,
                                    )
                                    .ok()
                            }) else {
                                return;
                            };
                            this.execute(command, window, cx);
                        })),
                );
            }
            if !channel.diagnostics.is_empty() {
                let diagnostic = channel
                    .diagnostics
                    .iter()
                    .map(|d| {
                        t!(match d {
                            TimelineDiagnostic::OpaqueClip => "timeline.opaque",
                            TimelineDiagnostic::UnresolvedTarget => "timeline.unresolved_hint",
                            TimelineDiagnostic::UnsupportedModelChannel => "timeline.unsupported",
                            TimelineDiagnostic::PartOpacityWithoutPose => "timeline.no_pose",
                            TimelineDiagnostic::NonMonotonicBezier => "timeline.non_monotonic",
                        })
                        .into_owned()
                    })
                    .collect::<Vec<_>>()
                    .join("\n");
                element = element.child(
                    Button::new(SharedString::from(format!(
                        "timeline-diagnostic-{:?}",
                        row.id
                    )))
                    .xsmall()
                    .ghost()
                    .label("!")
                    .tooltip(diagnostic),
                );
            }
        }
        element.into_any_element()
    }
}

fn tool_icon(id: &str, fallback: IconName) -> gpui_kit::component::Icon {
    if id == "timeline-view" {
        gpui_kit::component::Icon::default()
            .data(include_bytes!("../../../assets/icons/bezier-curve.svg"))
    } else {
        gpui_kit::component::Icon::new(fallback)
    }
}

fn tool_command(id: &str) -> Option<zipzi_editor_core::CommandId> {
    use zipzi_editor_core::CommandId::*;
    Some(match id {
        "start" => TimelineStart,
        "previous" => TimelinePreviousKey,
        "next" => TimelineNextKey,
        "end" => TimelineEnd,
        "timeline-previous-frame" => TimelinePreviousFrame,
        "timeline-next-frame" => TimelineNextFrame,
        _ => return None,
    })
}
