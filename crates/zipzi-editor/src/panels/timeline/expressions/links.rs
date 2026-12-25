//! Bind multiple existing rows of one expression to a library occurrence.
use super::*;
use crate::ui::form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView};
use gpui_kit::component::input::Input;
use zipzi_core::{
    document::{ExpressionBlend, MotionCurve, MotionKey, MotionSegment},
    function::{ExpressionCall, ExpressionInput as Arg, FunctionDef, FunctionEdit, Unit},
    state::{ContentId, DocumentState},
};

#[derive(Clone)]
struct At {
    owner: WeakEntity<EditorView>,
    doc: DocumentId,
    content: ContentId,
    expression: String,
    token: zipzi_editor_core::InspectionContextToken,
}
impl At {
    fn valid(&self, v: &EditorView) -> bool {
        let e = &v.editor;
        can_edit_expression(e)
            && e.active_id() == Some(self.doc)
            && e.expression_target() == Some(self.expression.as_str())
            && e.inspection_context_token() == Some(self.token)
            && e.document()
                .is_some_and(|d| d.skeletal_document().content_id() == self.content)
    }
}

pub(super) fn button(
    owner: WeakEntity<EditorView>,
    editor: &Editor,
    model: &DocumentState,
    entry: &str,
    disabled: bool,
) -> Option<AnyElement> {
    let expression = editor.expression_target()?.to_owned();
    let at = At {
        owner,
        doc: editor.active_id()?,
        content: model.content_id(),
        expression: expression.clone(),
        token: editor.inspection_context_token()?,
    };
    let link = model
        .expression_calls(&expression)
        .find(|c| c.outputs.contains_key(entry))
        .cloned();
    let label = link
        .as_ref()
        .map(|l| format!("{} · {}", l.id, l.outputs[entry]))
        .unwrap_or_else(|| "ƒx".into());
    let entry = entry.to_owned();
    let model = model.clone();
    Some(
        Button::new(SharedString::from(format!("expression-source-{entry}")))
            .xsmall()
            .ghost()
            .label(label)
            .disabled(disabled)
            .tooltip(t!("timeline.insert_function"))
            .dropdown_menu(move |m, _, _| {
                let mut menu = compact::menu(m).scrollable(true);
                if let Some(link) = &link {
                    let (place, id) = (at.clone(), link.function.clone());
                    menu = menu.item(
                        PopupMenuItem::new(t!("timeline.open_source").into_owned()).on_click(
                            move |_, _, cx| {
                                let _ = place.owner.update(cx, |o, cx| {
                                    if place.valid(o) {
                                        let result =
                                            o.editor.open_property_definition(place.doc, &id);
                                        o.complete_edit(result, cx);
                                    }
                                });
                            },
                        ),
                    );
                    let (place, row) = (at.clone(), entry.clone());
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div()
                                .id("expression-disconnect")
                                .test_support()
                                .child(t!("timeline.source_disconnect").into_owned())
                        })
                        .on_click(move |_, _, cx| {
                            let _ = place.owner.update(cx, |o, cx| {
                                if place.valid(o) {
                                    let result = o
                                        .editor
                                        .document()
                                        .unwrap()
                                        .plan_function(FunctionEdit::DisconnectExpression {
                                            entry: row.clone(),
                                        })
                                        .and_then(|p| o.editor.execute_function(place.doc, &p))
                                        .map(|_| ());
                                    o.complete_edit(result, cx);
                                }
                            });
                        }),
                    );
                }
                for (id, template) in model.function_catalog() {
                    let (id, label, link, model, place, row) = (
                        id.clone(),
                        template.name.clone(),
                        link.clone(),
                        model.clone(),
                        at.clone(),
                        entry.clone(),
                    );
                    let key = SharedString::from(format!("expression-function-{id}"));
                    menu = menu.item(
                        PopupMenuItem::element(move |_, _| {
                            div().id(key.clone()).test_support().child(label.clone())
                        })
                        .on_click(move |_, w, cx| {
                            Mapping::open(
                                place.clone(),
                                model.clone(),
                                &row,
                                &id,
                                link.as_ref(),
                                w,
                                cx,
                            )
                        }),
                    );
                }
                menu
            })
            .into_any_element(),
    )
}

