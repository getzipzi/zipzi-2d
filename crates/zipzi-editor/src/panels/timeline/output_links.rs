//! Collect choices from the parameter inspector. Preview and apply the exact
//! same hosted Draft so replacing an eye source and adding a cheek target
//! can be undone together.
use super::{calls::Address, control_links::mode, *};
use zipzi_core::{
    document::ExpressionBlend as Blend,
    function::{
        Application, CHARACTER_INSTANCE, Call, FunctionDef, FunctionEdit, FunctionValue, Unit,
    },
    state::DocumentState,
};
use zipzi_editor_core::{EditPreview, FunctionTarget};

type Preview = EditPreview<FunctionTarget>;

pub(super) struct OutputForm {
    pub(super) grid: Option<super::weight_grid::GridSetup>,
    at: Address,
    routes: Vec<Route>,
    preview: Result<(Preview, String), String>,
}
impl OutputForm {
    pub(super) fn accepts_more_routes(&self) -> bool {
        !self.routes.is_empty()
    }
}

#[derive(Clone)]
struct Route {
    id: String,
    source: String,
    output: String,
    parameter: String,
    blend: Blend,
    weight: FunctionValue,
    label: String,
}

impl Route {
    fn edit(&self) -> FunctionEdit {
        FunctionEdit::ApplyControl {
            id: self.id.clone(),
            call: self.source.clone(),
            output: self.output.clone(),
            parameter: self.parameter.clone(),
            blend: self.blend,
            weight: self.weight.clone(),
        }
    }
}

fn choice(
    menu: PopupMenu,
    route: Route,
    at: &Address,
    panel: WeakEntity<FunctionEditor>,
    id: String,
) -> PopupMenu {
    let at = at.clone();
    let text = route.label.clone();
    let key = SharedString::from(id);
    menu.item(
        PopupMenuItem::element(move |_, _| {
            div().id(key.clone()).test_support().child(text.clone())
        })
        .on_click(move |_, _, cx| {
            let _ = panel.update(cx, |this, cx| {
                this.stage_route(at.clone(), route.clone(), cx)
            });
        }),
    )
}

fn existing_label(model: &DocumentState, app: &Application) -> Option<String> {
    let program = model.function_program()?;
    let FunctionDef::Composite(body) = program.definition(CHARACTER_INSTANCE)? else {
        return None;
    };
    let export = body.outputs.iter().find(|e| e.id == app.output_id)?;
    let source = body.calls.iter().find(|c| c.id == export.call_id)?;
    let template = model.function_catalog().get(&source.function_id);
    let label = template.map_or(&source.id, |t| &t.name);
    let output = template
        .and_then(|t| t.output_names.get(&export.output_id))
        .unwrap_or(&export.output_id);
    Some(format!("{label} · {output}"))
}

impl FunctionEditor {
    pub(super) fn output_links(
        &self,
        model: &DocumentState,
        at: &Address,
        call: &Call,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let program = model.function_program()?;
        let template = model.function_catalog().get(&call.function_id)?;
        let ports = program
            .sampleable_scalar_outputs(CHARACTER_INSTANCE, &call.id)
            .into_iter()
            .filter(|(_, unit)| matches!(unit, Unit::Control | Unit::Ratio))
            .map(|(id, unit)| {
                (
                    id.to_owned(),
                    unit,
                    template
                        .output_names
                        .get(id)
                        .cloned()
                        .unwrap_or_else(|| id.into()),
                )
            })
            .collect::<Vec<_>>();
        if ports.is_empty() {
            return None;
        }
        let model = model.clone();
        let at = at.clone();
        let source = call.id.clone();
        let panel = cx.weak_entity();
        Some(
            action_button(
                Button::new(SharedString::from(format!("assign-outputs-{source}"))),
                IconName::Link,
            )
            .tooltip(t!("timeline.assign_outputs"))
            .accessibility_label(t!("timeline.assign_outputs").into_owned())
            .dropdown_menu(move |menu, w, cx| {
                let mut menu = compact::menu(menu);
                for (output, unit, name) in &ports {
                    let (at, model, panel, source, output, name, unit) = (
                        at.clone(),
                        model.clone(),
                        panel.clone(),
                        source.clone(),
                        output.clone(),
                        name.clone(),
                        *unit,
                    );
                    let configured = model
                        .function_program()
                        .and_then(|p| p.character_call_mix(&source, &output))
                        .map(Blend::from);
                    menu = menu.submenu(name.clone(), w, cx, move |menu, _, _| {
                        let mut menu = compact::menu(menu);
                        // The unit controls connection compatibility. Composition
                        // is selected on the source Function.
                        let blend = if unit == Unit::Ratio {
                            Blend::Multiply
                        } else {
                            Blend::Overwrite
                        };
                        for app in model.function_applications(CHARACTER_INSTANCE) {
                            let Some(input_id) = app.target.control_id() else {
                                continue;
                            };
                            let authored = app.control_blend();
                            if (authored == Blend::Multiply) != (unit == Unit::Ratio) {
                                continue;
                            }
                            let Some(old) = existing_label(&model, app) else {
                                continue;
                            };
                            let Some(target) = model.parameter(input_id) else {
                                continue;
                            };
                            let weight = app.weight().map_or(
                                FunctionValue::Constant {
                                    unit: Unit::Weight,
                                    value: 1.,
                                },
                                Into::into,
                            );
                            let route = Route {
                                id: app.id.clone(),
                                source: source.clone(),
                                output: output.clone(),
                                parameter: input_id.clone(),
                                blend: authored,
                                weight,
                                label: format!(
                                    "{}  {} · {}   {old} → {name}",
                                    t!("timeline.replace_source"),
                                    target.name,
                                    mode(configured.unwrap_or(authored))
                                ),
                            };
                            menu = choice(
                                menu,
                                route,
                                &at,
                                panel.clone(),
                                format!("replace-{}-{}", output, app.id),
                            );
                        }
                        for target in model.parameter_order() {
                            let Some(p) = model.parameter(target) else {
                                continue;
                            };
                            if p.kind != zipzi_core::ParameterKind::Normal {
                                continue;
                            }
                            let route = Route {
                                id: uuid::Uuid::new_v4().to_string(),
                                source: source.clone(),
                                output: output.clone(),
                                parameter: target.clone(),
                                blend,
                                weight: FunctionValue::Constant {
                                    unit: Unit::Weight,
                                    value: 1.,
                                },
                                label: format!(
                                    "{name} → {} · {}",
                                    p.name,
                                    mode(configured.unwrap_or(blend))
                                ),
                            };
                            menu = choice(
                                menu,
                                route,
                                &at,
                                panel.clone(),
                                format!("assign-{output}-{target}-{blend:?}"),
                            );
                        }
                        menu
                    })
                }
                menu
            })
            .into_any_element(),
        )
    }

