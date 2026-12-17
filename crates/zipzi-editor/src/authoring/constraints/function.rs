//! An ordered call uses the same revision, candidate evaluation and undo boundary
//! as a constraint reorder. Closing the form never edits the model.
use super::*;
use crate::ui::{
    compact,
    form_dialog::{self, FormDialogOptions, FormDialogState, FormDialogView},
};
use gpui_kit::component::{
    ActiveTheme,
    button::Button,
    input::{Input, InputState},
    menu::DropdownMenu,
};
use zipzi_core::{
    function::{FunctionDef, Unit},
    state::DocumentState,
};
use zipzi_sdk::RigEdit;

pub(super) fn choices(
    mut menu: PopupMenu,
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    model: &DocumentState,
    selection: &[ObjectRef],
) -> PopupMenu {
    let Some(program) = model.function_program() else {
        return menu;
    };
    if model.bone_order().is_empty() {
        return menu;
    }
    for (key, item) in model.function_catalog() {
        if program.check_solver_function(key).is_err()
            || !program
                .scalar_outputs(key)
                .iter()
                .any(|(id, u)| *u == Unit::Degrees && !program.requires_session(key, id))
        {
            continue;
        }
        let key = key.clone();
        let owner = owner.clone();
        let predecessor = selection
            .iter()
            .find(|s| s.kind == ObjectKind::RigConstraint)
            .map(|s| s.id.clone());
        menu = menu.item(
            PopupMenuItem::new(format!(
                "{} · {}",
                t!("skeletal.constraint_function"),
                item.name
            ))
            .on_click(move |_, w, cx| {
                open(
                    owner.clone(),
                    context,
                    &key,
                    None,
                    predecessor.as_deref(),
                    w,
                    cx,
                );
            }),
        );
    }
    menu
}

struct Source {
    port: String,
    options: Vec<(String, SolverSource)>,
    selected: usize,
    number: Entity<InputState>,
}
struct Output {
    port: usize,
    bone: usize,
    weight: Entity<InputState>,
}
struct Binding {
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    state: FormDialogState,
    record: RigConstraint,
    creating: bool,
    sources: Vec<Source>,
    bones: Vec<(String, String)>,
    ports: Vec<String>,
    outputs: Vec<Output>,
    steps: Vec<(String, String)>,
    position: usize,
    required: usize,
}

