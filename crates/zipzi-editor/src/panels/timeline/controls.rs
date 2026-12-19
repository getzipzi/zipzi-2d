use super::{curve_settings::CurvePopoverTarget, *};
use crate::ui::{keyframe_mark::KeyframeMark, object_reference};
use gpui_kit::base::StyledExt as _;
use zipzi_core::function::PropertyKey as StateProperty;

impl FunctionEditor {
    pub(super) fn header_tools(
        &mut self,
        layout: Option<transport::Layout>,
        add: Option<AnyElement>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (AnyElement, Option<AnyElement>) {
        let owner = self.owner.upgrade().unwrap();
        let state = owner
            .read(cx)
            .editor
            .function_view_state()
            .cloned()
            .unwrap_or_else(|| {
                let mut state = TimelineViewState::default();
                state.mode = TimelineDisplayMode::Curves;
                state
            });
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
        let numeric = layout.is_none();
        let compact_header = layout.map_or(self.header_compact, |l| !l.modes);
        let mut view_buttons = Vec::new();
        for (id, icon, label, selected, enabled) in &actions {
            if (numeric && *id != "timeline-fit")
                || layout.is_some_and(|l| !l.speed)
                || !matches!(*id, "timeline-snap" | "timeline-fit")
            {
                continue;
            }
            let id = *id;
            let button = compact::header_button(
                Button::new(id)
                    .selected(*selected)
                    .when(id != "timeline-fit", |button| button.toggled(*selected)),
            )
            .icon(*icon)
            .accessibility_label(label.clone())
            .tooltip(label.clone())
            .selected(*selected)
            .disabled(!enabled)
            .on_click(cx.listener(move |this, _, window, cx| this.activate_tool(id, window, cx)));
            view_buttons.push(button);
        }
        let settings = self.current_curve_settings(cx);
        self.sync_curve_settings(settings.as_ref(), editable, window, cx);
        let curves = state.mode == TimelineDisplayMode::Curves;
        let curve_tools = div()
            .id("timeline-curve-tools")
            .test_support()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(compact::rem(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let curves_label = t!("timeline.curves");
        let curves_button =
            compact::header_button(compact::toggle(Button::new("timeline-view"), curves))
                .when(!compact_header, |b| {
                    b.child(
                        div()
                            .font_semibold()
                            .whitespace_nowrap()
                            .child(curves_label.clone()),
                    )
                })
                .when(compact_header, |b| {
                    b.icon(
                        gpui_kit::component::Icon::default()
                            .data(include_bytes!("../../../assets/icons/bezier-curve.svg")),
                    )
                    .tooltip(curves_label.clone())
                })
                .accessibility_label(curves_label)
                .disabled(!allowed);
        let curve_tools = if !compact_header {
            let overview_label = t!("timeline.overview");
            let overview_button = compact::header_button(compact::toggle(
                Button::new("timeline-view-overview"),
                !curves,
            ))
            .label(overview_label.clone().into_owned())
            .accessibility_label(overview_label)
            .role(Role::RadioButton)
            .disabled(!allowed)
            .on_click(cx.listener(|this, _, window, cx| {
                this.select_display_mode(TimelineDisplayMode::Overview, window, cx);
            }));
            let curves_button = curves_button
                .role(Role::RadioButton)
                .icon(
                    gpui_kit::component::Icon::default()
                        .data(include_bytes!("../../../assets/icons/bezier-curve.svg")),
                )
                .on_click(cx.listener(|this, _, window, cx| {
                    this.select_display_mode(TimelineDisplayMode::Curves, window, cx);
                }));
            curve_tools.child(compact::group(
                "timeline-display-modes",
                t!("timeline.view_group"),
                Axis::Horizontal,
                vec![overview_button, curves_button],
            ))
        } else {
            let next = if curves {
                TimelineDisplayMode::Overview
            } else {
                TimelineDisplayMode::Curves
            };
            curve_tools.child(
                curves_button.on_click(cx.listener(move |this, _, window, cx| {
                    this.select_display_mode(next, window, cx);
                })),
            )
        };
        let hide_flow = layout.is_some_and(|l| !l.looping);
        let curve_tools = curve_tools.when(!hide_flow, |d| {
            d.child(self.flow_button(layout.map_or(self.header_compact, |l| !l.captions), cx))
        });
        let mut right = div()
            .flex()
            .flex_shrink_0()
            .items_center()
            .gap(compact::rem(4.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some(layout) = layout {
            let context = owner.read(cx).editor.editing_context_token();
            let speed = owner.read(cx).editor.animation().map(|a| a.playback_speed);
            let weak = cx.weak_entity();
            let more = compact::header_button(Button::new("timeline-more"))
                .icon(IconName::Ellipsis)
                .accessibility_label(t!("timeline.more_tools").into_owned())
                .tooltip(t!("timeline.more_tools"))
                .disabled(!allowed)
                .dropdown_menu(move |mut menu, window, cx| {
                    menu = compact::menu(menu)
                        .item(Self::curve_settings_menu_item(
                            weak.clone(),
                            CurvePopoverTarget::Header,
                            window,
                            cx,
                        ))
                        .separator();
                    if hide_flow {
                        let panel = weak.clone();
                        menu = menu.item(
                            PopupMenuItem::new(t!("timeline.flow_title").into_owned())
                                .icon(IconName::GitBranch)
                                .on_click(move |_, _, cx| {
                                    let _ = panel.update(cx, |this, cx| {
                                        this.change_view(|v| v.connections = true, cx)
                                    });
                                }),
                        );
                    }
                    for (id, icon, label, selected, enabled) in &actions {
                        if layout.speed && matches!(*id, "timeline-snap" | "timeline-fit") {
                            continue;
                        }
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
                            .icon(*icon)
                            .checked(*selected)
                            .disabled(!enabled)
                            .on_click(move |_, window, cx| {
                                let _ = tool_panel
                                    .update(cx, |this, cx| this.activate_tool(id, window, cx));
                            }),
                        );
                    }
                    {
                        for (id, label, command) in [
                            ("timeline-menu-start", t!("timeline.jump_start"), "start"),
                            (
                                "timeline-menu-previous-key",
                                t!("timeline.previous_key"),
                                "previous",
                            ),
                            ("timeline-menu-next-key", t!("timeline.next_key"), "next"),
                            ("timeline-menu-end", t!("timeline.jump_end"), "end"),
                            (
                                "timeline-menu-animation-preview-loop",
                                t!("timeline.loop_playback"),
                                "loop",
                            ),
                        ] {
                            if (layout.keys && matches!(command, "previous" | "next"))
                                || (layout.looping && command == "loop")
                            {
                                continue;
                            }
                            let weak = weak.clone();
                            let label = label.into_owned();
                            menu = menu.item(
                                PopupMenuItem::element(move |_, _| {
                                    div().id(id).test_support().child(label.clone())
                                })
                                .checked(command == "loop" && looping)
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
                    if !layout.speed
                        && let (Some(context), Some(speed)) = (context, speed)
                    {
                        let panel = weak.clone();
                        menu = menu.submenu(
                            t!("timeline.playback_speed"),
                            window,
                            cx,
                            move |mut m, _, _| {
                                for value in playback_speed::CHOICES {
                                    let panel = panel.clone();
                                    m = m.item(
                                        PopupMenuItem::new(format!("{value}×"))
                                            .checked(value == speed)
                                            .on_click(move |_, window, cx| {
                                                _ = panel.update(cx, |this, cx| {
                                                    this.choose_speed(context, value, window, cx)
                                                });
                                            }),
                                    );
                                }
                                m
                            },
                        );
                    }
                    menu
                });
            right = right.child(self.curve_settings_popup(
                more,
                settings,
                CurvePopoverTarget::Header,
                window,
                cx,
            ));
        }
        if !view_buttons.is_empty() {
            right = right.child(compact::group(
                "timeline-view-tools",
                t!("timeline.view_group"),
                Axis::Horizontal,
                view_buttons,
            ));
        }
        (
            super::add::tool_group()
                .child(curve_tools)
                .children(add)
                .into_any_element(),
            Some(right.into_any_element()),
        )
    }

    fn select_display_mode(
        &mut self,
        mode: TimelineDisplayMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(window, cx) {
            return;
        }
        let Some(owner) = self.owner.upgrade() else {
            return;
        };
        if owner
            .read(cx)
            .editor
            .function_view_state()
            .unwrap_or(&self.view)
            .mode
            == mode
        {
            return;
        }
        self.finish_number(cx);
        self.close_curve_settings(window, cx);
        window.focus(&self.focus, cx);
        self.change_view(|view| view.mode = mode, cx);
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
            "loop" => {
                _ = self.owner.update(cx, |owner, cx| {
                    let Some(document) = owner.editor.active_id() else {
                        return;
                    };
                    let Some(animation) = owner.editor.animation() else {
                        return;
                    };
                    let result = owner
                        .editor
                        .set_animation_preview_loop(document, !animation.preview_loop);
                    owner.presentation.animation_anchor = None;
                    owner.complete_edit(result, cx);
                });
            }
            "timeline-pan" => {
                self.cancel(window, cx);
                self.pan_tool = !self.pan_tool;
            }
            "timeline-snap" => self.change_view(|view| view.snap = !view.snap, cx),
            "timeline-fit" => self.fit(cx),
            "timeline-seconds" => self.seconds = !self.seconds,
            "timeline-normalized" => {
                self.change_view(|view| view.normalized = !view.normalized, cx)
            }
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
                TimelineRowId::Channel(channel) => editor.animation().is_some_and(|a| {
                    a.selection.inspected_field.as_ref() == Some(channel)
                        || matches!(channel, TimelineChannelId::Property(StateProperty::Parameter { parameter: id }) if a.inspected_parameter() == Some(id.as_str()))
                }),
                _ => false,
            }
        });
        let selected = state.channels.contains(&id) || related;
        let channel = row.channel.clone();
        let focused = state.mode == TimelineDisplayMode::Curves
            && channel.is_some()
            && channel.as_ref() == axis_reference;
        let unkeyed = matches!(id, TimelineRowId::Object(_)) && row.summary.is_empty();
        let group = row.channel.is_none() && row.id != TimelineRowId::Events && !unkeyed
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
            .pr_1()
            .border_b_1()
            .border_color(cx.theme().border.opacity(0.4))
            .when(selected, |e| e.bg(cx.theme().primary.opacity(0.18)));
        let indent = row.depth as f32 * 12.;
        let preview = self.clip_column(
            format!("{id:?}"),
            &name,
            projection.preview_items(&row.id).cloned(),
            cx,
        );
        let muted = preview.as_ref().is_some_and(|(_, excluded)| *excluded);
        element = match preview {
            Some((column, _)) => element.child(column.mr(compact::rem(indent))),
            None => element.pl(compact::rem(6. + indent)),
        };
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
        let label = div()
            .when(muted, |label| label.opacity(0.45))
            .min_w_0()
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
            .child(name);
        let label = match &row.id {
            TimelineRowId::Object(object) => div()
                .flex()
                .items_center()
                .gap_1()
                .child(object_reference::prefix(object.kind))
                .child(label)
                .when(unkeyed, |label| {
                    label.child(
                        div()
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("timeline.object_no_keys")),
                    )
                }),
            _ => label,
        };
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
                    let additive =
                        event.modifiers.shift || crate::settings::primary_modifier(event.modifiers);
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
                                        .and_then(|a| a.selection.inspected_field.as_ref())
                                        .and_then(|c| c.object()),
                                }
                            {
                                owner.reveal_visible_object(document, &object, window, cx);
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
            .child(label);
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
            if (row.track_id.is_some() || channel.tracks.len() <= 1)
                && let Some(owner) = self.owner.upgrade()
            {
                let blocked = !self.editable(window, cx);
                let editor = &owner.read(cx).editor;
                let source = row.track_id.as_deref();
                let reason = editor
                    .toggle_motion_key(&channel.id, source)
                    .err()
                    .map(|error| error.to_string());
                if channel.id.has_scalar_value() {
                    let value = projection
                        .raw_value(&channel.id, source, time)
                        .unwrap_or(channel.default_value);
                    let value_blocked = blocked
                        || editor
                            .motion_field_command_for_track(&channel.id, source, Some(value))
                            .is_err();
                    element = element.child(
                        div().w(compact::rem(62.)).flex_shrink_0().child(
                            self.number(
                                values::Field::RowValue(row.id.clone()),
                                value as f64,
                                channel
                                    .input_range()
                                    .map(|(a, b)| (a as f64, b as f64))
                                    .unwrap_or((-1e9, 1e9)),
                                value_blocked,
                                window,
                                cx,
                            ),
                        ),
                    );
                }
                let editor = &owner.read(cx).editor;
                if let TimelineChannelId::Property(StateProperty::WarpPoints { deformer }) =
                    &channel.id
                    && let Some(target) = editor.inspection_context_token()
                    && let Some(document) = editor.active_id()
                    && let Some(model) = editor.call_curve_model()
                    && let Some(warp) = model.transform(deformer).and_then(|t| t.warp())
                {
                    let addr = calls::Address {
                        parameter_source: None,
                        target,
                        document,
                        revision: model.content_id(),
                        view: projection.context.clone().into(),
                        at: time as f32,
                    };
                    let owner = self.owner.clone();
                    let deformer = deformer.clone();
                    let title = channel.name.clone();
                    let hint = t!(
                        "timeline.warp_offset",
                        rows = warp.rows,
                        columns = warp.columns
                    )
                    .into_owned();
                    element = element.child(
                        Button::new(SharedString::from(format!("timeline-warp-{deformer}")))
                            .ghost()
                            .xsmall()
                            .label("ΔXY")
                            .tooltip(hint.clone())
                            .disabled(blocked || !channel.editable)
                            .on_click(move |_, w, cx| {
                                let deformer = deformer.clone();
                                calls::confirm_action(
                                    owner.clone(),
                                    addr.clone(),
                                    title.clone(),
                                    hint.clone(),
                                    calls::Field::Name("0 0 0 0".into()),
                                    move |editor, document, text| {
                                        let input = text.split_whitespace().collect::<Vec<_>>();
                                        let [row, column, x, y] = input.as_slice() else {
                                            anyhow::bail!("Expected row, column, ΔX and ΔY")
                                        };
                                        editor.execute_timeline(
                                            document,
                                            zipzi_editor_core::TimelineCommand::WriteWarpPoint {
                                                deformer: deformer.clone(),
                                                row: row.parse()?,
                                                column: column.parse()?,
                                                offset: zipzi_core::Vec2::new(
                                                    x.parse()?,
                                                    y.parse()?,
                                                ),
                                            },
                                        )
                                    },
                                    w,
                                    cx,
                                )
                            }),
                    );
                }
                let mark = KeyframeMark::from(
                    owner
                        .read(cx)
                        .editor
                        .motion_field_key_at_head_for_track(&channel.id, source),
                );
                // The shortcut fixture authors a single rotation channel in an empty
                // motion. Stamp the paint of the keyed row, not the key event itself.
                #[cfg(feature = "benchmark")]
                if mark == KeyframeMark::AtPlayhead
                    && gpui_kit::frame_trace::enabled()
                    && matches!(
                        &channel.id,
                        TimelineChannelId::Property(StateProperty::Bone {
                            channel: zipzi_core::skeleton::BoneChannel::Rotation,
                            ..
                        })
                    )
                {
                    let time_us = (time * 1e6).round() as u64;
                    element = element.child(
                        canvas(
                            |_, _, _| (),
                            move |_, _, _, _| {
                                gpui_kit::frame_trace::emit(
                                    gpui_kit::frame_trace::next_id(),
                                    "keyed_row_paint",
                                    &[("time_us", time_us)],
                                );
                            },
                        )
                        .absolute()
                        .size(px(1.)),
                    );
                }
                // Retain just the command target, not the row's entire key list.
                let channel = channel.id.clone();
                let track_id = row.track_id.clone();
                element = element.child(
                    mark.button(
                        SharedString::from(format!("timeline-insert-{:?}", row.id)),
                        blocked,
                        reason.as_deref(),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let Some(command) = this.owner.upgrade().and_then(|owner| {
                            owner
                                .read(cx)
                                .editor
                                .toggle_motion_key(&channel, track_id.as_deref())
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
        let track = row.track_id.as_ref().or_else(|| {
            let channel = projection.channel(row.channel.as_ref()?)?;
            let [id] = channel.tracks.as_slice() else {
                return None;
            };
            Some(id)
        });
        if let Some(track) = track
            && let Some(target) = self.target(cx)
        {
            let owner = self.owner.clone();
            let object = zipzi_editor_core::ObjectRef::new(
                zipzi_editor_core::ObjectKind::MotionTrack,
                track,
            );
            return element
                .context_menu(move |menu, window, cx| {
                    let Some(entity) = owner.upgrade() else {
                        return menu;
                    };
                    if window.has_active_dialog(cx) {
                        return menu;
                    }
                    let editor = &entity.read(cx).editor;
                    if editor.active_id() != Some(target.document)
                        || !editor
                            .animation()
                            .and_then(|a| a.motion.as_ref())
                            .is_some_and(|m| m.clip_id == target.clip)
                    {
                        return menu;
                    }
                    crate::authoring::object_clipboard::append_menu(
                        compact::menu(menu),
                        &entity,
                        target.document,
                        &object,
                        cx,
                    )
                })
                .into_any_element();
        }
        element.into_any_element()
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