    fn stage_route(&mut self, at: Address, route: Route, cx: &mut Context<Self>) {
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let view = host.read(cx);
        if !at.valid(view) {
            return;
        }
        self.call_form = None;
        self.link_form = None;
        let mut routes = self
            .output_form
            .take()
            .filter(|f| f.at.valid(view))
            .map(|f| f.routes)
            .unwrap_or_default();
        if let Some(same) = routes.iter_mut().find(|r| r.id == route.id) {
            *same = route;
        } else {
            routes.push(route);
        }
        let doc = view.editor.document().unwrap();
        let preview = doc
            .plan_functions(routes.iter().map(Route::edit).collect())
            .and_then(|plan| {
                let changes = doc.planned_control_changes(&plan)?;
                let mut rows = vec![];
                for r in &routes {
                    let &(before, after) = changes
                        .get(&r.id)
                        .ok_or_else(|| anyhow::anyhow!("Control contribution unavailable"))?;
                    rows.push(format!(
                        "{}   {} → {}",
                        r.label,
                        axis::number(before.into()),
                        axis::number(after.into())
                    ));
                }
                Ok((plan, rows.join("    •    ")))
            })
            .map_err(|e| e.to_string());
        self.output_form = Some(OutputForm {
            grid: None,
            at,
            routes,
            preview,
        });
        cx.notify();
    }

    pub(super) fn stage_property(
        &mut self,
        at: Address,
        edits: Vec<FunctionEdit>,
        describe: impl FnOnce(&zipzi_editor_core::Document, &Preview) -> anyhow::Result<String>,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = self.owner.upgrade() else {
            return;
        };
        let view = host.read(cx);
        if !at.valid(view) {
            return;
        }
        let doc = view.editor.document().unwrap();
        let preview = doc
            .plan_functions(edits)
            .and_then(|plan| {
                let summary = describe(doc, &plan)?;
                Ok((plan, summary))
            })
            .map_err(|e| e.to_string());
        self.call_form = None;
        self.link_form = None;
        self.output_form = Some(OutputForm {
            grid: None,
            at,
            routes: Vec::new(),
            preview,
        });
        cx.notify();
    }

    pub(super) fn output_preview(&mut self, cx: &Context<Self>) -> Option<AnyElement> {
        let form = self.output_form.as_ref()?;
        if !self
            .owner
            .upgrade()
            .is_some_and(|host| form.at.valid(host.read(cx)))
        {
            self.output_form = None;
            return None;
        }
        let (message, color) = match &form.preview {
            Ok((_, summary)) => (summary.clone(), cx.theme().primary),
            Err(error) => (error.clone(), cx.theme().red),
        };
        Some(
            div()
                .id("output-preview")
                .test_support()
                .w_full()
                .flex()
                .items_center()
                .gap_2()
                .p_1()
                .flex_shrink_0()
                .children(
                    form.grid
                        .as_ref()
                        .and_then(|grid| grid.picker(&self.owner, &form.at, cx)),
                )
                .child(
                    div()
                        .id("output-summary")
                        .min_w_0()
                        .flex_1()
                        .overflow_x_scroll()
                        .text_color(color)
                        .child(message),
                )
                .child(
                    Button::new("output-apply")
                        .small()
                        .label(format!(
                            "{} ({})",
                            t!("timeline.apply_change"),
                            form.routes.len().max(1)
                        ))
                        .disabled(form.preview.is_err())
                        .on_click(cx.listener(|this, _, w, cx| {
                            if let Some(OutputForm {
                                at,
                                preview: Ok((plan, _)),
                                ..
                            }) = this.output_form.take()
                            {
                                this.dismiss_add(w, cx);
                                at.publish(this.owner.clone(), plan, w, cx);
                            }
                            cx.notify();
                        })),
                )
                .child(
                    Button::new("output-cancel")
                        .ghost()
                        .xsmall()
                        .icon(IconName::X)
                        .on_click(cx.listener(|this, _, w, cx| {
                            this.dismiss_add(w, cx);
                            this.output_form = None;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }
}

impl Address {
    pub(super) fn publish(
        &self,
        owner: WeakEntity<EditorView>,
        plan: Preview,
        w: &mut Window,
        cx: &mut App,
    ) {
        let at = self.clone();
        // Settling focused inputs reads the timeline itself.
        w.defer(cx, move |w, cx| {
            let _ = owner.update(cx, |o, cx| {
                if !at.valid(o) || !o.prepare_property_inputs(at.document, w, cx) || !at.valid(o) {
                    return;
                }
                let result = o.editor.execute_function(at.document, &plan).map(|_| ());
                o.complete_edit(result, cx);
            });
        });
    }
}
