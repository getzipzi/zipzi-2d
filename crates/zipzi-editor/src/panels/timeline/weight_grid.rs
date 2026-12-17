//! Weight tables are ordinary scalar calls. Keep the parameter picker and
//! the computed result on the same pending application edit.
use super::{
    calls::{Address, Field, confirm},
    *,
};
use uuid::Uuid;
use zipzi_core::{
    BindingSample, ParameterKind,
    function::{
        Argument, CHARACTER_INSTANCE, FunctionArgument, FunctionDef, FunctionEdit, FunctionValue,
        GridAxis, ScalarCell, ScalarGrid, Unit,
    },
    state::DocumentState,
};

fn id() -> String {
    Uuid::new_v4().to_string()
}

#[derive(Clone)]
pub(super) struct GridSetup {
    application: String,
    inputs: [String; 2],
    before: f32,
}

impl GridSetup {
    fn candidates<'a>(
        model: &'a DocumentState,
        target: &'a str,
    ) -> impl Iterator<Item = &'a zipzi_core::Parameter> {
        model
            .parameter_order()
            .iter()
            .filter_map(|id| model.parameter(id))
            .filter(move |p| {
                p.kind == ParameterKind::Normal && p.minimum < p.maximum && p.id != target
            })
    }

    pub(super) fn start(
        menu: PopupMenu,
        model: &DocumentState,
        application: &str,
        before: f32,
        at: &Address,
        panel: WeakEntity<FunctionEditor>,
    ) -> PopupMenu {
        let Some(target) = Self::target(model, application) else {
            return menu;
        };
        let mut candidates = Self::candidates(model, target);
        let (Some(x), Some(y)) = (candidates.next(), candidates.next()) else {
            return menu;
        };
        let setup = Self {
            application: application.into(),
            inputs: [x.id.clone(), y.id.clone()],
            before,
        };
        let at = at.clone();
        menu.item(
            PopupMenuItem::element(|_, _| {
                div()
                    .id("weight-grid-create")
                    .test_support()
                    .child(t!("timeline.grid_weight_create"))
            })
            .on_click(move |_, _, cx| {
                let _ = panel.update(cx, |this, cx| setup.clone().stage(this, at.clone(), cx));
            }),
        )
    }

    fn target<'a>(model: &'a DocumentState, application: &str) -> Option<&'a str> {
        let app = model
            .function_applications(CHARACTER_INSTANCE)
            .find(|a| a.id == application)?;
        let zipzi_core::function::Target::Control { input_id, .. } = &app.target else {
            return None;
        };
        Some(input_id)
    }

    fn stage(self, panel: &mut FunctionEditor, at: Address, cx: &mut Context<FunctionEditor>) {
        let Some(host) = panel.owner.upgrade() else {
            return;
        };
        if !at.valid(host.read(cx)) {
            return;
        }
        let model = host.read(cx).editor.document().unwrap().skeletal_document();
        let Some(binding) = model
            .function_program()
            .and_then(|p| p.weight_binding(&self.application).ok())
        else {
            return;
        };
        let old = super::drivers::source_name(&model, CHARACTER_INSTANCE, &binding.current);
        let initial = match binding.current {
            FunctionValue::Constant { value, .. } => value,
            _ => 1.,
        };
        let mut args = vec![];
        let mut axes = vec![];
        for input in &self.inputs {
            let Some(p) = model.parameter(input) else {
                return;
            };
            let port = id();
            axes.push(GridAxis {
                id: port.clone(),
                unassigned: false,
                samples: [p.minimum, p.maximum]
                    .map(|value| BindingSample { id: id(), value })
                    .into(),
            });
            args.push(FunctionArgument {
                port,
                value: FunctionValue::Input {
                    input: input.clone(),
                },
            });
        }
        let cells = (0..4)
            .map(|i| ScalarCell {
                samples: vec![
                    axes[0].samples[i % 2].id.clone(),
                    axes[1].samples[i / 2].id.clone(),
                ],
                value: initial,
            })
            .collect();
        let call = id();
        let edits = vec![
            FunctionEdit::AddScalarGrid {
                owner: CHARACTER_INSTANCE.into(),
                id: call.clone(),
                function: id(),
                arguments: args,
                grid: ScalarGrid {
                    unit: Unit::Weight,
                    axes,
                    cells,
                },
            },
            binding.connect(FunctionValue::Output {
                call,
                output: ScalarGrid::OUTPUT.into(),
            }),
        ];
        panel.stage_property(
            at,
            edits,
            |doc, plan| {
                let (_, after) = doc.planned_control_values(plan, &self.application)?;
                Ok(format!(
                    "{old} → 2 × 2   {} = {}    {} → {}",
                    t!("timeline.control_weight"),
                    axis::number(initial.into()),
                    axis::number(self.before.into()),
                    axis::number(after.into())
                ))
            },
            cx,
        );
        if let Some(form) = panel.output_form.as_mut() {
            form.grid = Some(self);
        }
    }

    pub(super) fn picker(
        &self,
        owner: &WeakEntity<EditorView>,
        at: &Address,
        cx: &Context<FunctionEditor>,
    ) -> Option<Div> {
        let model = owner
            .upgrade()?
            .read(cx)
            .editor
            .document()?
            .skeletal_document();
        let target = Self::target(&model, &self.application)?.to_owned();
        let mut row = div().flex().items_center().gap_1();
        for i in 0..2 {
            let label = format!(
                "{} · {}",
                ["X", "Y"][i],
                model.parameter(&self.inputs[i])?.name
            );
            let (target, model, at, setup, panel) = (
                target.clone(),
                model.clone(),
                at.clone(),
                self.clone(),
                cx.weak_entity(),
            );
            row = row.child(
                compact::button(Button::new(SharedString::from(format!(
                    "weight-grid-axis-{i}"
                ))))
                .label(label)
                .dropdown_menu(move |menu, _, _| {
                    let mut menu = compact::menu(menu).scrollable(true);
                    for p in Self::candidates(&model, &target) {
                        let (at, panel, mut next) = (at.clone(), panel.clone(), setup.clone());
                        if p.id == next.inputs[1 - i] {
                            next.inputs.swap(0, 1);
                        } else {
                            next.inputs[i] = p.id.clone();
                        }
                        let label = p.name.clone();
                        let key = SharedString::from(format!("weight-grid-input-{i}-{}", p.id));
                        menu = menu.item(
                            PopupMenuItem::element(move |_, _| {
                                div().id(key.clone()).test_support().child(label.clone())
                            })
                            .checked(p.id == setup.inputs[i])
                            .on_click(move |_, _, cx| {
                                let _ = panel.update(cx, |this, cx| {
                                    next.clone().stage(this, at.clone(), cx)
                                });
                            }),
                        );
                    }
                    menu
                }),
            );
        }
        Some(row)
    }
}