struct Argument {
    port: String,
    choices: Vec<(String, Arg)>,
    selected: usize,
    number: Entity<InputState>,
}
struct Output {
    entry: String,
    label: String,
    choices: Vec<String>,
    selected: Option<usize>,
}
struct Mapping {
    at: At,
    state: FormDialogState,
    call: String,
    function: String,
    inputs: Vec<Argument>,
    outputs: Vec<Output>,
}
impl Mapping {
    fn open(
        at: At,
        model: DocumentState,
        row: &str,
        id: &str,
        old: Option<&ExpressionCall>,
        w: &mut Window,
        cx: &mut App,
    ) {
        if w.has_active_dialog(cx) || !at.owner.upgrade().is_some_and(|o| at.valid(o.read(cx))) {
            return;
        }
        let Some(program) = model.function_program() else {
            return;
        };
        let Some(FunctionDef::Composite(body)) = program.definition(id) else {
            return;
        };
        let mut inputs = vec![];
        for port in &body.inputs {
            let unit = port.domain.unit();
            let previous = old.and_then(|l| l.arguments.get(&port.id));
            let fixed = if let Some(Arg::Constant { unit: u, value }) = previous
                && *u == unit
            {
                *value
            } else if unit == Unit::Weight {
                1.
            } else {
                0.
            };
            let mut choices = vec![(
                t!("timeline.call_fixed").into_owned(),
                Arg::Constant { unit, value: fixed },
            )];
            if unit == Unit::Seconds {
                choices.push((t!("timeline.activation_time").into_owned(), Arg::Elapsed));
            }
            if unit == Unit::Control {
                choices.extend(
                    model
                        .parameter_order()
                        .iter()
                        .filter_map(|key| model.parameter(key))
                        .map(|p| {
                            (
                                p.name.clone(),
                                Arg::Parameter {
                                    parameter: p.id.clone(),
                                },
                            )
                        }),
                );
            }
            let curve = match previous {
                Some(c @ Arg::Curve { unit: u, .. }) if *u == unit => c.clone(),
                _ => Arg::Curve {
                    unit,
                    fps: 30.,
                    initial: 0.,
                    segments: vec![MotionSegment::new(
                        MotionKey {
                            id: uuid::Uuid::new_v4().to_string(),
                            time: 1.,
                            value: 1.,
                        },
                        MotionCurve::Linear {},
                    )],
                },
            };
            choices.push((
                format!("{} · 0 → 1 s", t!("timeline.contribution_curve")),
                curve,
            ));
            let selected = choices
                .iter()
                .position(|(_, v)| Some(v) == previous)
                .unwrap_or(0);
            let number = cx.new(|cx| InputState::new(w, cx).default_value(fixed.to_string()));
            inputs.push(Argument {
                port: port.id.clone(),
                choices,
                selected,
                number,
            });
        }
        let mut outputs = vec![];
        let ports = program.scalar_outputs(id);
        for e in &model.expression(&at.expression).unwrap().entries {
            if model
                .expression_calls(&at.expression)
                .any(|l| l.outputs.contains_key(&e.id) && Some(l) != old)
            {
                continue;
            }
            let unit = if e.blend == Some(ExpressionBlend::Multiply) {
                Unit::Ratio
            } else {
                Unit::Control
            };
            let choices = ports
                .iter()
                .filter(|(p, u)| *u == unit && !program.requires_session(id, p))
                .map(|(p, _)| p.to_string())
                .collect::<Vec<_>>();
            if choices.is_empty() {
                continue;
            }
            let selected = old
                .and_then(|l| l.outputs.get(&e.id))
                .and_then(|p| choices.iter().position(|s| s == p))
                .or_else(|| (row == e.id).then_some(0));
            let name = match &e.target {
                ExpressionTarget::Resolved { parameter_id } => model
                    .parameter(parameter_id)
                    .map(|p| p.name.as_str())
                    .unwrap_or(&e.id),
                _ => &e.id,
            };
            let mode = match e.blend.unwrap_or(ExpressionBlend::Add) {
                ExpressionBlend::Add => t!("workspace.blend_add"),
                ExpressionBlend::Multiply => t!("workspace.blend_multiply"),
                ExpressionBlend::Overwrite => t!("workspace.blend_overwrite"),
            };
            outputs.push(Output {
                entry: e.id.clone(),
                label: format!("{name} · {mode}"),
                choices,
                selected,
            });
        }
        let call = old
            .map(|l| l.id.clone())
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let form = cx.new(|cx| {
            let mut state = FormDialogState::new(cx);
            state.set_validation(true, true);
            Self {
                at,
                state,
                call,
                function: id.into(),
                inputs,
                outputs,
            }
        });
        let initial_focus = form.read(cx).state.cancel_focus.clone();
        form_dialog::open(
            form,
            FormDialogOptions {
                title: format!("{} · {}", t!("timeline.assign_outputs"), id),
                submit_label: t!("timeline.apply_change").into(),
                footer_id: "expression-bind-footer",
                cancel_id: "expression-bind-cancel",
                submit_id: "expression-bind-apply",
                initial_focus,
            },
            w,
            cx,
        );
    }
}

