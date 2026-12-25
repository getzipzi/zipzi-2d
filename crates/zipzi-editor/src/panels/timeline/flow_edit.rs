//! Scope-local wiring. A drag carries a frozen address, never an editable graph.
//! The popup and drop routes both stage the same checked command.
use super::{
    calls::{Address, Field, confirm},
    scalar::unit_name,
    *,
};
use zipzi_core::{
    function::{
        Call, ExtractionScope, FunctionBinding, FunctionDef, FunctionEdit, FunctionValue, Unit,
    },
    state::DocumentState,
};

#[derive(Clone)]
struct Source {
    at: Rc<Address>,
    value: FunctionValue,
    unit: Unit,
    label: String,
}

impl Render for Source {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .rounded_md()
            .bg(cx.theme().popover)
            .child(self.label.clone())
    }
}

#[derive(Clone)]
struct Destination {
    at: Rc<Address>,
    call: String,
    binding: FunctionBinding,
    description: String,
    panel: WeakEntity<FunctionEditor>,
}

impl Destination {
    fn accepts(&self, source: &Source) -> bool {
        let at = &source.at;
        self.at.document == at.document
            && self.at.revision == at.revision
            && self.at.target == at.target
            && self.at.view == at.view
            && self.at.at == at.at
            && source.unit == self.binding.unit
            && !matches!(&source.value, FunctionValue::Output{call,..} if call == &self.call)
    }

    fn connect(&self, source: &Source, cx: &mut App) {
        if !self.accepts(source) {
            return;
        }
        let _ = self.panel.update(cx, |panel, cx| {
            panel.stage_property(
                (*self.at).clone(),
                vec![self.binding.connect(source.value.clone())],
                |_, _| Ok(format!("{} → {}", self.description, source.label)),
                cx,
            )
        });
    }

    fn element(
        self,
        host: WeakEntity<EditorView>,
        port: &str,
        current: String,
        sources: Rc<Vec<Source>>,
    ) -> impl IntoElement {
        let id = format!("{}-{port}", self.call);
        let host_menu = host.clone();
        let address = zipzi_core::function::PropertyAddress::Argument {
            owner: self.at.view.definition.clone(),
            call: self.call.clone(),
            port: port.into(),
        };
        let check = self.clone();
        let highlight = self.clone();
        let drop = self.clone();
        let fixed = self.clone();
        let unit = self.binding.unit;
        let pin = div()
            .id(SharedString::from(format!("flow-port-{id}")))
            .test_support()
            .flex()
            .items_center()
            .flex_shrink_0()
            .rounded_md()
            .border_1()
            .border_color(transparent_black())
            .px_1()
            .py_1()
            .child(format!("◉ {port}"))
            .can_drop(move |payload, _, _| {
                payload
                    .downcast_ref::<Source>()
                    .is_some_and(|s| check.accepts(s))
            })
            .drag_over::<Source>(move |style, source, _, cx| {
                if highlight.accepts(source) {
                    style.border_color(cx.theme().primary)
                } else {
                    style
                }
            })
            .on_drop(move |s: &Source, _, cx| drop.connect(s, cx));
        div()
            .flex()
            .items_center()
            .flex_shrink_0()
            .child(pin)
            .child(
                compact::header_button(Button::new(SharedString::from(format!(
                    "flow-source-menu-{id}"
                ))))
                .label(format!("← {current}"))
                .tooltip(unit_name(unit))
                .dropdown_menu(move |menu, w, cx| {
                    let (address, owner) = (address.clone(), host_menu.clone());
                    let mut menu = compact::menu(menu);
                    for src in sources.iter().filter(|s| self.accepts(s)) {
                        let src = src.clone();
                        let label = src.label.clone();
                        let dest = self.clone();
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| div().child(label.clone()))
                                .on_click(move |_, _, cx| dest.connect(&src, cx)),
                        );
                    }
                    menu.submenu(
                        t!("timeline.property_source").into_owned(),
                        w,
                        cx,
                        move |m, _, cx| {
                            let (owner, address) = (owner.clone(), address.clone());
                            super::source_picker::deferred(m, cx, move |m, w, cx| {
                                super::source_picker::menu(m, owner, address, w, cx)
                            })
                        },
                    )
                }),
            )
            .child(
                compact::header_button(Button::new(SharedString::from(format!("flow-fixed-{id}"))))
                    .ghost()
                    .icon(IconName::Pencil)
                    .tooltip(t!("timeline.flow_fixed"))
                    .accessibility_label(t!("timeline.flow_fixed").into_owned())
                    .on_click(move |_, w, cx| {
                        let binding = fixed.binding.clone();
                        let initial = match binding.current {
                            FunctionValue::Constant { value, .. } => value,
                            _ => 0.,
                        };
                        let (min, max) = scalar::bounds(unit);
                        confirm(
                            host.clone(),
                            (*fixed.at).clone(),
                            t!("timeline.flow_fixed").into_owned(),
                            fixed.description.clone(),
                            Field::Number(initial, min, max),
                            move |text| {
                                Ok(binding.connect(FunctionValue::Constant {
                                    unit,
                                    value: text.parse()?,
                                }))
                            },
                            w,
                            cx,
                        );
                    }),
            )
    }
}

