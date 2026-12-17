//! Modeling uses the same Timeline dock and the parameter panel's preview owner.
//! Only the horizontal domain and key writer differ from a motion timeline.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use gpui_kit::base::StyledExt as _;

use zipzi_editor_core::{
    EditorCommand, GridCellEdit, PanelKind, ParameterPreviewInput, ParameterTimeline,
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

        let result = self
            .editor
            .execute_for(document, EditorCommand::OpenParameterTimeline(id.into()));
        if result.is_ok() {
            self.show_panel(PanelKind::FunctionEditor, window, cx);
        }
        self.complete_edit(result, cx);
    }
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
    fn parameter_view(&self, cx: &App) -> Option<(DocumentId, ParameterTimeline)> {
        let owner = self.owner.upgrade()?;
        let e = &owner.read(cx).editor;
        Some((e.active_id()?, e.document()?.parameter_timeline()?))
    }

    pub(super) fn character_channels(
        &self,
        channels: &mut Channels,
        document: DocumentId,
        view: &Arc<ParameterTimeline>,
        cx: &mut Context<Self>,
    ) {
        let axis = &view.context.axis;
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
        let label = if view.linked_preview {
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
        let show_grid = !view.rows.is_empty();
        let mut bar = super::control_functions::grid_row(30.).child(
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
        if show_grid {
            bar = bar.child(div().flex_1()).child(
                compact::button(Button::new("grid-cell-key"))
                    .label(format!("{}  K", t!("timeline.keyform")))
                    .tooltip(t!("timeline.cell_legend"))
                    .disabled(selection.is_none() || view.linked_preview)
                    .on_click(cx.listener(|this, _, w, cx| this.key_cell(w, cx))),
            );
        }
        channels.tool(bar);
        let width = self.item_column_width();
        let range = self.view.time_range;
        let fraction = move |v: f32| drawing::time_x(v.into(), range, 1.);
        let cursor = view.cursor;
        let selection = self
            .owner
            .upgrade()
            .map(|o| o.read(cx).editor.workspace_selection().to_vec())
            .unwrap_or_default();
        self.control_rows(channels, document, view, cx);
        let panel = cx.weak_entity();
        for n in 0..view.rows.len() {
            let row = &view.rows[n];
            channels.row(&row.label, ROW, || {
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
                let element = div()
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
                    .child(
                        div()
                            .w(width)
                            .max_w(relative(self.item_column_max_share()))
                            .pl_2()
                            .flex_shrink_0()
                            .text_ellipsis()
                            .child(row.label.clone()),
                    )
                    .child(
                        div().relative().overflow_hidden().flex_1().h_full().child(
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
                                        drawing::diamond(window, p, r, ink);
                                        drawing::diamond(window, p, r * 0.7, cx.theme().background);
                                    }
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
                        ),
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
                                if let Some(b) = owner.editor.timeline_binding(this.id) {
                                    owner.editor.set_call_key_selection(b, None);
                                }
                                let select = if event.modifiers.shift {
                                    let mut list = owner.editor.workspace_selection().to_vec();
                                    if let Some(i) = list.iter().position(|item| item == &target) {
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
                                            if !samples.linked_preview {
                                                owner
                                                    .editor
                                                    .locate_function_input(document, value)?;
                                            }
                                        }
                                        Ok(())
                                    });
                                owner.complete_edit(result, cx);
                            });
                            cx.notify();
                        });
                    });
                element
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
        let Some((document, view)) = self.parameter_view(cx) else {
            return;
        };
        let Some(plan) = view.selected.and_then(|i| view.cell(i)) else {
            return;
        };
        if window.has_active_dialog(cx) {
            return;
        }
        let owner = self.owner.clone();
        let extra = plan.new_size() - plan.row().size;
        if extra == 0 || plan.coordinates().len() == 1 {
            _ = owner.update(cx, |o, cx| {
                let result = if extra == 0 {
                    Ok(())
                } else {
                    o.editor.write_grid_cell(document, &plan, None).map(|_| ())
                };
                if result.is_ok() {
                    let owner = owner.clone();
                    window.defer(cx, move |window, cx| {
                        _ = owner.update(cx, |o, cx| {
                            if o.editor.active_id() == Some(document) {
                                o.show_panel(PanelKind::Properties, window, cx);
                            }
                        });
                    });
                }
                o.complete_edit(result, cx);
            });
            return;
        }
        let before = plan
            .row()
            .axes
            .iter()
            .map(|a| a.samples.len().to_string())
            .collect::<Vec<_>>()
            .join(" × ");
        let after = plan
            .new_dimensions
            .iter()
            .map(usize::to_string)
            .collect::<Vec<_>>()
            .join(" × ");
        let title = format!(
            "{} · {} → {}  (+{})",
            t!("timeline.keyform"),
            before,
            after,
            extra
        );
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
        let description = format!("{}\n{}", plan.row().label, description);
        let dialog = cx.new(|cx: &mut Context<CellDialog>| {
            let mut state = FormDialogState::new(cx);
            state.set_validation(true, true);
            CellDialog {
                description,
                document,
                owner,
                plan,
                state,
            }
        });
        let initial_focus = dialog.read(cx).state.focus.clone();
        form_dialog::open(
            dialog,
            FormDialogOptions {
                title,
                submit_label: t!("timeline.apply_change").into(),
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

struct CellDialog {
    owner: WeakEntity<EditorView>,
    document: DocumentId,
    description: String,
    plan: GridCellEdit,
    state: FormDialogState,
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
        self.owner.update(cx, |o, cx| -> anyhow::Result<()> {
            o.editor.write_grid_cell(self.document, &self.plan, None)?;
            o.redraw(cx);
            Ok(())
        })??;
        Ok(())
    }
}
impl Render for CellDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("grid-cell-dialog")
            .test_support()
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .child(self.description.clone())
            .when_some(self.state.error.clone(), |v, e| {
                v.child(div().text_color(cx.theme().red).child(e))
            })
    }
}
