//! Modeling uses the same Timeline dock and the parameter panel's preview owner.
//! Only the horizontal domain and key writer differ from a motion timeline.
mod grid_actions;
use super::*;
use crate::panels::parameters::track::source_key_marker;
use crate::ui::keyframe_mark::KeyframeMark;
use gpui_kit::base::StyledExt as _;

use zipzi_editor_core::{EditorCommand, PanelKind, ParameterPreviewInput, ParameterTimeline};

impl EditorView {
    pub(crate) fn show_parameter_axis(
        &mut self,
        document: DocumentId,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.editor.active_id() != Some(document)
            || self.modal
            || !self.prepare_property_inputs(document, window, cx)
        {
            return;
        }

        let result = self
            .editor
            .execute_for(document, EditorCommand::OpenParameterTimeline(id.into()));
        if result.is_ok() {
            self.show_panel(PanelKind::FunctionEditor, window, cx);
        }
        self.complete_edit(result, cx);
    }

    fn open_parameter_key_source(
        &mut self,
        document: DocumentId,
        parameter: &str,
        definition: &str,
        input: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.modal
            || self.editor.active_id() != Some(document)
            || !self.prepare_property_inputs(document, window, cx)
        {
            return;
        }
        let Some(visuals) = self.editor.workspace_parameter_visuals() else {
            return;
        };
        let Some(&value) = visuals
            .get(parameter)
            .and_then(|v| {
                v.function_sources
                    .iter()
                    .find(|s| s.definition == definition && s.input == input)
            })
            .and_then(|s| s.values.first())
        else {
            return;
        };
        let result = self
            .editor
            .open_property_definition(document, definition)
            .and_then(|()| self.editor.set_function_input(document, input, value, true));
        if result.is_ok() {
            self.show_panel(zipzi_editor_core::PanelKind::FunctionEditor, window, cx);
        }
        self.complete_edit(result, cx);
    }
}

pub(super) enum ParameterReview {
    Table {
        source: zipzi_editor_core::ParameterTimelineSource,
        search: String,
        summary: String,
        plan: zipzi_editor_core::EditPreview<zipzi_editor_core::FunctionTarget>,
    },
    Shared {
        summary: String,
        plan: zipzi_editor_core::SamplePlan,
    },
    Sampling(super::sampling::Sampling),
    Grid(zipzi_editor_core::GridSampleRemoval),
    Disconnect {
        source: zipzi_editor_core::ParameterTimelineSource,
        row: zipzi_editor_core::ParameterRowId,
        label: String,
        plan: zipzi_editor_core::EditPreview<zipzi_editor_core::FunctionTarget>,
    },
}

pub(super) struct AxisDrag {
    input: Option<ParameterPreviewInput>,
    binding: zipzi_editor_core::TimelineBinding,
    context: zipzi_editor_core::EditingContextToken,
    axis: zipzi_editor_core::FunctionView,
    range: (f64, f64),
    last: f32,
    start: f32,
    bounds: Bounds<Pixels>,
}