pub(crate) fn open(
    owner: WeakEntity<EditorView>,
    context: AuthoringContext,
    function: &str,
    editing: Option<&str>,
    predecessor: Option<&str>,
    w: &mut Window,
    cx: &mut App,
) {
    if w.has_active_dialog(cx) {
        return;
    }
    let Ok(Some(model)) = owner.update(cx, |v, cx| {
        if v.editor.is_busy()
            || v.editor.editing_context() != Some(EditingContext::Modeling)
            || AuthoringContext::capture(&v.editor) != Some(context)
            || !v.prepare_property_inputs(context.editing.document, w, cx)
            || AuthoringContext::capture(&v.editor) != Some(context)
        {
            return None;
        }
        Some(v.editor.document()?.skeletal_document())
    }) else {
        return;
    };
    let Some(program) = model.function_program() else {
        return;
    };
    let Some(FunctionDef::Composite(body)) = program.definition(function) else {
        return;
    };
    let ports = program
        .scalar_outputs(function)
        .into_iter()
        .filter(|(id, u)| *u == Unit::Degrees && !program.requires_session(function, id))
        .map(|(id, _)| id.to_owned())
        .collect::<Vec<_>>();
    let bones = model
        .bone_order()
        .iter()
        .filter_map(|k| model.bone_record(k))
        .map(|r| {
            let label = model.part(r.part_id.as_str()).map_or_else(
                || r.bone.name.clone(),
                |part| format!("{} / {}", part.name, r.bone.name),
            );
            (label, r.bone.id.clone())
        })
        .collect::<Vec<_>>();
    if ports.is_empty() || bones.is_empty() {
        return;
    }
    let record = if let Some(key) = editing {
        let Some(c) = model.skeletal_constraint(key) else {
            return;
        };
        c.clone()
    } else {
        RigConstraint {
            id: uuid::Uuid::new_v4().to_string(),
            name: model.function_catalog()[function].name.clone(),
            target: function.into(),
            bones: vec![],
            kind: ConstraintKind::Function {
                inputs: Default::default(),
                outputs: vec![],
                after: None,
            },
            globals: vec![],
            setup: Default::default(),
            skin_required: false,
            legacy_spine_42: false,
        }
    };
    let ConstraintKind::Function {
        inputs,
        outputs: old,
        after,
    } = &record.kind
    else {
        return;
    };
    let steps = model
        .skeletal_constraint_order()
        .iter()
        .filter_map(|k| model.skeletal_constraint(k))
        .filter(|c| c.id != record.id)
        .map(|c| (c.name.clone(), c.id.clone()))
        .collect::<Vec<_>>();
    let index = |id: &str| steps.iter().position(|(_, key)| key == id).map(|n| n + 1);
    let position = model
        .skeletal_constraint_order()
        .iter()
        .position(|k| k == &record.id)
        .or_else(|| predecessor.and_then(index))
        .unwrap_or(steps.len());
    let required = after.as_deref().and_then(index).unwrap_or(0);
    let mut sources = vec![];
    for port in &body.inputs {
        let unit = port.domain.unit();
        let previous = inputs.get(&port.id);
        let fixed = match previous {
            Some(SolverSource::Constant { value, .. }) => *value,
            _ if unit == Unit::Weight => 1.,
            _ => 0.,
        };
        let mut options = vec![(
            t!("timeline.call_fixed").into_owned(),
            SolverSource::Constant { unit, value: fixed },
        )];
        match unit {
            Unit::Degrees => options.extend(bones.iter().map(|(name, id)| {
                (
                    format!("{name} ↻"),
                    SolverSource::LocalRotation { bone: id.clone() },
                )
            })),
            Unit::Control => options.extend(
                model
                    .parameter_order()
                    .iter()
                    .filter_map(|k| model.parameter(k))
                    .map(|p| {
                        (
                            p.name.clone(),
                            SolverSource::Parameter {
                                parameter: p.id.clone(),
                            },
                        )
                    }),
            ),
            _ => {}
        }
        let selected = options
            .iter()
            .position(|(_, s)| Some(s) == previous)
            .unwrap_or(0);
        sources.push(Source {
            port: port.id.clone(),
            options,
            selected,
            number: cx.new(|cx| InputState::new(w, cx).default_value(fixed.to_string())),
        });
    }
    let mut outputs = vec![];
    if editing.is_some() {
        for (bone, o) in record.bones.iter().zip(old) {
            outputs.push(Output {
                port: ports.iter().position(|k| k == &o.port).unwrap(),
                bone: 1 + bones.iter().position(|(_, id)| id == bone).unwrap(),
                weight: cx.new(|cx| InputState::new(w, cx).default_value(o.weight.to_string())),
            });
        }
    } else {
        for port in 0..ports.len() {
            outputs.push(Output {
                port,
                bone: 0,
                weight: cx.new(|cx| InputState::new(w, cx).default_value("1")),
            });
        }
    }
    let form = cx.new(|cx| {
        let mut state = FormDialogState::new(cx);
        state.set_validation(true, true);
        Binding {
            owner,
            context,
            state,
            record,
            creating: editing.is_none(),
            sources,
            bones,
            ports,
            outputs,
            steps,
            position,
            required,
        }
    });
    let initial_focus = form.read(cx).state.cancel_focus.clone();
    form_dialog::open(
        form,
        FormDialogOptions {
            title: format!("{} · {function}", t!("skeletal.constraint_function")),
            submit_label: t!("timeline.apply_change").into(),
            footer_id: "ordered-footer",
            cancel_id: "ordered-cancel",
            submit_id: "ordered-apply",
            initial_focus,
        },
        w,
        cx,
    );
}