impl FunctionEditor {
    pub(super) fn flow_wiring(
        &self,
        model: &DocumentState,
        address: Address,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let at = Rc::new(address);
        let owner = &at.view.definition;
        let template = model.function_catalog().get(owner)?;
        let program = model.function_program()?;
        let FunctionDef::Composite(body) = program.definition(owner)? else {
            return None;
        };
        let title = |call: &Call| {
            if let Some(child) = model.function_catalog().get(&call.function_id) {
                child.name.clone()
            } else if let Some(FunctionDef::ScalarOp(op)) = program.definition(&call.function_id) {
                scalar::label(*op)
            } else {
                call.id.clone()
            }
        };
        let mut sources = Vec::new();
        for input in &body.inputs {
            let unit = input.domain.unit();
            sources.push(Source {
                at: at.clone(),
                value: FunctionValue::Input {
                    input: input.id.clone(),
                },
                unit,
                label: format!("{} · {}", input.name, unit_name(unit)),
            });
        }
        for (index, call) in body.calls.iter().enumerate() {
            for (output, unit) in program.sampleable_scalar_outputs(owner, &call.id) {
                let value = FunctionValue::Output {
                    call: call.id.clone(),
                    output: output.into(),
                };
                let export = model
                    .function_catalog()
                    .get(&call.function_id)
                    .and_then(|t| t.output_names.get(output))
                    .map_or(output, String::as_str);
                let label = format!(
                    "#{} {} · {export} · {}",
                    index + 1,
                    title(call),
                    unit_name(unit)
                );
                sources.push(Source {
                    at: at.clone(),
                    value,
                    unit,
                    label,
                });
            }
        }
        let sources = Rc::new(sources);
        let mut pins = div()
            .id("flow-sources")
            .flex()
            .items_center()
            .gap_2()
            .overflow_x_scroll()
            .flex_shrink_0();
        for src in sources.iter() {
            let id = match &src.value {
                FunctionValue::Input { input } => format!("flow-input-{input}"),
                FunctionValue::Output { call, output } => format!("flow-output-{call}-{output}"),
                _ => continue,
            };
            pins = pins.child(
                div()
                    .id(SharedString::from(id))
                    .test_support()
                    .cursor_pointer()
                    .bg(cx.theme().primary.opacity(0.1))
                    .rounded_md()
                    .px_2()
                    .py_1()
                    .flex_shrink_0()
                    .child(src.label.clone())
                    .on_drag(src.clone(), |drag, _, _, cx| cx.new(|_| drag.clone())),
            );
        }
        let uses = self
            .owner
            .upgrade()?
            .read(cx)
            .editor
            .document()?
            .asset_index()
            .direct_count(owner)
            .map_or_else(|| "—".to_string(), |n| n.to_string());
        let impact = format!("{} · {uses}", t!("timeline.flow_uses"));
        let selected = self
            .extraction
            .as_ref()
            .filter(|(context, _)| context == &at)
            .map(|(_, ids)| ids.clone())
            .unwrap_or_default();
        let extract = |id: String, label: String, calls: Vec<String>, scope: ExtractionScope| {
            let at = at.clone();
            let name = format!("{} · {}", template.name, label);
            let uses = impact.clone();
            compact::header_button(Button::new(SharedString::from(id)))
                .label(label)
                .disabled(calls.is_empty())
                .on_click(cx.listener(move |this, _, _, cx| {
                    let definition = uuid::Uuid::new_v4().to_string();
                    let edit = FunctionEdit::ExtractPure {
                        owner: at.view.definition.clone(),
                        definition: definition.clone(),
                        name: name.clone(),
                        call: uuid::Uuid::new_v4().to_string(),
                        calls: calls.clone(),
                        scope,
                    };
                    this.stage_property(
                        (*at).clone(),
                        vec![edit],
                        |doc, plan| {
                            let draft = plan.snapshot().snapshot.document();
                            let Some(FunctionDef::Composite(child)) =
                                draft.function_definition(&definition)
                            else {
                                anyhow::bail!("Missing extracted definition")
                            };
                            let template = &draft.function_catalog()[&definition];
                            let inputs = child
                                .inputs
                                .iter()
                                .map(|p| p.name.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let outputs = child
                                .outputs
                                .iter()
                                .map(|o| template.output_names.get(&o.id).unwrap_or(&o.id).as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let owner = &at.view.definition;
                            let mut callers = Vec::new();
                            for (id, def) in &draft.function_program().unwrap().graph().functions {
                                let FunctionDef::Composite(c) = def else {
                                    continue;
                                };
                                for (n, call) in c
                                    .calls
                                    .iter()
                                    .enumerate()
                                    .filter(|(_, c)| &c.function_id == owner)
                                {
                                    let label =
                                        draft.function_catalog().get(id).map_or(id, |t| &t.name);
                                    callers.push(format!("{label} #{} ({})", n + 1, call.id));
                                }
                            }
                            let moved = child
                                .calls
                                .iter()
                                .map(|edge| edge.id.as_str())
                                .collect::<Vec<_>>()
                                .join(", ");
                            let mut values = at.view.fixed.clone();
                            if let Some(axis) = &at.view.axis {
                                values.insert(axis.id.clone(), at.at);
                            }
                            let before = doc
                                .skeletal_document()
                                .function_program()
                                .unwrap()
                                .sample(owner, &values)?;
                            let after = draft.function_program().unwrap().sample(owner, &values)?;
                            let results = before
                                .iter()
                                .map(|(id, v)| {
                                    let value = |x: Option<f32>| {
                                        x.map(|v| v.to_string()).unwrap_or_else(|| "—".into())
                                    };
                                    format!(
                                        "{id}  {} → {}",
                                        value(v.scalar()),
                                        value(after[id].scalar())
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(", ");
                            Ok(format!(
                                "{} [{moved}] ({inputs}) → {outputs} · {results} · {uses}  {}",
                                template.name,
                                callers.join(", ")
                            ))
                        },
                        cx,
                    );
                }))
        };
        let mut root = div()
            .flex()
            .flex_col()
            .gap_1()
            .flex_shrink_0()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(extract(
                        "flow-extract".into(),
                        if selected.is_empty() {
                            t!("timeline.flow_extract").into_owned()
                        } else {
                            t!("timeline.flow_selected").into_owned()
                        },
                        if selected.is_empty() {
                            body.calls.iter().map(|c| c.id.clone()).collect()
                        } else {
                            selected.clone()
                        },
                        ExtractionScope::Selected,
                    ))
                    .when(!selected.is_empty(), |row| {
                        row.child(extract(
                            "flow-upstream".into(),
                            t!("timeline.flow_upstream").into_owned(),
                            selected.clone(),
                            ExtractionScope::Upstream,
                        ))
                    })
                    .children(self.template_menu(model, &at, true))
                    .child(impact.clone()),
            )
            .child(pins);
        for (index, call) in body.calls.iter().enumerate() {
            let child = model.function_catalog().get(&call.function_id);
            let name = format!("#{} {}", index + 1, title(call));
            let focus = self
                .owner
                .upgrade()?
                .read(cx)
                .editor
                .function_view_state()
                .is_some_and(|s| s.focused_call.as_ref() == Some(&call.id));
            let mut row = div()
                .id(("flow-ports", index))
                .when(focus, |r| r.bg(cx.theme().primary.opacity(0.16)))
                .flex()
                .gap_1()
                .items_center()
                .overflow_x_scroll()
                .flex_shrink_0();
            if child.is_some() {
                let open = at.open_definition(self.owner.clone(), call.id.clone());
                row = row.child(
                    compact::header_button(Button::new(SharedString::from(format!(
                        "flow-enter-{}",
                        call.id
                    ))))
                    .label(name.clone())
                    .on_click(move |_, w, cx| open(w, cx)),
                );
            } else {
                row = row.child(div().flex_shrink_0().child(name.clone()));
            }
            for (port, unit) in program.scalar_inputs(&call.function_id) {
                let Ok(binding) = program.argument_binding(owner, &call.id, port) else {
                    continue;
                };
                let current = sources
                    .iter()
                    .find(|s| s.value == binding.current)
                    .map_or_else(
                        || drivers::source_name(model, owner, &binding.current),
                        |s| s.label.clone(),
                    );
                let description = format!(
                    "{impact} · {name} · {port} ({}) · {current}",
                    unit_name(unit)
                );
                row = row.child(
                    Destination {
                        at: at.clone(),
                        call: call.id.clone(),
                        binding,
                        description,
                        panel: cx.weak_entity(),
                    }
                    .element(
                        self.owner.clone(),
                        port,
                        current,
                        sources.clone(),
                    ),
                );
            }
            let key = call.id.clone();
            let here = at.clone();
            let choose = compact::header_button(Button::new(SharedString::from(format!(
                "flow-select-{key}"
            ))))
            .label(t!("timeline.flow_select"))
            .selected(selected.contains(&key))
            .on_click(cx.listener(move |this, _, _, cx| {
                if this.extraction.as_ref().is_none_or(|(pos, _)| pos != &here) {
                    this.extraction = Some((here.clone(), vec![]));
                }
                let ids = &mut this.extraction.as_mut().unwrap().1;
                if ids.contains(&key) {
                    ids.retain(|id| id != &key);
                } else {
                    ids.push(key.clone());
                }
                this.output_form = None;
                cx.notify();
            }));
            root = root.child(
                row.child(extract(
                    format!("flow-extract-{}", call.id),
                    t!("timeline.flow_branch").into_owned(),
                    vec![call.id.clone()],
                    ExtractionScope::Selected,
                ))
                .child(choose),
            );
        }
        Some(root)
    }
}