impl FunctionEditor {
    pub(super) fn character_channels(
        &mut self,
        channels: &mut Channels,
        document: DocumentId,
        view: &Arc<ParameterTimeline>,
        cx: &mut Context<Self>,
    ) {
        let axis = &view.context.axis;
        // Only show a readout when the edit position can differ from the input.
        if view.linked_preview || view.isolated || view.evaluated_cursor != view.cursor {
            let decimals = match axis.domain {
                zipzi_core::function::Domain::Control(d) => d.decimal_places as usize,
                _ => 2,
            };
            let display = |value: f32| {
                let mut text = format!("{value:.decimals$}");
                while text.ends_with('0')
                    && text.split_once('.').is_some_and(|(_, frac)| frac.len() > 2)
                {
                    text.pop();
                }
                text
            };
            let label = if view.evaluated_cursor != view.cursor {
                format!(
                    "{}   {} {} · {} {}",
                    axis.name,
                    t!("timeline.edit_coordinate"),
                    display(view.cursor),
                    t!("timeline.evaluated_coordinate"),
                    display(view.evaluated_cursor)
                )
            } else if view.linked_preview {
                format!(
                    "{}   {} → {}",
                    axis.name,
                    display(view.input_cursor),
                    display(view.cursor)
                )
            } else {
                format!(
                    "{}   {} = {}",
                    if view.isolated {
                        t!("timeline.shape_coordinate")
                    } else {
                        t!("timeline.axis_readout")
                    },
                    axis.name,
                    display(view.cursor)
                )
            };

            let mut bar = super::add::tool_group().child(
                div()
                    .id("function-input-readout")
                    .test_support()
                    .font_semibold()
                    .text_color(cx.theme().primary)
                    .child(label),
            );
            if view.linked_preview || view.isolated {
                for (linked, id, label) in [
                    (false, "axis-shape", t!("timeline.edit_shape")),
                    (true, "axis-linked", t!("timeline.linked_preview")),
                ] {
                    let owner = self.owner.clone();
                    let axis_id = axis.id.clone();
                    bar = bar.child(
                        compact::header_button(Button::new(id))
                            .label(label)
                            .selected(view.linked_preview == linked)
                            .on_click(move |_, w, cx| {
                                _ = owner.update(cx, |o, cx| {
                                    if o.editor.active_id() == Some(document)
                                        && o.editor
                                            .document()
                                            .and_then(|d| d.parameter_timeline())
                                            .is_some_and(|v| {
                                                v.context.axis.id == axis_id
                                                    && v.linked_preview != linked
                                            })
                                        && o.prepare_property_inputs(document, w, cx)
                                    {
                                        let r = o.editor.set_linked_preview(document, linked);
                                        o.complete_edit(r, cx);
                                    }
                                });
                            }),
                    );
                }
            }
            channels.tool(bar);
        }
        let locks = self.owner.upgrade().and_then(|owner| {
            owner
                .read(cx)
                .editor
                .document()
                .map(|doc| doc.object_state_index())
        });
        let locked = |n: usize| {
            let row = &view.rows[n];
            locks.as_ref().is_some_and(|index| {
                index.is_locked(&row.target) || index.is_locked(&row.binding_ref())
            })
        };
        let shared = |n: usize| {
            let row = &view.rows[n];
            row.kind != zipzi_editor_core::ParameterGridKind::Ordinary && row.extracted
        };
        let filter = self.view.parameter_filter();
        let visible_grid = |i: usize| filter.visible(&view.rows[i].target, &view.rows[i].label);
        let removal = || {
            view.removal_at_cursor().filter(|plan| {
                plan.changes()
                    .iter()
                    .all(|row| channels.matches(&row.label))
                    && !(0..view.rows.len())
                        .any(|i| view.row_selected(i) && (locked(i) || !visible_grid(i)))
            })
        };
        if self
            .parameter_review
            .as_deref()
            .is_some_and(|review| match review {
                ParameterReview::Table { source, search, .. } => {
                    *source != view.source() || self.view.search != *search
                }
                ParameterReview::Shared { plan, .. } => plan.source != view.source(),
                ParameterReview::Sampling(s) => s.source != view.source(),
                ParameterReview::Grid(plan) => Some(plan) != removal().as_ref(),
                ParameterReview::Disconnect {
                    source, row, label, ..
                } => {
                    *source != view.source()
                        || !channels.matches(label)
                        || view.row_target(row).is_none()
                }
            })
        {
            self.parameter_review = None;
        }
        self.control_rows(channels, document, view, cx);
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let Some(doc) = host.read(cx).editor.document() else {
            return;
        };
        let model = doc.skeletal_document();
        let Some(at) = self.sample_address(document, view, cx) else {
            return;
        };
        for group in view.groups.iter() {
            if self.parameter_group(channels, group, &model, &at, view, cx) {
                self.parameter_grids(
                    channels,
                    &model,
                    &at,
                    view,
                    &group.grids,
                    &locked,
                    &shared,
                    cx,
                );
            }
        }
        self.shared_rows(channels, document, view, cx);
        self.function_source_rows(channels, document, &axis.id, cx);
    }

