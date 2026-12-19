//! Resolve fixed demand sets into local slots once. Control playback, character
//! bones and ordered rig functions share the same execution engine. Only an
//! explicit consumer of a retained port needs an owned sample.
use super::*;
use std::ops::Range;

#[derive(Debug, Clone, Copy)]
enum Operand {
    Unrequested,
    Constant(f32),
    Parameter(usize),
    Local(usize),
    Output(usize),
}

#[derive(Debug, Clone)]
struct Node {
    owner: String,
    call: usize,
    parent: Option<usize>,
    args: Range<usize>,
    table_ports: Vec<String>,
}

#[derive(Debug)]
enum Operation {
    Call(usize, [u8; scalar::MAX_OPERANDS]),
    Apply {
        app: usize,
        mode: MixMode,
        target: usize,
        domain: ControlDomain,
        source: usize,
        weight: Operand,
    },
}

#[derive(Debug, Default)]
pub(super) struct Layout {
    nodes: Vec<Node>,
    args: Vec<(Operand, Option<Domain>)>,
    order: Vec<Operation>,
    // Root call index and port -> leaf occurrence.
    outputs: HashMap<usize, BTreeMap<String, usize>>,
}

type Ports<'a> = HashMap<(&'a str, &'a str), usize>;
type Inputs<'a> = HashMap<&'a str, Operand>;

fn operand(arg: &Argument, inputs: &Inputs<'_>, outputs: &Ports<'_>) -> Operand {
    match arg {
        Argument::Input(p) => inputs[p.as_str()],
        Argument::Constant { value, .. } => Operand::Constant(*value),
        Argument::Output { call_id, output_id } => {
            Operand::Output(outputs[&(call_id.as_str(), output_id.as_str())])
        }
    }
}

impl Node {
    fn call<'a>(&self, p: &'a FunctionProgram) -> &'a Call {
        let FunctionDef::Composite(c) = &p.graph.functions[&self.owner] else {
            unreachable!()
        };
        &c.calls[self.call]
    }
}

impl Layout {
    fn path(&self, p: &FunctionProgram, origin: usize) -> Vec<String> {
        let mut path = Vec::new();
        let mut next = Some(origin);
        while let Some(j) = next {
            let node = &self.nodes[j];
            path.push(node.call(p).id.clone());
            next = node.parent;
        }
        path.reverse();
        path
    }

