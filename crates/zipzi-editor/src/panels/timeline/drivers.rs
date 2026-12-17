//! Property changes are reviewed against a frozen draft before publication.
use super::{calls::Address, *};
use zipzi_core::{
    function::{CHARACTER_INSTANCE, Domain, FunctionDef, FunctionEdit, FunctionValue, Unit},
    state::DocumentState,
};

pub(super) fn source_name(model: &DocumentState, owner: &str, source: &FunctionValue) -> String {
    let body = match model.function_program().and_then(|p| p.definition(owner)) {
        Some(FunctionDef::Composite(body)) => Some(body),
        _ => None,
    };
    match source {
        FunctionValue::Constant { value, .. } => axis::number((*value).into()),
        FunctionValue::Input { input } => body
            .and_then(|b| b.inputs.iter().find(|p| p.id == *input))
            .map_or(input, |p| &p.name)
            .clone(),
        FunctionValue::Output { call, output } => {
            let template = body
                .and_then(|b| b.calls.iter().find(|c| c.id == *call))
                .and_then(|c| model.function_catalog().get(&c.function_id));
            let name = template.map_or(call, |t| &t.name);
            let label = template
                .and_then(|t| t.output_names.get(output))
                .unwrap_or(output);
            format!("{name} · {label}")
        }
    }
}

impl FunctionEditor {
    pub(super) fn weight_sources(
        &self,
        model: &DocumentState,
        at: &Address,
        id: &str,
        target: &str,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let binding = model.function_program()?.weight_binding(id).ok()?;
        let old = source_name(model, CHARACTER_INSTANCE, &binding.current);
        let model = model.clone();
        let host = self.owner.clone();
        let panel = cx.weak_entity();
        let (id, target, at) = (id.to_owned(), target.to_owned(), at.clone());
        Some(
            compact::header_button(Button::new(SharedString::from(format!(
                "weight-source-{id}"
            ))))
            .ghost()
            .icon(IconName::SlidersHorizontal)
            .tooltip(t!("timeline.weight_source"))
            .accessibility_label(t!("timeline.weight_source").into_owned())
            .dropdown_menu(move |menu, w, cx| {
                let offer =
                    |menu: PopupMenu, key: String, label: String, edits: Vec<FunctionEdit>| {
                        let key = SharedString::from(key);
                        let summary = format!(
                            "{target} · {}  {old} → {label}",
                            t!("timeline.control_weight")
                        );
                        let (id, at, panel) = (id.clone(), at.clone(), panel.clone());
                        menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(key.clone()).test_support().child(label.clone())
                            })
                            .on_click(move |_, _, cx| {
                                let _ = panel.update(cx, |this, cx| {
                                    this.stage_property(
                                        at.clone(),
                                        edits.clone(),
                                        |doc, plan| {
                                            let (before, after) =
                                                doc.planned_control_values(plan, &id)?;
                                            Ok(format!(
                                                "{summary}    {} → {}",
                                                axis::number(before.into()),
                                                axis::number(after.into())
                                            ))
                                        },
                                        cx,
                                    );
                                });
                            }),
                        )
                    };
                let (owner, application) = (host.clone(), id.clone());
                let mut menu = compact::menu(menu).submenu(
                    t!("timeline.property_source").into_owned(),
                    w,
                    cx,
                    move |m, w, cx| {
                        super::source_picker::menu(
                            m,
                            owner.clone(),
                            zipzi_core::function::PropertyAddress::ApplicationWeight {
                                application: application.clone(),
                            },
                            w,
                            cx,
                        )
                    },
                );
                menu = super::weight_grid::GridSetup::start(menu, &model, &id, &at, panel.clone());
                menu = super::weight_grid::edit_table(
                    menu,
                    &model,
                    &binding.current,
                    &at,
                    &host,
                    &panel,
                );
                if let Some(original) = &binding.before_mapping {
                    menu = offer(
                        menu,
                        format!("weight-restore-{id}"),
                        t!("timeline.restore_mapping").into_owned(),
                        vec![binding.connect(original.clone())],
                    );
                }
                menu = offer(
                    menu,
                    format!("weight-base-{id}"),
                    format!("{} 1", t!("timeline.call_fixed")),
                    vec![binding.connect(FunctionValue::Constant {
                        unit: Unit::Weight,
                        value: 1.,
                    })],
                );
                menu = offer(
                    menu,
                    format!("weight-half-{id}"),
                    format!("{} × 0.5", t!("timeline.control_weight")),
                    binding.remap(binding.current.clone(), Unit::Weight, [0., 1.], [0., 0.5]),
                );
                let Some(program) = model.function_program() else {
                    return menu;
                };
                let Some(FunctionDef::Composite(scope)) = program.definition(CHARACTER_INSTANCE)
                else {
                    return menu;
                };
                for call in &scope.calls {
                    for (port, unit) in
                        program.sampleable_scalar_outputs(CHARACTER_INSTANCE, &call.id)
                    {
                        if unit != Unit::Weight {
                            continue;
                        }
                        let value = FunctionValue::Output {
                            call: call.id.clone(),
                            output: port.into(),
                        };
                        if value == binding.current {
                            continue;
                        }
                        let label = source_name(&model, CHARACTER_INSTANCE, &value);
                        menu = offer(
                            menu,
                            format!("weight-output-{}-{port}", call.id),
                            label,
                            vec![binding.connect(value)],
                        );
                    }
                }
                for input in &scope.inputs {
                    let Domain::Control(domain) = input.domain else {
                        continue;
                    };
                    if domain.minimum >= domain.maximum {
                        continue;
                    }
                    let source = FunctionValue::Input {
                        input: input.id.clone(),
                    };
                    let label = format!(
                        "{}  [{} … {}] → [0 … 1]",
                        input.name, domain.minimum, domain.maximum
                    );
                    menu = offer(
                        menu,
                        format!("weight-map-{}", input.id),
                        label,
                        binding.remap(
                            source,
                            Unit::Control,
                            [domain.minimum, domain.maximum],
                            [0., 1.],
                        ),
                    );
                }
                menu
            })
            .into_any_element(),
        )
    }
}