    fn parameter_grids(
        &self,
        channels: &mut Channels,
        model: &zipzi_core::state::DocumentState,
        at: &calls::Address,
        view: &Arc<ParameterTimeline>,
        indices: &[usize],
        locked: impl Fn(usize) -> bool,
        shared: impl Fn(usize) -> bool,
        cx: &mut Context<Self>,
    ) {
        let document = at.document;
        let range = self.view.time_range;
        let fraction = move |v: f32| drawing::time_x(v.into(), range, 1.);
        let cursor = view.cursor;
        let panel = cx.weak_entity();
        for &n in indices {
            let row = &view.rows[n];
            channels.track_with(&row.label, ROW, |_| {
                let selected = view.row_selected(n);
                let bg = if selected {
                    cx.theme().primary.opacity(0.16)
                } else {
                    cx.theme().background
                };
                let interpolated = view.interpolated_slice(n);
                let points = view.clone();
                let click = panel.clone();
                let target = zipzi_editor_core::ParameterRowId::Grid(row.binding.clone());
                let samples = view.clone();
                let stored = view.has_keyform(n);
                let row_locked = locked(n);
                let removable = !row_locked && !view.linked_preview && row.can_remove_sample();
                let hint = if view.linked_preview {
                    t!("timeline.keyform_linked_hint").into_owned()
                } else if row_locked {
                    t!("editor.object_locked").into_owned()
                } else if shared(n) {
                    t!("timeline.shared_grid").into_owned()
                } else if stored && removable {
                    t!("timeline.remove_sample").into_owned()
                } else if stored {
                    t!("editor.stored_keyform").into_owned()
                } else {
                    crate::keybindings::with_shortcut(
                        zipzi_editor_core::CommandId::TimelineKeySelection,
                        &t!("parameter.add_keyform"),
                        cx,
                    )
                };
                let source = view.source();
                let key_panel = panel.clone();
                let owner = self.owner.clone();
                let key = KeyframeMark::from(Some(stored))
                    .labeled_button(
                        SharedString::from(format!("axis-key-{}", row.binding)),
                        (stored && !removable) || view.linked_preview || row_locked || shared(n),
                        hint,
                        None,
                    )
                    .on_click(move |_, w, cx| {
                        // Settle other controls before borrowing the timeline, since
                        // input capture cancellation also visits this panel.
                        if let Ok(true) = owner.update(cx, |o, cx| {
                            o.editor.active_id() == Some(document)
                                && o.prepare_property_inputs(document, w, cx)
                        }) {
                            let _ = key_panel.update(cx, |this, cx| {
                                if stored {
                                    this.review_sample_removal(document, source, n, cursor, w, cx);
                                } else {
                                    this.insert_cell(Some((source, n)), w, cx);
                                }
                            });
                        }
                    });
                let disabled = row_locked || view.linked_preview;
                let choice = self.step_button(row, model, at, disabled);
                let scalar = view
                    .stored_scalar(model, n)
                    .map(|scalar| self.scalar_button(row, scalar, at, disabled || row.extracted));
                let rejoin = matches!(row.kind, zipzi_editor_core::ParameterGridKind::Column(_))
                    .then(|| {
                        let compatible = row.can_rejoin;
                        let owner = self.owner.clone();
                        let application = row.binding.clone();
                        Button::new(SharedString::from(format!("column-rejoin-{application}")))
                            .ghost()
                            .xsmall()
                            .icon(IconName::Link)
                            .tooltip(if compatible {
                                t!("timeline.rejoin_column")
                            } else {
                                t!("timeline.incompatible_layout")
                            })
                            .disabled(!compatible || disabled || row.extracted)
                            .on_click(move |_, w, cx| {
                                let _ = owner.update(cx, |o, cx| {
                                    let edit = zipzi_core::function::FunctionEdit::RejoinColumn {
                                        binding: None,
                                        application: application.clone(),
                                    };
                                    let Some(plan) =
                                        o.plan_grid_edit(document, source, edit, w, cx)
                                    else {
                                        return;
                                    };
                                    let result =
                                        o.editor.execute_function(document, &plan).map(|_| ());
                                    o.complete_edit(result, cx);
                                });
                            })
                    });
                let disconnect = row.disconnect().map(|edit| {
                    let owner = self.owner.clone();
                    let panel = panel.clone();
                    let id = row.binding.clone();
                    let label = row.label.clone();
                    Button::new(SharedString::from(format!("deform-disconnect-{id}")))
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .tooltip(t!("timeline.disconnect_application"))
                        .disabled(disabled)
                        .on_click(move |_, w, cx| {
                            let Ok(Some(plan)) = owner.update(cx, |o, cx| {
                                o.plan_grid_edit(document, source, edit.clone(), w, cx)
                            }) else {
                                return;
                            };
                            let _ = panel.update(cx, |this, cx| {
                                this.dismiss_add(w, cx);
                                this.parameter_review =
                                    Some(Rc::new(ParameterReview::Disconnect {
                                        source,
                                        row: zipzi_editor_core::ParameterRowId::Grid(id.clone()),
                                        label: label.clone(),
                                        plan,
                                    }));
                                cx.notify();
                            });
                        })
                });
                let preview = self.parameter_column(
                    format!("axis-{}", row.binding),
                    &row.label,
                    source,
                    Arc::from([target.clone()]),
                    cx,
                );
                let field = if row.kind == zipzi_editor_core::ParameterGridKind::Ordinary
                    && row.target.kind != zipzi_editor_core::ObjectKind::Glue
                {
                    t!("timeline.ordinary_shape").into_owned()
                } else {
                    row.label
                        .rsplit_once(" · ")
                        .map_or(&row.label[..], |(_, field)| field)
                        .to_owned()
                };
                let mut item = PropertyRow::parameter(
                    &target,
                    track_icon::grid(&row.kind).text_color(self.track_color(&row.target, cx)),
                    field,
                    selected,
                    preview,
                );
                item.disclosure = self.shape_toggle(document, row, cx);
                if shared(n) {
                    item.actions.push(
                        div()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("timeline.shared_grid"))
                            .into_any_element(),
                    );
                }
                item.actions
                    .extend(self.glue_strength(document, view, n, row_locked, cx));
                item.actions.extend(choice);
                item.actions
                    .extend(scalar.map(IntoElement::into_any_element));
                item.actions
                    .extend(rejoin.map(IntoElement::into_any_element));
                item.actions
                    .extend(disconnect.map(IntoElement::into_any_element));
                item.key = Some(key);
                let linked_preview = view.linked_preview;
                let ruler = self.ruler.clone();
                let hit = move |x: Pixels, cx: &App| {
                    let bounds = ruler.get();
                    let row = &samples.rows[n];
                    row.axes[row.horizontal]
                        .samples
                        .iter()
                        .map(|s| {
                            let dist =
                                (bounds.left() + bounds.size.width * fraction(s.value) - x).abs();
                            (dist, s.value)
                        })
                        .filter(|(dx, _)| *dx <= compact::scaled(6., cx))
                        .min_by(|a, b| a.0.cmp(&b.0))
                        .map(|s| s.1)
                };
                let left_hit = hit.clone();
                let input_axis = view.context.clone();
                let select = move |event: &MouseDownEvent, w: &mut Window, cx: &mut App| {
                    let _ = click.update(cx, |this, cx| {
                        w.focus(&this.focus, cx);
                        let bounds = this.ruler.get();
                        let in_plot =
                            event.position.x >= bounds.left() && bounds.size.width > px(0.);
                        let hit = if in_plot {
                            left_hit(event.position.x, cx)
                        } else {
                            None
                        };
                        let value = hit.or_else(|| {
                            (in_plot && !input::extend_selection(event)).then(|| {
                                input_axis.drag_coordinate(
                                    drawing::x_time(
                                        (event.position.x - bounds.left()).as_f32(),
                                        range,
                                        bounds.size.width.as_f32(),
                                    ),
                                    false,
                                )
                            })
                        });
                        let mut insert = false;
                        let _ = this.owner.update(cx, |owner, cx| {
                            if let Some(b) = owner.editor.timeline_binding(this.id) {
                                owner.editor.set_call_key_selection(b, None);
                            }
                            let result = owner
                                .editor
                                .select_parameter_row(
                                    document,
                                    source,
                                    target.clone(),
                                    input::extend_selection(event),
                                )
                                .and_then(|()| {
                                    if let Some(value) = value {
                                        if !linked_preview {
                                            owner.editor.locate_function_input(document, value)?;
                                        }
                                    }
                                    Ok(())
                                });
                            insert = result.is_ok()
                                && in_plot
                                && hit.is_none()
                                && !disabled
                                && !input::extend_selection(event)
                                && event.click_count == 2;
                            owner.complete_edit(result, cx);
                        });
                        if insert {
                            this.key_cell(w, cx);
                        }
                        cx.notify();
                    });
                };
                let line = item.render(self.view.mode, cx, select.clone());
                // Context menus build on a deferred frame. Capture the hit before
                // the pointer can move to a different sample.
                let pressed = Rc::new(Cell::new(None));
                let menu_hit = pressed.clone();
                let menu_panel = panel.clone();
                let menu_owner = self.owner.clone();
                let axis = view.context.axis.name.clone();

                let plot = div()
                    .id(SharedString::from(format!("axis-plot-{}", row.binding)))
                    .test_support()
                    .relative()
                    .overflow_hidden()
                    .flex_1()
                    .h_full()
                    .bg(bg)
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, window, cx| {
                                drawing::paint_grid(b, range, 1., false, window, cx);
                                drawing::paint_head(
                                    b,
                                    range,
                                    cursor,
                                    None,
                                    cx.theme().primary,
                                    window,
                                );
                                if points.linked_preview {
                                    let p = point(
                                        b.left() + b.size.width * fraction(points.input_cursor),
                                        b.center().y,
                                    );
                                    let r = compact::scaled(5., cx).as_f32();
                                    drawing::diamond(window, p, r, cx.theme().primary);
                                    drawing::diamond(window, p, r * 0.7, cx.theme().background);
                                }
                                let row = &points.rows[n];
                                let markers = drawing::KeyMarkers::new(cx);
                                for s in &row.axes[row.horizontal].samples {
                                    let x = b.left() + b.size.width * fraction(s.value);
                                    let p = point(x, b.center().y);
                                    markers.sample(
                                        window,
                                        p,
                                        selected && stored && s.value == cursor,
                                        interpolated,
                                    );
                                }
                            },
                        )
                        .absolute()
                        .inset_0()
                        .size_full(),
                    )
                    .on_mouse_down(MouseButton::Left, select)
                    .on_mouse_down(MouseButton::Right, move |event, _, cx| {
                        pressed.set(hit(event.position.x, cx));
                    })
                    .context_menu(move |menu, _, _| {
                        let Some(value) = menu_hit.take() else {
                            return menu;
                        };
                        let panel = menu_panel.clone();
                        let owner = menu_owner.clone();
                        let label =
                            format!("{} {} = {}…", t!("timeline.remove_sample"), axis, value);
                        compact::menu(menu).item(
                            PopupMenuItem::new(label).disabled(!removable).on_click(
                                move |_, w, cx| {
                                    // Settling inputs can cancel a capture on this panel.
                                    if !matches!(
                                        owner.update(cx, |o, cx| o.editor.active_id()
                                            == Some(document)
                                            && o.prepare_property_inputs(document, w, cx)),
                                        Ok(true)
                                    ) {
                                        return;
                                    }
                                    _ = panel.update(cx, |this, cx| {
                                        this.review_sample_removal(
                                            document, source, n, value, w, cx,
                                        )
                                    });
                                },
                            ),
                        )
                    });
                (line.into_any_element(), plot.into_any_element())
            });
            self.shape_members(channels, document, view, n, locked(n), cx);
        }
    }

    // Keep a multi-row selection only when the clicked sample belongs to it.
    // Opening or dismissing the menu alone never changes the current coordinate.
    fn review_sample_removal(
        &mut self,
        document: DocumentId,
        source: zipzi_editor_core::ParameterTimelineSource,
        index: usize,
        value: f32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.allowed(w, cx) || self.interaction.is_some() || self.axis_drag.is_some() {
            return;
        }
        let Ok(Some(plan)) = self.owner.update(cx, |o, cx| {
            if o.editor.active_id() != Some(document) {
                return None;
            }
            let view = o.editor.document()?.parameter_timeline()?;
            if view.source() != source || view.linked_preview {
                return None;
            }
            let row = view.rows.get(index)?;
            let result = (|| -> anyhow::Result<()> {
                if !view.row_selected(index) {
                    o.editor.select_parameter_row(
                        document,
                        source,
                        zipzi_editor_core::ParameterRowId::Grid(row.binding.clone()),
                        false,
                    )?;
                }
                if view.cursor != value {
                    o.editor.locate_function_input(document, value)?;
                }
                Ok(())
            })();
            let ok = result.is_ok();
            o.complete_edit(result, cx);
            if !ok {
                return None;
            }
            let current = o.editor.document()?.parameter_timeline()?;
            if current.cursor != value || !current.row_selected(index) {
                return None;
            }
            current.removal_at_cursor()
        }) else {
            return;
        };
        self.dismiss_add(w, cx);
        self.parameter_review = Some(Rc::new(ParameterReview::Grid(plan)));
        w.focus(&self.focus, cx);
        cx.notify();
    }

    // These are references, not local tracks. They never enter row selection,
    // K, Delete, or the parameter curve editor.
    fn function_source_rows(
        &self,
        channels: &mut Channels,
        document: DocumentId,
        parameter: &str,
        cx: &App,
    ) {
        if channels.inspector {
            return;
        }
        let Some(visuals) = self
            .owner
            .upgrade()
            .and_then(|o| o.read(cx).editor.workspace_parameter_visuals())
        else {
            return;
        };
        let Some(visual) = visuals.get(parameter) else {
            return;
        };
        for source in &visual.function_sources {
            let host = self.owner.clone();
            let axis = parameter.to_owned();
            let definition = source.definition.clone();
            let input = source.input.clone();
            let label = format!("{} ({})", source.label, source.targets.len());
            let tip = format!("{}\n{}", label, source.targets.join("\n"));
            let id = format!("source-axis-{}-{}", source.definition, source.input);
            let controls = div()
                .flex()
                .items_center()
                .size_full()
                .text_xs()
                .gap_1()
                .child(clip_preview::column(cx))
                .child(
                    action_button(
                        Button::new(SharedString::from(id.clone())),
                        IconName::GitBranch,
                    )
                    .tooltip(t!("timeline.open_source_hint"))
                    .on_click(move |_, w, cx| {
                        let _ = host.update(cx, |o, cx| {
                            o.open_parameter_key_source(document, &axis, &definition, &input, w, cx)
                        });
                    }),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-label")))
                        .min_w_0()
                        .truncate()
                        .tooltip(move |w, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(w, cx)
                        })
                        .child(label.clone()),
                );
            channels.track(&label, controls, || {
                let mut plot = div().relative().flex_1().h_full().overflow_hidden();
                for &at in &source.values {
                    let x = drawing::time_x(at.into(), self.view.time_range, 1.);
                    if !(0.0..=1.).contains(&x) {
                        continue;
                    }
                    plot = plot.child(
                        div()
                            .id(SharedString::from(format!("{id}-{at}")))
                            .test_support()
                            .absolute()
                            .left(relative(x))
                            .top_0()
                            .h_full()
                            .w(compact::rem(16.))
                            .ml(compact::rem(-8.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(source_key_marker(div(), cx.theme())),
                    );
                }
                plot.into_any_element()
            });
        }
    }

    pub(super) fn input_ruler(
        &self,
        axis: &zipzi_editor_core::FunctionView,
        at: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let range = self.view.time_range;
        let scale = ports::scale(axis.axis.domain);
        let cache = self.scene.clone();
        let bounds = self.ruler.clone();
        let panel = cx.weak_entity();
        let owner = self.owner.clone();
        div()
            .id("parameter-ruler")
            .test_support()
            .relative()
            .w_full()
            .h(compact::rem(RULER))
            .overflow_hidden()
            .cursor_crosshair()
            .on_scroll(cx.listener(Self::wheel))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::start_pan))
            .on_prepaint(move |b, _, _| bounds.set(b))
            .on_mouse_down(MouseButton::Left, move |event: &MouseDownEvent, w, cx| {
                if w.has_active_dialog(cx) {
                    return;
                }
                // Preparing inputs may finish a capture on this very panel.
                let ready = owner.update(cx, |o, cx| {
                    o.editor
                        .active_id()
                        .is_some_and(|id| o.prepare_property_inputs(id, w, cx))
                });
                if matches!(ready, Ok(true)) {
                    let _ = panel.update(cx, |this, cx| this.begin_input_at(event.position, w, cx));
                }
            })
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        drawing::paint_ruler(
                            &mut cache.borrow_mut(),
                            bounds,
                            scale,
                            range,
                            at,
                            false,
                            w,
                            cx,
                        );
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }

    pub(super) fn begin_input_at(
        &mut self,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.numeric(cx) {
            self.begin_seek_at(pos, w, cx);
            return;
        }
        let bounds = self.ruler.get();
        if bounds.size.width <= px(0.) || !self.allowed(w, cx) || self.interaction.is_some() {
            return;
        }
        let Some(axis) = self.axis.clone() else {
            return;
        };
        let id = self.id;
        let Ok(Some((binding, context, input, start))) = self.owner.update(cx, |o, _| {
            let binding = o.editor.timeline_binding(id)?;
            let context = o.editor.editing_context_token()?;
            let p = o.editor.function_projection()?;
            if p.axis.as_ref() != Some(&axis) {
                return None;
            }
            let (input, start) = match p.channels {
                zipzi_editor_core::FunctionChannels::Character(view) => (
                    Some(o.editor.parameter_preview_input()?),
                    if view.isolated {
                        view.cursor
                    } else {
                        view.input_cursor
                    },
                ),
                zipzi_editor_core::FunctionChannels::Definition(_) => (None, p.cursor),
                _ => return None,
            };
            Some((binding, context, input, start))
        }) else {
            return;
        };
        w.focus(&self.focus, cx);
        self.axis_drag = Some(AxisDrag {
            binding,
            context,
            input,
            axis,
            start,
            last: start,
            range: self.view.time_range,
            bounds,
        });
        self.move_axis(pos, w, cx);
        cx.stop_propagation();
    }
    pub(super) fn move_axis(&mut self, pos: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = &self.axis_drag else { return };
        let x = drawing::x_time(
            (pos.x - drag.bounds.left()).as_f32(),
            drag.range,
            drag.bounds.size.width.as_f32(),
        );
        let value = drag.axis.drag_coordinate(x, false);
        if drag.last != value {
            self.apply_axis(value, w, cx);
        }
    }
    pub(super) fn cancel_axis_drag(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = &self.axis_drag
            && drag.last != drag.start
        {
            self.apply_axis(drag.start, w, cx);
        }
        self.axis_drag = None;
    }
    fn apply_axis(&mut self, value: f32, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.axis_drag.as_mut() else {
            return;
        };
        drag.last = value;
        if drag.input.is_none() {
            let valid = self.owner.update(cx, |o, cx| {
                if !o.editor.timeline_binding_valid(drag.binding)
                    || !o.editor.editing_context_token_valid(drag.context)
                    || !o
                        .editor
                        .definition_view()
                        .and_then(|v| v.axis_view())
                        .is_some_and(|(v, _)| v == drag.axis)
                {
                    return false;
                }
                let r = o.editor.locate_function_input(drag.binding.document, value);
                if let Err(e) = r {
                    o.complete_edit(Err(e), cx);
                    return false;
                }
                o.refresh_motion_candidate(crate::frame_trace::current_input(), cx);
                o.sync_animation_clock(cx);
                true
            });
            if !matches!(valid, Ok(true)) {
                self.axis_drag = None;
            }
            cx.notify();
            return;
        }
        let result = self.owner.update(cx, |o, cx| {
            let applied =
                o.editor
                    .apply_axis_input(drag.input.as_mut().unwrap(), &drag.axis.axis.id, value);
            let current = matches!(applied, Ok(true));
            if current || applied.is_err() {
                o.complete_preview_edit(applied.map(|_| ()), cx);
            }
            current.then(|| o.dock.as_ref().map(|d| d.parameters.clone()))
        });
        if let Ok(Some(panel)) = result {
            if let Some(panel) = panel {
                panel.update(cx, |p, cx| p.sync_with_editor(w, cx));
            }
        } else {
            self.axis_drag = None;
        }
    }

    pub(super) fn key_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.insert_cell(None, window, cx);
    }

    fn insert_cell(
        &mut self,
        clicked: Option<(zipzi_editor_core::ParameterTimelineSource, usize)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) || self.axis_drag.is_some() || self.interaction.is_some() {
            return;
        }
        let Some(target) = self.target(cx) else {
            return;
        };
        let document = target.document;
        window.focus(&self.focus, cx);
        let _ = self.owner.update(cx, |owner, cx| {
            if owner.editor.edit_target() != zipzi_editor_core::EditTarget::Character {
                return;
            }
            let Some(mut view) = owner.editor.document().and_then(|d| d.parameter_timeline())
            else {
                return;
            };
            if view.linked_preview {
                return;
            }
            if let Some((source, index)) = clicked {
                if view.source() != source || view.has_keyform(index) {
                    return;
                }
                owner.editor.set_call_key_selection(target.binding, None);
                if view.selected != Some(index) || view.selected_ids().len() != 1 {
                    if let Err(error) = owner.editor.select_parameter_row(
                        document,
                        view.source(),
                        zipzi_editor_core::ParameterRowId::Grid(view.rows[index].binding.clone()),
                        false,
                    ) {
                        owner.complete_edit(Err(error), cx);
                        return;
                    }
                    // Selecting the row changes the revision captured by a cell edit.
                    let Some(selected) =
                        owner.editor.document().and_then(|d| d.parameter_timeline())
                    else {
                        return;
                    };
                    if selected.selected != Some(index) {
                        return;
                    }
                    view = selected;
                }
            }
            match owner.editor.review_shared_keys(&view) {
                Ok(Some((summary, plan))) => {
                    self.parameter_review = Some(Rc::new(ParameterReview::Table {
                        source: view.source(),
                        search: self.view.search.clone(),
                        summary,
                        plan,
                    }));
                    cx.notify();
                    return;
                }
                Err(error) => {
                    owner.complete_edit(Err(error), cx);
                    return;
                }
                Ok(None) => {}
            }
            let result = owner.editor.key_parameter_rows(document, view.source());
            owner.complete_edit(result, cx);
        });
    }
}