    pub(super) fn compile(p: &FunctionProgram) -> Option<Self> {
        let actor = &p.instances()[CHARACTER_INSTANCE];
        let root = &actor.function_id;
        let FunctionDef::Composite(c) = p.definition(root)? else {
            return None;
        };
        let inputs: Inputs = c
            .inputs
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.as_str(), Operand::Parameter(i)))
            .collect();
        let mut layout = Self::default();
        let mut ports = Ports::new();
        for step in p.controls.steps.iter() {
            match step {
                Step::Call(i, outputs) => {
                    let requested: Vec<_> = outputs.iter().map(String::as_str).collect();
                    let slots = layout.call(p, root, *i, None, &inputs, &ports, &requested)?;
                    for (port, slot) in outputs.iter().zip(slots) {
                        ports.insert((&c.calls[*i].id, port), slot);
                        layout
                            .outputs
                            .entry(*i)
                            .or_default()
                            .insert(port.clone(), slot);
                    }
                }
                Step::Apply(i, domain, mode) => {
                    let app = &actor.applications[*i];
                    let Some(input_id) = app.target.control_id() else {
                        unreachable!()
                    };
                    let Operand::Parameter(target) = inputs[input_id.as_str()] else {
                        unreachable!()
                    };
                    let export = &c.outputs[p.schedules[root].outputs[&app.output_id]];
                    layout.order.push(Operation::Apply {
                        app: *i,
                        mode: *mode,
                        target,
                        domain: *domain,
                        source: ports[&(export.call_id.as_str(), export.output_id.as_str())],
                        weight: app.weight().map_or(Operand::Constant(1.), |weight| {
                            operand(weight, &inputs, &ports)
                        }),
                    });
                }
            }
        }
        Some(layout)
    }

    // Bounded by Schedule::build. A definition with a very wide signature
    // can still expand many times. Fall back to the detailed interpreter if
    // the flattened argument table would exceed the expansion budget.
    fn call(
        &mut self,
        p: &FunctionProgram,
        owner: &str,
        i: usize,
        parent: Option<usize>,
        inputs: &Inputs<'_>,
        ports: &Ports<'_>,
        requested: &[&str],
    ) -> Option<Vec<usize>> {
        let FunctionDef::Composite(scope) = p.definition(owner)? else {
            unreachable!()
        };
        let call = &scope.calls[i];
        let id = &call.function_id;
        let def = p.definition(id)?;
        let start = self.args.len();
        if start + call.arguments.len() > MAX_EXPANDED_CALLS {
            return None;
        }
        let index = self.nodes.len();
        self.nodes.push(Node {
            owner: owner.into(),
            call: i,
            parent,
            args: start..start + call.arguments.len(),
            table_ports: vec![],
        });
        // Preserve map order for inactive prefixes and retained argument traces.
        // Resolve the numerical signature only once, outside the playback loop.
        let mut slots = [0; scalar::MAX_OPERANDS];
        if let FunctionDef::ScalarOp(op) = def {
            for (i, (port, _)) in op.ports().enumerate() {
                slots[i] = call.arguments.keys().position(|id| id == port)? as u8;
            }
        }
        self.order.push(Operation::Call(index, slots));
        let FunctionDef::Composite(c) = def else {
            let domain = match def {
                FunctionDef::Curve(curve) => curve.signature.map(|s| s.domain),
                _ => None,
            };
            self.args.extend(
                call.arguments
                    .values()
                    .map(|a| (operand(a, inputs, ports), domain)),
            );
            if matches!(def, FunctionDef::Table(_)) {
                // Adjacent slots retain distinct results but share the same
                // occurrence, argument range, path and grid expansion.
                let end = index + requested.len();
                if end > MAX_EXPANDED_CALLS || requested.is_empty() {
                    return None;
                }
                self.nodes.resize(end, self.nodes[index].clone());
                self.nodes[index].table_ports = requested.iter().map(|s| (*s).to_owned()).collect();
                return Some((index..end).collect());
            }
            return Some(vec![index; requested.len()]);
        };
        let schedule = &p.schedules[id];
        let mut local = Inputs::new();
        for (name, a) in &call.arguments {
            local.insert(name.as_str(), Operand::Local(self.args.len()));
            let source = if requested
                .iter()
                .any(|port| schedule.reads_input(name, port))
            {
                operand(a, inputs, ports)
            } else {
                Operand::Unrequested
            };
            self.args.push((source, None));
        }
        for input in &c.inputs {
            let Operand::Local(slot) = local[input.id.as_str()] else {
                unreachable!()
            };
            self.args[slot].1 = Some(input.domain);
        }
        let exports = requested
            .iter()
            .map(|&port| {
                let e = &c.outputs[schedule.outputs[port]];
                (schedule.calls[&e.call_id], e.output_id.as_str())
            })
            .collect::<Vec<_>>();
        self.composite(p, id, Some(index), &local, &exports)
    }

    fn composite(
        &mut self,
        p: &FunctionProgram,
        id: &str,
        parent: Option<usize>,
        local: &Inputs<'_>,
        exports: &[(usize, &str)],
    ) -> Option<Vec<usize>> {
        let FunctionDef::Composite(c) = p.definition(id)? else {
            return None;
        };
        let schedule = &p.schedules[id];
        let mut demand = vec![HashSet::new(); c.calls.len()];
        for &(i, port) in exports {
            demand[i].insert(port);
        }
        schedule.propagate_demand(c, &mut demand, &p.schedules, |_, _| {});
        let mut results = Ports::new();
        for &j in &schedule.order {
            if demand[j].is_empty() {
                continue;
            }
            let ids: Vec<_> = demand[j].iter().copied().collect();
            let slots = self.call(p, id, j, parent, local, &results, &ids)?;
            for (port, slot) in ids.into_iter().zip(slots) {
                results.insert((&c.calls[j].id, port), slot);
            }
        }
        Some(
            exports
                .iter()
                .map(|&(i, port)| results[&(c.calls[i].id.as_str(), port)])
                .collect(),
        )
    }
}

