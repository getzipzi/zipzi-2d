//! Modeling uses the same Timeline dock and the parameter panel's preview owner.
//! Only the horizontal domain and key writer differ from a motion timeline.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use zipzi_core::function::Domain;
use zipzi_editor_core::{
    EditorCommand, GridCellEdit, PanelKind, ParameterPreviewInput, ParameterTimeline, WorkspaceKind,
};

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
        if !self.editor.function_editor_enabled() {
            self.switch_workspace(WorkspaceKind::Modeling, window, cx);
        }
        let result = self
            .editor
            .execute_for(document, EditorCommand::OpenParameterTimeline(id.into()));
        if result.is_ok() {
            self.show_panel(PanelKind::AnimationTimeline, window, cx);
        }
        self.complete_edit(result, cx);
    }
}

pub(super) struct AxisDrag {
    input: ParameterPreviewInput,
    axis: String,
    start: f32,
    bounds: Bounds<Pixels>,
}

impl Timeline {
    pub(super) fn modeling(&self, cx: &App) -> bool {
        self.owner.upgrade().is_some_and(|o| {
            o.read(cx).editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling)
        })
    }

    fn parameter_view(&self, cx: &App) -> Option<(DocumentId, ParameterTimeline)> {
        let owner = self.owner.upgrade()?;
        let e = &owner.read(cx).editor;
        Some((e.active_id()?, e.document()?.parameter_timeline()?))
    }

    pub(super) fn axis_header(&self, _cx: &mut Context<Self>) -> AnyElement {
        let owner = self.owner.clone();
        div()
            .id("parameter-timeline-header")
            .test_support()
            .flex()
            .items_center()
            .gap_2()
            .child(t!("timeline.character"))
            .child(
                compact::header_button(Button::new("axis-back-motion"))
                    .label(t!("timeline.back_motion"))
                    .on_click(move |_, w, cx| {
                        let _ = owner.update(cx, |owner, cx| {
                            owner.switch_workspace(WorkspaceKind::Animation, w, cx)
                        });
                    }),
            )
            .into_any_element()
    }

    pub(super) fn axis_body(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some((document, view)) = self.parameter_view(cx) else {
            return div()
                .p_3()
                .child(t!("timeline.open_axis"))
                .into_any_element();
        };
        let Domain::Control(domain) = view.context.axis.domain else {
            unreachable!()
        };
        let view = Arc::new(view);
        let axis = &view.context.axis;
        let reading = if view.input_cursor != view.cursor {
            format!(
                "{}   →   {} {}",
                view.input_cursor,
                t!("timeline.control_applied"),
                view.cursor
            )
        } else {
            view.cursor.to_string()
        };
        let unified = self
            .owner
            .upgrade()
            .is_some_and(|o| o.read(cx).editor.function_editor_enabled());
        let label = if unified {
            format!("{} = {reading}", axis.name)
        } else {
            format!(
                "{}  ›  {}   {}",
                t!("timeline.character"),
                axis.name,
                reading
            )
        };
        let show_grid = !view.rows.is_empty();
        let show_bar = !unified || show_grid || !view.fixed_names.is_empty();
        let ruler_label = if show_bar {
            axis.name.clone()
        } else {
            label.clone()
        };
        let mut bar = div()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .h(compact::rem(30.))
            .flex_shrink_0()
            .child(div().text_color(cx.theme().primary).child(label));
        for (id, name) in &view.fixed_names {
            let value = view.context.fixed[id];
            let owner = self.owner.clone();
            let id = id.clone();
            bar = bar.child(
                compact::header_button(Button::new(SharedString::from(format!(
                    "axis-switch-{id}"
                ))))
                .label(format!("{}  {name} = {value}", t!("timeline.fixed")))
                .on_click(move |_, w, cx| {
                    let _ = owner.update(cx, |o, cx| o.show_parameter_axis(document, &id, w, cx));
                }),
            );
        }
        let selection = view.selected.and_then(|i| view.rows.get(i));
        if !unified || show_grid {
            bar = bar.child(div().flex_1()).child(
                compact::button(Button::new("grid-cell-key"))
                    .label(format!("{}  K", t!("timeline.keyform")))
                    .disabled(selection.is_none())
                    .on_click(cx.listener(|this, _, w, cx| this.key_cell(w, cx))),
            );
        }
        let width = self.item_column_width();
        let fraction = move |v: f32| {
            (v - domain.minimum) / (domain.maximum - domain.minimum).max(f32::MIN_POSITIVE)
        };
        let cursor = fraction(view.cursor);
        let ruler = self.ruler.clone();
        let weak = cx.weak_entity();
        let start = cx.weak_entity();
        let owner = self.owner.clone();
        let plot = div()
            .id("parameter-ruler")
            .test_support()
            .relative()
            .flex_1()
            .h_full()
            .cursor_crosshair()
            .on_mouse_down(
                MouseButton::Left,
                move |event: &MouseDownEvent, window, cx| {
                    if window.has_active_dialog(cx) {
                        return;
                    }
                    if let Ok(Some(input)) = owner.update(cx, |o, cx| {
                        if o.editor.active_id() != Some(document)
                            || !o.prepare_property_inputs(document, window, cx)
                        {
                            return None;
                        }
                        o.editor.parameter_preview_input()
                    }) {
                        let _ = start.update(cx, |this, cx| {
                            this.begin_axis_drag(input, event.position, window, cx)
                        });
                    }
                },
            )
            .child(
                canvas(
                    move |b, _, _| ruler.set(b),
                    move |_, _, window, _| {
                        let moving = weak.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture
                                && let Some(panel) = moving.upgrade()
                                && panel.read(cx).axis_drag.is_some()
                            {
                                panel.update(cx, |p, cx| {
                                    if event.pressed_button == Some(MouseButton::Left) {
                                        p.move_axis(event.position, w, cx);
                                    } else {
                                        p.cancel_axis_drag(w, cx);
                                    }
                                });
                            }
                        });
                        let release = weak.clone();
                        window.on_mouse_event(move |event: &MouseUpEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture
                                && event.button == MouseButton::Left
                                && let Some(panel) = release.upgrade()
                                && panel.read(cx).axis_drag.is_some()
                            {
                                panel.update(cx, |p, cx| {
                                    p.move_axis(event.position, w, cx);
                                    p.axis_drag = None;
                                });
                            }
                        });
                    },
                )
                .absolute()
                .inset_0()
                .size_full(),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .size_full()
                    .children(
                        (0..=4).map(|n| div().child(view.value_at(n as f32 / 4.).to_string())),
                    ),
            )
            .child(cursor_line(cursor, cx));
        let ruler_row = div()
            .flex()
            .items_center()
            .w_full()
            .h(compact::rem(RULER))
            .flex_shrink_0()
            .border_b_1()
            .border_color(cx.theme().border)
            .px_2()
            .child(
                div()
                    .w(width)
                    .flex_shrink_0()
                    .text_ellipsis()
                    .child(ruler_label),
            )
            .child(plot);
        let mut body = div()
            .id("parameter-timeline")
            .test_support()
            .track_focus(&self.focus)
            .flex()
            .flex_col()
            .min_h_0()
            .size_full()
            .overflow_hidden()
            .text_sm()
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, w, cx| {
                match event.keystroke.key.as_str() {
                    "escape" if this.axis_drag.is_some() => this.cancel_axis_drag(w, cx),
                    "k" if event.keystroke.modifiers == Modifiers::default()
                        && this.axis_drag.is_none() =>
                    {
                        this.key_cell(w, cx)
                    }
                    _ => return,
                }
                cx.stop_propagation();
            }))
            .when(show_bar, |d| d.child(bar))
            .child(ruler_row);
        let selection = self
            .owner
            .upgrade()
            .map(|o| o.read(cx).editor.workspace_selection().to_vec())
            .unwrap_or_default();
        if let Some(rows) = self.control_rows(document, &view, &selection, cx) {
            body = body.child(rows);
        } else if view.rows.is_empty() {
            body = body.child(div().p_2().child(t!("timeline.axis_empty")));
        }
        if unified && !show_grid {
            return body.into_any_element();
        }
        let panel = cx.weak_entity();
        let list = uniform_list("axis-rows", view.rows.len(), move |range, _, cx| {
            range
                .map(|n| {
                    let row = &view.rows[n];
                    let selected = view.selected == Some(n) || selection.contains(&row.mesh);
                    let bg = if selected {
                        cx.theme().primary.opacity(0.16)
                    } else {
                        cx.theme().background
                    };
                    let ink = if selected {
                        cx.theme().primary
                    } else {
                        cx.theme().foreground
                    };
                    let hollow = view.interpolated_slice(n);
                    let points = view.clone();
                    let click = panel.clone();
                    let target = row.mesh.clone();
                    let samples = view.clone();
                    div()
                        .id(SharedString::from(format!("axis-row-{}", row.binding)))
                        .test_support()
                        .aria_selected(selected)
                        .flex()
                        .items_center()
                        .w_full()
                        .h(compact::rem(ROW))
                        .bg(bg)
                        .border_b_1()
                        .border_color(cx.theme().border)
                        .px_2()
                        .child(
                            div()
                                .w(width)
                                .flex_shrink_0()
                                .text_ellipsis()
                                .child(row.label.clone()),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .h_full()
                                .child(
                                    canvas(
                                        |_, _, _| (),
                                        move |b, _, window, cx| {
                                            let row = &points.rows[n];
                                            let r = compact::scaled(5., cx).as_f32();
                                            for s in &row.axes[row.horizontal].samples {
                                                let x = b.left() + b.size.width * fraction(s.value);
                                                let p = point(x, b.center().y);
                                                drawing::diamond(window, p, r, ink);
                                                if hollow {
                                                    drawing::diamond(
                                                        window,
                                                        p,
                                                        r * 0.7,
                                                        cx.theme().background,
                                                    );
                                                }
                                            }
                                        },
                                    )
                                    .absolute()
                                    .inset_0()
                                    .size_full(),
                                )
                                .child(cursor_line(cursor, cx)),
                        )
                        .on_mouse_down(MouseButton::Left, move |event, w, cx| {
                            let _ = click.update(cx, |this, cx| {
                                w.focus(&this.focus, cx);
                                let bounds = this.ruler.get();
                                let row = &samples.rows[n];
                                let value = row.axes[row.horizontal]
                                    .samples
                                    .iter()
                                    .map(|s| {
                                        let dist = (bounds.left()
                                            + bounds.size.width * fraction(s.value)
                                            - event.position.x)
                                            .abs();
                                        (dist, s.value)
                                    })
                                    .filter(|(dx, _)| *dx <= compact::scaled(6., cx))
                                    .min_by(|a, b| a.0.cmp(&b.0))
                                    .map(|s| s.1);
                                let _ = this.owner.update(cx, |owner, cx| {
                                    let select = if event.modifiers.shift {
                                        let mut list = owner.editor.workspace_selection().to_vec();
                                        if let Some(i) =
                                            list.iter().position(|item| item == &target)
                                        {
                                            list.remove(i);
                                        } else {
                                            list.push(target.clone());
                                        }
                                        EditorCommand::SelectObjects(list)
                                    } else {
                                        EditorCommand::SelectObject(target.clone())
                                    };
                                    let result =
                                        owner.editor.execute_for(document, select).and_then(|()| {
                                            if let Some(value) = value {
                                                owner.editor.execute_for(
                                                    document,
                                                    EditorCommand::SetPreviewParameter {
                                                        parameter_id: samples
                                                            .context
                                                            .axis
                                                            .id
                                                            .clone(),
                                                        value,
                                                    },
                                                )?;
                                            }
                                            Ok(())
                                        });
                                    owner.complete_edit(result, cx);
                                });
                                cx.notify();
                            });
                        })
                })
                .collect()
        })
        .flex_1()
        .min_h_0();
        body.child(list)
            .child(
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("timeline.cell_legend")),
            )
            .into_any_element()
    }

    fn begin_axis_drag(
        &mut self,
        input: ParameterPreviewInput,
        pos: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((_, view)) = self.parameter_view(cx) else {
            return;
        };
        let bounds = self.ruler.get();
        if bounds.size.width <= px(0.) || w.has_active_dialog(cx) {
            return;
        }
        w.focus(&self.focus, cx);
        self.axis_drag = Some(AxisDrag {
            input,
            axis: view.context.axis.id,
            start: view.input_cursor,
            bounds,
        });
        self.move_axis(pos, w, cx);
    }
    fn move_axis(&mut self, pos: Point<Pixels>, w: &mut Window, cx: &mut Context<Self>) {
        let Some((_, view)) = self.parameter_view(cx) else {
            self.axis_drag = None;
            return;
        };
        let Some(drag) = self.axis_drag.as_ref() else {
            return;
        };
        let value = view.value_at((pos.x - drag.bounds.left()) / drag.bounds.size.width);
        if value != view.input_cursor {
            self.apply_axis(value, w, cx);
        }
    }
    pub(super) fn cancel_axis_drag(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = &self.axis_drag {
            self.apply_axis(drag.start, w, cx);
        }
        self.axis_drag = None;
    }
    fn apply_axis(&mut self, value: f32, w: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.axis_drag.as_mut() else {
            return;
        };
        let result = self.owner.update(cx, |o, cx| {
            let applied = o
                .editor
                .apply_parameter_preview_input(&mut drag.input, vec![(drag.axis.clone(), value)]);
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

    fn key_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((document, view)) = self.parameter_view(cx) else {
            return;
        };
        let Some(plan) = view.selected.and_then(|i| view.cell(i)) else {
            return;
        };
        if window.has_active_dialog(cx) {
            return;
        }
        let title = format!(
            "{}  ·  {}   {} → {}",
            plan.row().label,
            t!("timeline.keyform"),
            plan.row().size,
            plan.new_size()
        );
        let owner = self.owner.clone();
        let description = plan
            .coordinates()
            .iter()
            .map(|c| {
                let name = view
                    .fixed_names
                    .get(&c.parameter)
                    .unwrap_or(&view.context.axis.name);
                format!("{}{} = {}", if c.insert { "+ " } else { "" }, name, c.value)
            })
            .collect::<Vec<_>>()
            .join("     ");
        let input = cx.new(|cx| InputState::new(window, cx));
        let initial_focus = input.read(cx).focus_handle(cx);
        let dialog = cx.new(|cx: &mut Context<CellDialog>| {
            let mut state = FormDialogState::new(cx);
            state.set_validation(true, true);
            let events = cx.subscribe_in(&input, window, |this, _, event, w, cx| {
                if matches!(event, InputEvent::Change) {
                    this.state.edited();
                    cx.notify();
                }
                form_dialog::input_enter(event, w, cx);
            });
            CellDialog {
                description,
                document,
                owner,
                plan,
                input,
                state,
                _events: events,
            }
        });
        form_dialog::open(
            dialog,
            FormDialogOptions {
                title,
                submit_label: t!("binding.apply").into(),
                initial_focus,
                footer_id: "grid-cell-footer",
                cancel_id: "grid-cell-cancel",
                submit_id: "grid-cell-submit",
            },
            window,
            cx,
        );
    }
}

fn cursor_line(fraction: f32, cx: &App) -> Div {
    div()
        .absolute()
        .left(relative(fraction))
        .h_full()
        .w(px(1.))
        .bg(cx.theme().primary)
}

struct CellDialog {
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    description: String,
    plan: GridCellEdit,
    input: Entity<InputState>,
    state: FormDialogState,
    _events: Subscription,
}
impl FormDialogView for CellDialog {
    fn dialog(&self) -> &FormDialogState {
        &self.state
    }
    fn dialog_mut(&mut self) -> &mut FormDialogState {
        &mut self.state
    }
    fn error_message(e: &anyhow::Error) -> String {
        e.to_string()
    }
    fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let text = self.input.read(cx).value();
        let opacity = if text.trim().is_empty() {
            None
        } else {
            Some(
                text.trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|v| (0.0..=1.0).contains(v))
                    .ok_or_else(|| anyhow::anyhow!(t!("timeline.opacity_range")))?,
            )
        };
        self.owner.update(cx, |o, cx| -> anyhow::Result<()> {
            o.editor
                .write_grid_cell(self.document, &self.plan, opacity)?;
            o.redraw(cx);
            Ok(())
        })??;
        Ok(())
    }
}
impl Render for CellDialog {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let label = t!("timeline.cell_opacity");
        div()
            .id("grid-cell-dialog")
            .test_support()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .child(self.description.clone())
            .child(label.clone())
            .child(crate::ui::slide_number_input::SlideNumberInput::text_field(
                &self.input,
                "grid-cell-opacity",
                label,
                0.0..=1.0,
                0.01,
                false,
                w,
                cx,
            ))
            .when_some(self.state.error.clone(), |v, e| {
                v.child(div().text_color(cx.theme().red).child(e))
            })
    }
}