impl FunctionEditor {
    pub(super) fn dismiss_parameter_review(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.add_panel.is_some() && self.parameter_review.is_some() {
            return self.dismiss_add(window, cx);
        }
        if self.parameter_review.take().is_none() {
            return false;
        }
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    pub(super) fn parameter_review_strip(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let plan = self.parameter_review.clone()?;
        let document = self.target(cx)?.document;
        let (summary, confirm) = match plan.as_ref() {
            ParameterReview::Sampling(s) => {
                return Some(self.sampling_strip(s, &plan, document, cx));
            }
            ParameterReview::Table { summary, .. } => (
                format!("{} · {}", t!("timeline.shared_grid"), summary),
                t!("timeline.apply_change"),
            ),
            ParameterReview::Shared { summary, .. } => {
                (summary.clone(), t!("timeline.apply_change"))
            }
            ParameterReview::Grid(plan) => {
                let changes = plan
                    .changes()
                    .iter()
                    .map(|row| format!("{}  {} → {}", row.label, row.before, row.after))
                    .collect::<Vec<_>>()
                    .join(" · ");
                let summary = format!(
                    "{} {} · {}",
                    t!("timeline.removed_shapes"),
                    plan.removed_count(),
                    changes
                );
                (summary, t!("timeline.confirm_removal"))
            }
            ParameterReview::Disconnect { label, .. } => (
                format!("{} · {}", label, t!("timeline.last_property_key")),
                t!("timeline.disconnect_application"),
            ),
        };
        Some(
            super::add::tool_group()
                .w_full()
                .px_2()
                .h(compact::rem(compact::DOCK_HEADER))
                .child(div().min_w_0().flex_1().truncate().child(summary.clone()))
                .child(
                    compact::header_button(Button::new("grid-remove-cancel"))
                        .label(t!("timeline.cancel_removal"))
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.dismiss_parameter_review(w, cx);
                        })),
                )
                .child(
                    compact::header_button(Button::new("grid-remove-confirm"))
                        .label(confirm)
                        .tooltip(summary)
                        .on_click(cx.listener(move |this, _, w, cx| {
                            if this.target(cx).is_none()
                                || (this.add_panel.is_none() && w.has_active_dialog(cx))
                                || !this
                                    .parameter_review
                                    .as_ref()
                                    .is_some_and(|p| Rc::ptr_eq(p, &plan))
                            {
                                return;
                            }
                            this.dismiss_parameter_review(w, cx);
                            let _ = this.owner.update(cx, |owner, cx| {
                                let result = match plan.as_ref() {
                                    ParameterReview::Table {
                                        source,
                                        search,
                                        plan,
                                        ..
                                    } => {
                                        if owner
                                            .editor
                                            .document()
                                            .and_then(|d| d.parameter_timeline())
                                            .is_none_or(|v| v.source() != *source)
                                            || *search != this.view.search
                                        {
                                            return;
                                        }
                                        owner.editor.execute_function(document, plan).map(|_| ())
                                    }
                                    ParameterReview::Shared { plan, .. } => {
                                        owner.editor.execute_parameter_sample(document, plan)
                                    }
                                    ParameterReview::Sampling(_) => return,
                                    ParameterReview::Grid(grid) => {
                                        owner.editor.remove_grid_sample(document, grid)
                                    }
                                    ParameterReview::Disconnect {
                                        source, row, plan, ..
                                    } => {
                                        let Some(view) = owner
                                            .editor
                                            .document()
                                            .and_then(|d| d.parameter_timeline())
                                        else {
                                            return;
                                        };
                                        if *source != view.source()
                                            || view.row_target(row).is_none()
                                        {
                                            return;
                                        }
                                        owner.editor.execute_function(document, plan).map(|_| ())
                                    }
                                };
                                owner.complete_edit(result, cx);
                            });
                        })),
                )
                .into_any_element(),
        )
    }
}