/// Pure numerical outputs in caller order, followed by any local weight ports.
/// Bind only to a fixed request. A partial rig or retained control inputs still
/// need demand propagation for that specific evaluation.
#[derive(Debug)]
pub(crate) struct ScalarPlan {
    layout: Layout,
    slots: Vec<usize>,
}

impl ScalarPlan {
    pub(crate) fn compile(
        p: &FunctionProgram,
        root: &str,
        outputs: &[&str],
        weights: &[(usize, &str)],
    ) -> Option<Self> {
        p.check_outputs(root, outputs).ok()?;
        let FunctionDef::Composite(c) = p.definition(root)? else {
            return None;
        };
        let schedule = &p.schedules[root];
        let mut exports = Vec::with_capacity(outputs.len() + weights.len());
        for &port in outputs {
            let e = &c.outputs[*schedule.outputs.get(port)?];
            exports.push((schedule.calls[&e.call_id], e.output_id.as_str()));
        }
        exports.extend_from_slice(weights);
        let inputs = c
            .inputs
            .iter()
            .enumerate()
            .map(|(i, port)| (port.id.as_str(), Operand::Parameter(i)))
            .collect();
        let mut layout = Layout::default();
        let slots = layout.composite(p, root, None, &inputs, &exports)?;
        Some(Self { layout, slots })
    }

    pub(crate) fn sample(
        &self,
        p: &FunctionProgram,
        root: &str,
        inputs: &Arguments,
    ) -> Result<Vec<Option<f32>>, Status> {
        let FunctionDef::Composite(c) = &p.graph.functions[root] else {
            unreachable!()
        };
        let mut workspace = ControlWorkspace::default();
        for port in &c.inputs {
            let err = |code: &str| Status::error(code, format!("{root}/{}", port.id));
            let &v = inputs
                .get(&port.id)
                .ok_or_else(|| err("MISSING_FUNCTION_INPUT"))?;
            workspace
                .parameters
                .push(checked_coordinate(root, port, v, &[])?);
        }
        if inputs.len() != c.inputs.len() {
            return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", root));
        }
        workspace.execute(p, &self.layout)?;
        Ok(self
            .slots
            .iter()
            .map(|&slot| workspace.next.slots[slot].value.scalar())
            .collect())
    }
}

#[derive(Clone, Copy, Debug)]
struct ResultSlot {
    // First inactive ancestor, or this occurrence. An inactive call exposes
    // only the prefix of its arguments that was resolved before the gap.
    origin: usize,
    filled: usize,
    value: SampleValue,
    contribution: Option<f32>,
}

#[derive(Debug, Default, Clone)]
pub(super) struct Results {
    args: Vec<Option<f32>>,
    slots: Vec<ResultSlot>,
}

impl Results {
    pub(super) fn estimated_bytes(&self) -> usize {
        self.args.capacity() * size_of::<Option<f32>>()
            + self.slots.capacity() * size_of::<ResultSlot>()
    }

    fn read(&self, source: Operand, parameters: &[f32]) -> Option<f32> {
        match source {
            Operand::Parameter(n) => Some(parameters[n]),
            Operand::Constant(x) => Some(x),
            Operand::Unrequested => None,
            Operand::Local(n) => self.args[n],
            Operand::Output(n) => self.slots[n].value.scalar(),
        }
    }
}