pub(super) fn edit_table(
    menu: PopupMenu,
    model: &DocumentState,
    source: &FunctionValue,
    at: &Address,
    owner: &WeakEntity<EditorView>,
) -> PopupMenu {
    let FunctionValue::Output { call, .. } = source else {
        return menu;
    };
    let Some(call) = model
        .function_calls(CHARACTER_INSTANCE)
        .find(|c| c.id == *call)
    else {
        return menu;
    };
    let Some(FunctionDef::ScalarGrid(grid)) = model.function_definition(&call.function_id) else {
        return menu;
    };
    let active = grid
        .axes
        .iter()
        .filter(|a| !a.unassigned)
        .collect::<Vec<_>>();
    let name = |axis: &GridAxis| match call.arguments.get(&axis.id) {
        Some(Argument::Input(p)) => model
            .parameter(p)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| p.clone()),
        _ => axis.id.clone(),
    };
    let mut menu = menu.scrollable(true);
    for axis in &active {
        let n = axis.samples.len();
        if n < 2 {
            continue;
        }
        let (lo, hi) = (axis.samples[0].value, axis.samples[n - 1].value);
        let pair = axis
            .samples
            .windows(2)
            .max_by(|a, b| (a[1].value - a[0].value).total_cmp(&(b[1].value - b[0].value)))
            .unwrap();
        let midpoint = pair[0].value * 0.5 + pair[1].value * 0.5;
        let title = format!("{} · {}", t!("timeline.grid_insert_sample"), name(axis));
        let desc = format!(
            "{} → {}  ({} … {})",
            grid.cells.len(),
            grid.cells.len() + grid.cells.len() / n,
            lo,
            hi
        );
        let key = SharedString::from(format!("weight-grid-insert-{}", axis.id));
        let (axis, function, at, host) = (
            axis.id.clone(),
            call.function_id.clone(),
            at.clone(),
            owner.clone(),
        );
        let text = title.clone();
        menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                div().id(key.clone()).test_support().child(text.clone())
            })
            .on_click(move |_, w, cx| {
                let (function, axis) = (function.clone(), axis.clone());
                confirm(
                    host.clone(),
                    at.clone(),
                    title.clone(),
                    desc.clone(),
                    Field::Number(midpoint, lo, hi),
                    move |s| {
                        Ok(FunctionEdit::InsertScalarSample {
                            function: function.clone(),
                            axis: axis.clone(),
                            sample: BindingSample {
                                id: id(),
                                value: s.parse()?,
                            },
                        })
                    },
                    w,
                    cx,
                );
            }),
        );
    }
    // Bound the number of popup views. For large grids, enter a tuple
    // of one-based sample indices and resolve it to stable IDs on submit.
    if grid.cells.len() > 64 {
        let dims = active
            .iter()
            .map(|a| format!("{} (1…{})", name(a), a.samples.len()))
            .collect::<Vec<_>>()
            .join(", ");
        let example = vec!["1"; active.len()].join(", ");
        let label = format!("{dims} = {}", t!("timeline.control_weight"));
        let (model, function, at, host) = (
            model.clone(),
            call.function_id.clone(),
            at.clone(),
            owner.clone(),
        );
        return menu.item(
            PopupMenuItem::element(|_, _| {
                div()
                    .id("weight-grid-coordinate")
                    .test_support()
                    .child(t!("timeline.grid_edit_coordinate"))
            })
            .on_click(move |_, w, cx| {
                let (function, model) = (function.clone(), model.clone());
                confirm(
                    host.clone(),
                    at.clone(),
                    t!("timeline.grid_edit_coordinate").into_owned(),
                    label.clone(),
                    Field::Name(format!("{example} = 1")),
                    move |s| {
                        let Some(FunctionDef::ScalarGrid(grid)) =
                            model.function_definition(&function)
                        else {
                            anyhow::bail!("MISSING_FUNCTION")
                        };
                        let (indices, value) = s
                            .split_once('=')
                            .ok_or_else(|| anyhow::anyhow!("INVALID_GRID_POINT"))?;
                        let mut indices = indices.split(',');
                        let mut samples = std::collections::BTreeMap::new();
                        for axis in grid.axes.iter().filter(|a| !a.unassigned) {
                            let sample = indices
                                .next()
                                .and_then(|n| n.trim().parse::<usize>().ok())
                                .and_then(|i| i.checked_sub(1))
                                .and_then(|i| axis.samples.get(i))
                                .ok_or_else(|| anyhow::anyhow!("INVALID_GRID_POINT"))?;
                            samples.insert(axis.id.clone(), sample.id.clone());
                        }
                        anyhow::ensure!(indices.next().is_none(), "INVALID_GRID_POINT");
                        Ok(FunctionEdit::SetScalarCell {
                            function: function.clone(),
                            samples,
                            value: value.trim().parse()?,
                        })
                    },
                    w,
                    cx,
                );
            }),
        );
    }
    for (slot, cell) in grid.cells.iter().enumerate() {
        let mut index = slot;
        let label = active
            .iter()
            .map(|a| {
                let x = a.samples[index % a.samples.len()].value;
                index /= a.samples.len();
                format!("{} {}", name(a), axis::number(x.into()))
            })
            .collect::<Vec<_>>()
            .join(" · ");
        let value = cell.value;
        let text = format!("{label}   = {}", axis::number(value.into()));
        let samples = active
            .iter()
            .zip(&cell.samples)
            .map(|(axis, s)| (axis.id.clone(), s.clone()))
            .collect::<std::collections::BTreeMap<_, _>>();
        let key = SharedString::from(format!("weight-grid-cell-{slot}"));
        let (function, host, at) = (call.function_id.clone(), owner.clone(), at.clone());
        menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                div().id(key.clone()).test_support().child(text.clone())
            })
            .on_click(move |_, w, cx| {
                let (function, samples) = (function.clone(), samples.clone());
                confirm(
                    host.clone(),
                    at.clone(),
                    label.clone(),
                    t!("timeline.control_weight").into_owned(),
                    Field::Number(value, 0., 1.),
                    move |s| {
                        Ok(FunctionEdit::SetScalarCell {
                            function: function.clone(),
                            samples: samples.clone(),
                            value: s.parse()?,
                        })
                    },
                    w,
                    cx,
                );
            }),
        );
    }
    menu
}