impl FormDialogView for Binding {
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
        let mut constraint = self.record.clone();
        let ConstraintKind::Function {
            inputs,
            outputs,
            after,
        } = &mut constraint.kind
        else {
            unreachable!()
        };
        for input in &self.sources {
            let mut arg = input.options[input.selected].1.clone();
            if let SolverSource::Constant { value, .. } = &mut arg {
                *value = input.number.read(cx).value().trim().parse()?;
            }
            inputs.insert(input.port.clone(), arg);
        }
        *after = self
            .required
            .checked_sub(1)
            .map(|n| self.steps[n].1.clone());
        outputs.clear();
        constraint.bones.clear();
        for output in &self.outputs {
            if output.bone == 0 {
                continue;
            }
            constraint.bones.push(self.bones[output.bone - 1].1.clone());
            outputs.push(RotationOutput {
                port: self.ports[output.port].clone(),
                weight: output.weight.read(cx).value().trim().parse()?,
            });
        }
        anyhow::ensure!(!outputs.is_empty(), "{}", t!("timeline.assign_outputs"));
        let key = constraint.id.clone();
        let mut changes = vec![if self.creating {
            RigEdit::CreateConstraint { constraint }
        } else {
            RigEdit::PutConstraint { constraint }
        }];
        changes.push(RigEdit::MoveConstraint {
            id: key.clone(),
            index: self.position as u32,
        });
        self.owner.update(cx, |v, cx| -> anyhow::Result<()> {
            anyhow::ensure!(
                AuthoringContext::capture(&v.editor) == Some(self.context) && !v.editor.is_busy(),
                "{}",
                t!("timeline.call_stale")
            );
            let plan = v.editor.document().unwrap().plan_constraint_changes(
                &key,
                "Bind ordered function",
                changes,
            )?;
            v.editor
                .publish_skeletal_constraint(self.context.editing.document, &plan)?;
            v.redraw(cx);
            Ok(())
        })??;
        Ok(())
    }
}
fn picker(
    id: String,
    items: Vec<String>,
    chosen: usize,
    form: WeakEntity<Binding>,
    set: impl Fn(&mut Binding, usize) + Copy + 'static,
) -> impl IntoElement {
    Button::new(SharedString::from(id.clone()))
        .label(items[chosen].clone())
        .dropdown_menu(move |m, _, _| {
            let mut m = compact::menu(m).scrollable(true);
            for (i, label) in items.iter().enumerate() {
                let form = form.clone();
                let key = SharedString::from(format!("{id}-choice-{i}"));
                let label = label.clone();
                m = m.item(
                    PopupMenuItem::element(move |_, _| {
                        div().id(key.clone()).test_support().child(label.clone())
                    })
                    .on_click(move |_, _, cx| {
                        let _ = form.update(cx, |f, cx| {
                            set(f, i);
                            f.state.edited();
                            cx.notify()
                        });
                    }),
                );
            }
            m
        })
}
impl Render for Binding {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let labels = |first: String, items: &[(String, String)]| {
            std::iter::once(first)
                .chain(items.iter().map(|(l, _)| l.clone()))
                .collect()
        };
        let row = || div().flex().items_center().gap_2();
        let mut panel = div()
            .id("ordered-call")
            .track_focus(&self.state.focus)
            .flex()
            .flex_col()
            .gap_2()
            .max_h(px(390.))
            .overflow_y_scroll()
            .child(row().child(t!("skeletal.function_after")).child(picker(
                "ordered-position".into(),
                labels(t!("skeletal.function_start").into_owned(), &self.steps),
                self.position,
                cx.weak_entity(),
                |f, i| f.position = i,
            )))
            .child(row().child(t!("skeletal.function_require")).child(picker(
                "ordered-after".into(),
                labels(t!("skeletal.function_current").into_owned(), &self.steps),
                self.required,
                cx.weak_entity(),
                |f, i| f.required = i,
            )));
        for (n, input) in self.sources.iter().enumerate() {
            let choices = input.options.iter().map(|(name, _)| name.clone()).collect();
            panel = panel.child(
                row()
                    .child(input.port.clone())
                    .child(picker(
                        format!("ordered-input-{}", input.port),
                        choices,
                        input.selected,
                        cx.weak_entity(),
                        move |f, i| f.sources[n].selected = i,
                    ))
                    .when(input.selected == 0, |r| {
                        r.child(div().w(px(95.)).child(Input::new(&input.number)))
                    }),
            );
        }
        panel = panel.child(t!("skeletal.function_weight"));
        for (n, output) in self.outputs.iter().enumerate() {
            panel = panel.child(
                row()
                    .child(picker(
                        format!("ordered-port-{n}"),
                        self.ports.clone(),
                        output.port,
                        cx.weak_entity(),
                        move |f, i| f.outputs[n].port = i,
                    ))
                    .child("→")
                    .child(picker(
                        format!("ordered-bone-{n}"),
                        labels("—".into(), &self.bones),
                        output.bone,
                        cx.weak_entity(),
                        move |f, i| f.outputs[n].bone = i,
                    ))
                    .child(div().w(px(80.)).child(Input::new(&output.weight))),
            );
        }
        panel
            .child(
                Button::new("ordered-output-add")
                    .label(t!("skeletal.function_add_output"))
                    .on_click(cx.listener(|f, _, w, cx| {
                        f.outputs.push(Output {
                            port: 0,
                            bone: 0,
                            weight: cx.new(|cx| InputState::new(w, cx).default_value("1")),
                        });
                        cx.notify();
                    })),
            )
            .when_some(self.state.error.clone(), |d, e| {
                d.child(div().text_color(cx.theme().red).child(e))
            })
    }
}