/// Scratch belongs to one playback evaluator. Published results are swapped
/// out only after a successful pass and never mutated while a checkpoint owns them.
#[derive(Default)]
pub struct ControlWorkspace {
    grid: GridScratch,
    parameters: Vec<f32>,
    next: Results,
}

impl ControlWorkspace {
    /// Evaluate the ordinary playback pass. For contribution inspection use
    /// FunctionProgram::apply_controls with the frozen pre-physics inputs.
    pub fn advance(
        &mut self,
        p: &FunctionProgram,
        values: &mut Arguments,
        frame: &mut Option<Arc<ControlFrame>>,
    ) -> Result<(), Status> {
        if !p.drives_controls() {
            *frame = None;
            return Ok(());
        }
        let Some(layout) = p.controls.layout.get_or_init(|| Layout::compile(p)) else {
            *frame = Some(Arc::new(p.apply_controls(values)?));
            return Ok(());
        };
        let instance = &p.instances()[CHARACTER_INSTANCE];
        let FunctionDef::Composite(c) = &p.graph.functions[&instance.function_id] else {
            unreachable!()
        };
        self.parameters.clear();
        for id in values.keys() {
            if !instance.drivers.contains_key(id) {
                return Err(Status::error("MISSING_PARAMETER", id));
            }
        }
        for port in &c.inputs {
            self.parameters.push(control_input(port, values)?);
        }
        self.execute(p, layout)?;
        let results = &mut self.next;
        // Commit only after the last application succeeds. Keep an existing
        // parameter map and its owned IDs on a warmed preview.
        for (port, &value) in c.inputs.iter().zip(&self.parameters) {
            if let Some(v) = values.get_mut(&port.id) {
                *v = value;
            } else {
                values.insert(port.id.clone(), value);
            }
        }
        let published = match frame.as_mut().and_then(Arc::get_mut) {
            Some(f) if Arc::ptr_eq(&f.plan, &p.controls) && f.compact.is_some() => f,
            _ => Arc::get_mut(frame.insert(Arc::new(ControlFrame {
                compact: Some(Results::default()),
                ..ControlFrame::new(&p.controls)
            })))
            .unwrap(),
        };
        std::mem::swap(results, published.compact.as_mut().unwrap());
        // Prime both sides on the first pass, including after a checkpoint
        // retains the previous publication.
        results.args.clear();
        results.args.reserve(layout.args.len());
        results.slots.clear();
        results.slots.reserve(layout.nodes.len());
        Ok(())
    }

