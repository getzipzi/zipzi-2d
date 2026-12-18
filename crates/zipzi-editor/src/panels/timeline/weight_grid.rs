//! Weight tables are ordinary scalar calls. Keep the parameter picker and
//! the computed result on the same pending application edit.
use super::{
    calls::{Address, Field, confirm, confirm_preview},
    *,
};
use uuid::Uuid;
use zipzi_core::{
    BindingSample, ParameterKind,
    function::{
        Argument, CHARACTER_INSTANCE, FunctionArgument, FunctionDef, FunctionEdit, FunctionValue,
        GridAxis, GridLayout, SampleTable, ScalarCell, Unit,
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
        let layout = GridLayout::new(&axes);
        let cells = (0..layout.row_count().expect("2 × 2"))
            .map(|slot| ScalarCell {
                samples: layout
                    .coordinates(slot)
                    .unwrap()
                    .map(|(_, s)| s.id.clone())
                    .collect(),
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
                grid: zipzi_core::function::input::ScalarGrid {
                    unit: Unit::Weight,
                    axes,
                    cells,
                },
            },
            binding.connect(FunctionValue::Output {
                call,
                output: SampleTable::VALUE.into(),
            }),
        ];
        panel.stage_property(
            at,
            edits,
            |doc, plan| {
                let (before, after) = doc.planned_control_values(plan, &self.application)?;
                Ok(format!(
                    "{old} → 2 × 2   {} = {}    {} → {}",
                    t!("timeline.control_weight"),
                    axis::number(initial.into()),
                    axis::number(before.into()),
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

fn references(model: &DocumentState, function: &str) -> String {
    let Some(program) = model.function_program() else {
        return String::new();
    };
    let calls = program
        .call_sites(function)
        .map(|(owner, c)| format!("{owner}/{}", c.id))
        .collect::<Vec<_>>();
    format!(
        "{} ({}) {}",
        t!("timeline.grid_references"),
        calls.len(),
        calls.join(", ")
    )
}

fn table<'a>(doc: &'a DocumentState, function: &str) -> anyhow::Result<&'a SampleTable> {
    let Some(FunctionDef::Table(grid)) = doc.function_definition(function) else {
        anyhow::bail!("MISSING_SCALAR_GRID")
    };
    anyhow::ensure!(
        grid.scalar(SampleTable::VALUE).is_some(),
        "MISSING_SCALAR_GRID"
    );
    Ok(grid)
}

// The next menu reads the previous preview's immutable snapshot. Keep the
// commands (including generated sample IDs) so the final draft has one undo.
#[derive(Clone)]
struct GridBatch {
    model: DocumentState,
    call: String,
    edits: Vec<FunctionEdit>,
    changes: Vec<String>,
}

pub(super) struct GridReview {
    pub plan: zipzi_editor_core::EditPreview<zipzi_editor_core::FunctionTarget>,
    pub description: String,
    next: GridBatch,
}

impl GridReview {
    pub(super) fn menu(
        &self,
        menu: PopupMenu,
        at: &Address,
        owner: &WeakEntity<EditorView>,
        panel: &WeakEntity<FunctionEditor>,
    ) -> PopupMenu {
        self.next.menu(compact::menu(menu), at, owner, panel)
    }
}

#[derive(Clone, Copy)]
enum SampleAction {
    Insert,
    Move,
    Delete,
}

impl SampleAction {
    fn item(
        self,
        menu: PopupMenu,
        axis: &GridAxis,
        name: &str,
        function: &str,
        batch: &GridBatch,
        at: &Address,
        owner: &WeakEntity<EditorView>,
    ) -> PopupMenu {
        let batch = batch.clone();
        let name = name.to_owned();
        let n = axis.samples.len();
        let (key, verb) = match self {
            Self::Insert => ("insert", t!("timeline.grid_insert_sample")),
            Self::Move => ("move", t!("timeline.grid_move_sample")),
            Self::Delete => ("delete", t!("timeline.grid_delete_sample")),
        };
        let title = format!("{verb} · {name}");
        let key = SharedString::from(format!("weight-grid-{key}-{}", axis.id));
        let label = title.clone();
        let (axis_id, function, at, host) = (
            axis.id.clone(),
            function.to_owned(),
            at.clone(),
            owner.clone(),
        );
        // For large tables the menu stays bounded. Sample numbers are one-based
        // and are resolved on the captured source, never used as identities.
        let initial = n / 2;
        let field = match self {
            Self::Insert => {
                let pair = axis
                    .samples
                    .windows(2)
                    .max_by(|a, b| (a[1].value - a[0].value).total_cmp(&(b[1].value - b[0].value)))
                    .unwrap();
                Field::Number(
                    pair[0].value * 0.5 + pair[1].value * 0.5,
                    axis.samples[0].value,
                    axis.samples[n - 1].value,
                )
            }
            Self::Move => Field::Name(format!("{} = {}", initial + 1, axis.samples[initial].value)),
            Self::Delete => Field::Name((initial + 1).to_string()),
        };
        menu.item(
            PopupMenuItem::element(move |_, _| {
                div().id(key.clone()).test_support().child(label.clone())
            })
            .on_click(move |_, w, cx| {
                let (batch, name) = (batch.clone(), name.clone());
                let (function, axis_id, sample_id) = (function.clone(), axis_id.clone(), id());
                confirm_preview(
                    host.clone(),
                    at.clone(),
                    title.clone(),
                    field.clone(),
                    move |doc, text| {
                        let old = table(&batch.model, &function)?;
                        let layout = GridLayout::new(&old.axes);
                        let axis = layout
                            .active()
                            .find(|a| a.id == axis_id)
                            .ok_or_else(|| anyhow::anyhow!("MISSING_AXIS"))?;
                        let lookup = |index: &str| {
                            index
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|i| i.checked_sub(1))
                                .and_then(|i| axis.samples.get(i))
                                .ok_or_else(|| anyhow::anyhow!("1…{n}"))
                        };
                        let (edit, change) = match self {
                            Self::Insert => (
                                FunctionEdit::InsertScalarSample {
                                    function: function.clone(),
                                    axis: axis_id.clone(),
                                    sample: BindingSample {
                                        id: sample_id.clone(),
                                        value: text.parse()?,
                                    },
                                },
                                format!("+ {text}"),
                            ),
                            Self::Move => {
                                let (index, value) = text.split_once('=').ok_or_else(|| {
                                    anyhow::anyhow!(
                                        "{} (1…{n}) = …",
                                        t!("timeline.grid_sample_index")
                                    )
                                })?;
                                let sample = lookup(index)?;
                                (
                                    FunctionEdit::MoveScalarSample {
                                        function: function.clone(),
                                        sample_id: sample.id.clone(),
                                        value: value.trim().parse()?,
                                    },
                                    format!(
                                        "{} 1…{n} · {} → {}",
                                        t!("timeline.grid_sample_index"),
                                        sample.value,
                                        value.trim()
                                    ),
                                )
                            }
                            Self::Delete => {
                                let sample = lookup(text)?;
                                (
                                    FunctionEdit::DeleteScalarSample {
                                        function: function.clone(),
                                        sample_id: sample.id.clone(),
                                    },
                                    format!(
                                        "{} 1…{n} · {} {}",
                                        t!("timeline.grid_sample_index"),
                                        t!("timeline.grid_delete_sample"),
                                        sample.value
                                    ),
                                )
                            }
                        };
                        let mut next = batch.clone();
                        next.edits.push(edit);
                        let plan = doc.plan_functions(next.edits.clone())?;
                        next.model = plan.snapshot().snapshot.document().clone();
                        let new = table(&next.model, &function)?;
                        let target = new.axes.iter().find(|a| a.id == axis_id).unwrap();
                        let range = |a: &GridAxis| {
                            format!(
                                "[{} … {}]",
                                a.samples[0].value,
                                a.samples.last().unwrap().value
                            )
                        };
                        next.changes.push(format!(
                            "{name} · {change}    {} → {}    {} → {}    {} {}",
                            range(axis),
                            range(target),
                            old.outputs[SampleTable::VALUE].cells(),
                            new.outputs[SampleTable::VALUE].cells(),
                            layout.slice_size(&axis_id).unwrap(),
                            t!("timeline.grid_affected_cells"),
                        ));
                        let description = format!(
                            "{}    {}",
                            next.changes.join("  /  "),
                            references(&next.model, &function)
                        );
                        Ok(GridReview {
                            plan,
                            description,
                            next,
                        })
                    },
                    w,
                    cx,
                );
            }),
        )
    }
}

pub(super) fn edit_table(
    menu: PopupMenu,
    model: &DocumentState,
    source: &FunctionValue,
    at: &Address,
    owner: &WeakEntity<EditorView>,
    panel: &WeakEntity<FunctionEditor>,
) -> PopupMenu {
    let FunctionValue::Output { call, .. } = source else {
        return menu;
    };
    GridBatch {
        model: model.clone(),
        call: call.clone(),
        edits: Vec::new(),
        changes: Vec::new(),
    }
    .menu(menu, at, owner, panel)
}

impl GridBatch {
    fn menu(
        &self,
        menu: PopupMenu,
        at: &Address,
        owner: &WeakEntity<EditorView>,
        panel: &WeakEntity<FunctionEditor>,
    ) -> PopupMenu {
        let model = &self.model;
        let Some(call) = model
            .function_calls(CHARACTER_INSTANCE)
            .find(|c| c.id == self.call)
        else {
            return menu;
        };
        let Some(FunctionDef::Table(grid)) = model.function_definition(&call.function_id) else {
            return menu;
        };
        let Some((_, values)) = grid.scalar(SampleTable::VALUE) else {
            return menu;
        };
        let layout = GridLayout::new(&grid.axes);
        let active = layout.active().collect::<Vec<_>>();
        let uses = references(model, &call.function_id);
        let name = |axis: &GridAxis| match call.arguments.get(&axis.id) {
            Some(Argument::Input(p)) => model
                .parameter(p)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| p.clone()),
            _ => axis.id.clone(),
        };
        let mut menu = menu.scrollable(true);
        for axis in &active {
            if axis.samples.len() > 1 {
                menu = SampleAction::Insert.item(
                    menu,
                    axis,
                    &name(axis),
                    &call.function_id,
                    self,
                    at,
                    owner,
                );
            }
        }
        for (i, axis) in grid.axes.iter().enumerate().skip(1) {
            let mut axis_ids = grid.axes.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
            axis_ids.swap(i - 1, i);
            let text = format!("{} · {}", t!("timeline.grid_reorder_axis"), name(axis));
            let key = SharedString::from(format!("weight-grid-reorder-{}", axis.id));
            let mut edits = self.edits.clone();
            edits.push(FunctionEdit::ReorderScalarAxes {
                function: call.function_id.clone(),
                axis_ids,
            });
            let mut names = grid.axes.iter().map(&name).collect::<Vec<_>>();
            let before = names.join(" × ");
            names.swap(i - 1, i);
            let mut changes = self.changes.clone();
            changes.push(format!(
                "{before} → {}    {} {}",
                names.join(" × "),
                values.len(),
                t!("timeline.grid_affected_cells")
            ));
            let summary = format!("{}    {uses}", changes.join("  /  "));
            let (at, panel) = (at.clone(), panel.clone());
            menu = menu.item(
                PopupMenuItem::element(move |_, _| {
                    div().id(key.clone()).test_support().child(text.clone())
                })
                .on_click(move |_, _, cx| {
                    let _ = panel.update(cx, |this, cx| {
                        this.stage_property(
                            at.clone(),
                            edits.clone(),
                            |_, _| Ok(summary.clone()),
                            cx,
                        )
                    });
                }),
            );
        }
        for axis in &active {
            menu = SampleAction::Move.item(
                menu,
                axis,
                &name(axis),
                &call.function_id,
                self,
                at,
                owner,
            );
            if axis.samples.len() > 1 {
                menu = SampleAction::Delete.item(
                    menu,
                    axis,
                    &name(axis),
                    &call.function_id,
                    self,
                    at,
                    owner,
                );
            }
        }
        if !self.edits.is_empty() {
            return menu;
        }
        // Bound the number of popup views. For large grids, enter a tuple
        // of one-based sample indices and resolve it to stable IDs on submit.
        if values.len() > 64 {
            let dims = active
                .iter()
                .map(|a| format!("{} (1…{})", name(a), a.samples.len()))
                .collect::<Vec<_>>()
                .join(", ");
            let example = vec!["1"; active.len()].join(", ");
            let label = format!("{dims} = {}    {uses}", t!("timeline.control_weight"));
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
                            let Some(FunctionDef::Table(grid)) =
                                model.function_definition(&function)
                            else {
                                anyhow::bail!("MISSING_FUNCTION")
                            };
                            let (indices, value) = s
                                .split_once('=')
                                .ok_or_else(|| anyhow::anyhow!("INVALID_GRID_POINT"))?;
                            let indices = indices
                                .split(',')
                                .map(|n| n.trim().parse::<usize>().ok()?.checked_sub(1))
                                .collect::<Option<Vec<_>>>()
                                .ok_or_else(|| anyhow::anyhow!("INVALID_GRID_POINT"))?;
                            let samples = GridLayout::new(&grid.axes)
                                .indexed_address(&indices)
                                .ok_or_else(|| anyhow::anyhow!("INVALID_GRID_POINT"))?;
                            Ok(FunctionEdit::SetScalarCell {
                                output: "value".into(),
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
        for (slot, &value) in values.iter().enumerate() {
            let label = layout
                .coordinates(slot)
                .unwrap()
                .map(|(a, s)| format!("{} {}", name(a), axis::number(s.value.into())))
                .collect::<Vec<_>>()
                .join(" · ");
            let text = format!("{label}   = {}", axis::number(value.into()));
            let samples = layout.address(slot).unwrap();
            let desc = format!("{}    {uses}", t!("timeline.control_weight"));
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
                        desc.clone(),
                        Field::Number(value, 0., 1.),
                        move |s| {
                            Ok(FunctionEdit::SetScalarCell {
                                output: "value".into(),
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
}