impl FormDialogView for Mapping {
    fn dialog(&self) -> &FormDialogState {
        &self.state
    }
    fn dialog_mut(&mut self) -> &mut FormDialogState {
        &mut self.state
    }
    fn error_message(error: &anyhow::Error) -> String {
        error.to_string()
    }
    fn submit(&mut self, _: &mut Window, cx: &mut Context<Self>) -> anyhow::Result<()> {
        let mut call = ExpressionCall {
            id: self.call.clone(),
            function: self.function.clone(),
            arguments: Default::default(),
            outputs: Default::default(),
        };
        for input in &self.inputs {
            let mut v = input.choices[input.selected].1.clone();
            if let Arg::Constant { value, .. } = &mut v {
                *value = input.number.read(cx).value().trim().parse()?;
            }
            call.arguments.insert(input.port.clone(), v);
        }
        for row in &self.outputs {
            if let Some(i) = row.selected {
                call.outputs
                    .insert(row.entry.clone(), row.choices[i].clone());
            }
        }
        anyhow::ensure!(
            !call.outputs.is_empty(),
            "{}",
            t!("timeline.assign_outputs")
        );
        self.at
            .owner
            .update(cx, |host, cx| -> anyhow::Result<()> {
                anyhow::ensure!(self.at.valid(host), "{}", t!("timeline.call_stale"));
                let plan = host.editor.document().unwrap().plan_function(
                    FunctionEdit::BindExpression {
                        expression: self.at.expression.clone(),
                        call,
                    },
                )?;
                host.editor.execute_function(self.at.doc, &plan)?;
                host.redraw(cx);
                Ok(())
            })??;
        Ok(())
    }
}

impl Render for Mapping {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = div()
            .id("expression-binding")
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .max_h(px(360.))
            .overflow_y_scroll();
        for (i, input) in self.inputs.iter().enumerate() {
            let form = cx.weak_entity();
            let options = input
                .choices
                .iter()
                .map(|(label, _)| label.clone())
                .collect::<Vec<_>>();
            let pick = Button::new(("expression-input", i))
                .label(options[input.selected].clone())
                .dropdown_menu(move |m, _, _| {
                    let mut m = compact::menu(m).scrollable(true);
                    for (index, label) in options.iter().enumerate() {
                        let form = form.clone();
                        m = m.item(PopupMenuItem::new(label.clone()).on_click(move |_, _, cx| {
                            let _ = form.update(cx, |f, cx| {
                                f.inputs[i].selected = index;
                                f.state.edited();
                                cx.notify()
                            });
                        }));
                    }
                    m
                });
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(input.port.clone())
                    .child(pick)
                    .when(input.selected == 0, |r| {
                        r.child(div().w(px(110.)).child(Input::new(&input.number)))
                    }),
            );
        }
        for (i, row) in self.outputs.iter().enumerate() {
            let display = row.selected.map_or("—", |j| row.choices[j].as_str());
            panel = panel.child(
                Button::new(SharedString::from(format!("expression-map-{}", row.entry)))
                    .label(format!("{} ← {display}", row.label))
                    .on_click(cx.listener(move |form, _, _, cx| {
                        let output = &mut form.outputs[i];
                        output.selected = match output.selected {
                            None => Some(0),
                            Some(n) if n + 1 < output.choices.len() => Some(n + 1),
                            _ => None,
                        };
                        form.state.edited();
                        cx.notify()
                    })),
            );
        }
        panel.when_some(self.state.error.clone(), |d, e| {
            d.child(div().text_color(cx.theme().red).child(e))
        })
    }
}