    fn execute(&mut self, p: &FunctionProgram, layout: &Layout) -> Result<(), Status> {
        let results = &mut self.next;
        results.args.resize(layout.args.len(), None);
        results.slots.clear();
        results.slots.reserve(layout.nodes.len());
        for op in &layout.order {
            match *op {
                Operation::Call(i, slots) => {
                    let node = &layout.nodes[i];
                    if let Some(parent) = node.parent {
                        let entry = results.slots[parent];
                        if entry.origin != parent || entry.filled != layout.nodes[parent].args.len()
                        {
                            results
                                .slots
                                .extend(std::iter::repeat_n(entry, node.table_ports.len().max(1)));
                            continue;
                        }
                    }
                    let mut result = ResultSlot {
                        origin: i,
                        filled: 0,
                        value: SampleValue::Inactive,
                        contribution: None,
                    };
                    for j in node.args.clone() {
                        let (source, domain) = layout.args[j];
                        let x = results.read(source, &self.parameters);
                        if x.is_none() && !matches!(domain, Some(Domain::Value { .. })) {
                            break;
                        }
                        results.args[j] = x;
                        result.filled += 1;
                    }
                    if result.filled == node.args.len() {
                        // Only an active occurrence enters the callee's domain.
                        // Inactive samples expose the caller's raw prefix.
                        for j in node.args.clone() {
                            if let (Some(domain), Some(value)) = (layout.args[j].1, results.args[j])
                            {
                                if !domain.is_axis() && !domain.contains(value) {
                                    let call = node.call(p);
                                    let formal =
                                        call.arguments.keys().nth(j - node.args.start).unwrap();
                                    return Err(Status::error(
                                        "INVALID_FUNCTION_VALUE",
                                        format!(
                                            "{}/{formal} via {}",
                                            call.function_id,
                                            layout.path(p, i).join("/")
                                        ),
                                    ));
                                }
                                results.args[j] = Some(coordinate(domain, value));
                            }
                        }
                        let FunctionDef::Composite(scope) = &p.graph.functions[&node.owner] else {
                            unreachable!()
                        };
                        let call = &scope.calls[node.call];
                        let def = p.definition(&call.function_id).unwrap();
                        if !matches!(def, FunctionDef::Composite(_)) {
                            let args = &results.args[node.args.clone()];
                            if let FunctionDef::Table(t) = def {
                                p.tables[&call.function_id].select(
                                    t,
                                    scope,
                                    call,
                                    &mut self.grid,
                                    |port| {
                                        let index = call
                                            .arguments
                                            .keys()
                                            .position(|id| id == port)
                                            .unwrap();
                                        args[index].unwrap()
                                    },
                                );
                                for port in &node.table_ports {
                                    result.value = sample_port(t, port, &self.grid)?;
                                    result.contribution = result.value.scalar();
                                    results.slots.push(result);
                                }
                                continue;
                            }
                            result.value = if let FunctionDef::ScalarOp(op) = def {
                                scalar::sample(&call.id, *op, |i| {
                                    args[usize::from(slots[i])].unwrap()
                                })
                                .map_err(|error| scalar::at(error, &layout.path(p, i)))?
                            } else {
                                p.leaf(scope, call, def, |port| {
                                    let index = call
                                        .arguments
                                        .keys()
                                        .position(|id| id == port)
                                        .expect("validated argument");
                                    args[index].unwrap()
                                })?
                            };
                            if !matches!(def, FunctionDef::Curve(curve) if args[0].unwrap() < curve.initial.time)
                            {
                                result.contribution = result.value.scalar();
                            }
                        }
                    }
                    results
                        .slots
                        .extend(std::iter::repeat_n(result, node.table_ports.len().max(1)));
                }
                Operation::Apply {
                    app,
                    mode,
                    target,
                    domain,
                    source,
                    weight,
                } => {
                    let w = match weight {
                        Operand::Output(n) => results.slots[n].contribution,
                        _ => results.read(weight, &self.parameters),
                    };
                    self.parameters[target] = blend_control(
                        &p.instances()[CHARACTER_INSTANCE].applications[app],
                        mode,
                        domain,
                        self.parameters[target],
                        results.slots[source].contribution,
                        w,
                    )?;
                }
            }
        }
        Ok(())
    }
}

impl ControlFrame {
    pub(in crate::function::program) fn retained(
        &self,
        p: &FunctionProgram,
        i: usize,
        ports: &HashSet<&str>,
    ) -> Option<Samples> {
        let Some(results) = &self.compact else {
            return self.samples.get(&i).cloned();
        };
        let layout = self.plan.layout.get()?.as_ref()?;
        let slots = layout.outputs.get(&i)?;
        let mut samples = Samples::new();
        for &port in ports {
            let Some(&slot) = slots.get(port) else {
                continue;
            };
            let result = results.slots[slot];
            let node = &layout.nodes[result.origin];
            let leaf = node.call(p);
            let path = layout.path(p, result.origin);
            let arguments = leaf
                .arguments
                .keys()
                .cloned()
                .zip(results.args[node.args.clone()].iter().copied())
                .take(result.filled)
                .filter_map(|(name, v)| v.map(|x| (name, x)))
                .collect();
            samples.insert(
                port.to_owned(),
                FunctionSample {
                    selection: None,
                    definition: leaf.function_id.clone(),
                    path,
                    arguments,
                    value: result.value,
                },
            );
        }
        Some(samples)
    }
}
