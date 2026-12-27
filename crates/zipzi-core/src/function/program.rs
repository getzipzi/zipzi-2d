//! Pure sampling of a frozen definition. The caller supplies every input,
//! chooses outputs and owns all clocks, event cursors, fades and mixing.
//! A call evaluates once per occurrence. Only immutable curves are shared.
use super::*;
use crate::curve::CompiledCurve;
use crate::evaluation::function_grid::GridScratch;
use crate::evaluation::table::{sample_port, TableAxes};
use std::collections::BTreeSet;
use std::sync::Arc;
mod connections;
mod properties;
mod readers;
pub use properties::{DisconnectPolicy, PropertySlot, ReadPosition};
pub use readers::{OutputReaders, Reader};
#[path = "controls.rs"]
mod controls;
pub use connections::{ConnectionSource, FunctionBinding, FunctionConnections};
pub(super) use controls::ControlPlan;
pub(crate) use controls::ScalarPlan;
pub use controls::{ControlContribution, ControlFrame, ControlWorkspace};

pub type Arguments = BTreeMap<String, f32>;
pub type Samples = BTreeMap<String, FunctionSample>;

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct FunctionSample {
    #[serde(skip)]
    pub(crate) selection: Option<Arc<GridScratch>>,
    pub path: Vec<String>,
    pub definition: String,
    pub arguments: Arguments,
    pub value: SampleValue,
}
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum SampleValue {
    /// Before the first sparse key, an inactive dependency or a stateful track.
    Inactive,
    Scalar {
        unit: Unit,
        value: f32,
    },
    /// Source and resolved coordinates for a target-specific sampler.
    Shape,
    Timeline {
        seconds: f32,
    },
}
impl FunctionSample {
    pub fn scalar(&self) -> Option<f32> {
        self.value.scalar()
    }
}
impl SampleValue {
    fn scalar(self) -> Option<f32> {
        if let SampleValue::Scalar { value, .. } = self {
            Some(value)
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct FunctionProgram {
    graph: Arc<FunctionGraph>,
    controls: Arc<ControlPlan>,
    // A drag keeps the already validated call topology. Only changed numeric
    // leaves and their compiled samplers differ from the base snapshot.
    numeric: BTreeMap<String, Arc<FunctionDef>>,
    resolved: std::sync::OnceLock<FunctionGraph>,
    shared_columns: Arc<std::sync::OnceLock<BTreeSet<PropertyKey>>>,
    schedules: Arc<HashMap<String, Schedule>>,
    uses: Arc<HashMap<String, FunctionUses>>,
    curves: Arc<HashMap<String, HashMap<u32, Arc<CompiledCurve>>>>,
    tables: Arc<HashMap<String, TableAxes>>,
    units: Arc<HashMap<String, Unit>>,
}

use zipzi_eval::function::{coordinate, timing};
fn checked_coordinate(id: &str, port: &Input, v: f32, path: &[String]) -> Result<f32, Status> {
    if !port.domain.is_axis() && !port.domain.contains(v) {
        return Err(Status::error(
            "INVALID_FUNCTION_VALUE",
            format!("{id}/{} via {}", port.id, path.join("/")),
        ));
    }
    if !v.is_finite() || (path.is_empty() && !port.domain.contains(v)) {
        return Err(Status::error(
            "INVALID_FUNCTION_COORDINATE",
            format!("{id}/{}", port.id),
        ));
    }
    Ok(coordinate(port.domain, v))
}

/// Optional view-only override. No attempt to invert the parent's time mapping.
#[derive(Debug, Default)]
struct Trace<'a> {
    path: &'a [String],
    inspect: Vec<HashSet<String>>,
    override_inputs: Option<&'a Arguments>,
    found: Option<Arguments>,
    controls: Option<&'a ControlFrame>,
    // Additional local weight ports sampled with the root's exported values.
    weights: &'a [(usize, &'a str)],
    weight_values: Vec<Option<f32>>,
}

#[cfg(test)]
pub(super) mod counters {
    std::thread_local! {pub static INVOCATIONS:std::cell::Cell<usize>=const{std::cell::Cell::new(0)};}
}
fn uses_fps(curve: &Curve) -> bool {
    curve.segments.iter().any(|s| {
        matches!(s.frame_step,
        zipzi_contract::motion_curve::MotionFrameStep::EveryFrames{frames} if frames>1)
    })
}

// Restricted time is a sampling argument. FPS affects only frame stepping.
// The same sizing pass is safe on an unvalidated graph during archive decode.
fn curve_domains(graph: &FunctionGraph) -> HashMap<&str, HashSet<u32>> {
    let mut result = HashMap::new();
    let mut stepped = HashMap::new();
    for def in graph.functions.values() {
        let FunctionDef::Composite(c) = def else {
            continue;
        };
        for call in &c.calls {
            let id = call.function_id.as_str();
            let Some(FunctionDef::Curve(curve)) = graph.functions.get(id) else {
                continue;
            };
            let rate = if *stepped.entry(id).or_insert_with(|| uses_fps(curve)) {
                timing(c, call, curve).0
            } else {
                1.
            };
            result
                .entry(id)
                .or_insert_with(HashSet::new)
                .insert(rate.to_bits());
        }
    }
    result
}

fn curve_bytes(graph: &FunctionGraph, domains: &HashMap<&str, HashSet<u32>>) -> usize {
    domains.iter().fold(0usize, |sum, (&id, rates)| {
        let FunctionDef::Curve(c) = &graph.functions[id] else {
            unreachable!()
        };
        let bytes = CompiledCurve::storage_bytes(&c.segments).saturating_add(
            std::mem::size_of::<CompiledCurve>() + 2 * std::mem::size_of::<usize>(),
        );
        sum.saturating_add(bytes.saturating_mul(rates.len()))
    })
}

impl FunctionProgram {
    pub fn compiled_curve_bytes(graph: &FunctionGraph) -> usize {
        curve_bytes(graph, &curve_domains(graph))
    }
    pub(crate) fn compiled_curves(&self) -> impl Iterator<Item = &Arc<CompiledCurve>> {
        self.curves.values().flat_map(|rates| rates.values())
    }

    pub fn compile(graph: Arc<FunctionGraph>) -> Result<Self, Status> {
        Self::compile_with_ranges(graph, &HashMap::new(), None)
    }
    pub(crate) fn compile_with_ranges(
        graph: Arc<FunctionGraph>,
        ranges: &HashMap<&str, MotionSourceRange>,
        previous: Option<&Self>,
    ) -> Result<Self, Status> {
        let LinkedGraph {
            schedules,
            uses,
            units,
            controls,
            ..
        } = routes(&graph, ranges)?;
        let uses = uses.into_iter().map(|(id, u)| (id.to_owned(), u)).collect();
        let units = units.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let domains = curve_domains(&graph);
        if curve_bytes(&graph, &domains) > 256usize << 20 {
            return Err(Status::error(
                "FUNCTION_LIMIT",
                "Compiled curve storage exceeds 256 MiB",
            ));
        }
        let mut curves = HashMap::with_capacity(domains.len());
        for (id, rates) in domains {
            let FunctionDef::Curve(curve) = &graph.functions[id] else {
                unreachable!()
            };
            let reusable = previous.filter(|old| {
                matches!(old.definition(id),Some(FunctionDef::Curve(prior))
                if prior.before_first==curve.before_first && prior.initial==curve.initial
                && Arc::ptr_eq(&prior.segments,&curve.segments))
            });
            let mut entries = HashMap::with_capacity(rates.len());
            for rate in rates {
                let compiled = reusable
                    .and_then(|p| p.curves.get(id)?.get(&rate))
                    .cloned()
                    .unwrap_or_else(|| Arc::new(compile_curve(curve, f32::from_bits(rate))));
                entries.insert(rate, compiled);
            }
            curves.insert(id.to_owned(), entries);
        }
        Ok(Self {
            tables: Arc::new(
                graph
                    .functions
                    .iter()
                    .filter_map(|(id, d)| match d {
                        FunctionDef::Table(t) => Some((id.clone(), TableAxes::new(t))),
                        _ => None,
                    })
                    .collect(),
            ),
            graph,
            controls: Arc::new(controls),
            schedules: Arc::new(schedules),
            uses: Arc::new(uses),
            numeric: Default::default(),
            resolved: Default::default(),
            shared_columns: Default::default(),
            curves: Arc::new(curves),
            units: Arc::new(units),
        })
    }

    /// Full graph inspection is lazy for an edited numeric snapshot.
    pub fn graph(&self) -> &FunctionGraph {
        if self.numeric.is_empty() {
            return &self.graph;
        }
        self.resolved.get_or_init(|| {
            let mut graph = (*self.graph).clone();
            for (id, body) in &self.numeric {
                graph.functions.insert(id.clone(), (**body).clone());
            }
            graph
        })
    }
    pub fn definition(&self, id: &str) -> Option<&FunctionDef> {
        self.numeric
            .get(id)
            .map(Arc::as_ref)
            .or_else(|| self.graph.functions.get(id))
    }
    pub fn instances(&self) -> &BTreeMap<String, Instance> {
        &self.graph.instances
    }

    /// Include call sites in library definitions with no active instance.
    pub fn call_sites<'a>(
        &'a self,
        function: &'a str,
    ) -> impl Iterator<Item = (&'a str, &'a Call)> {
        self.graph
            .functions
            .iter()
            .filter_map(|(owner, def)| match def {
                FunctionDef::Composite(c) => Some((owner.as_str(), c)),
                _ => None,
            })
            .flat_map(move |(owner, c)| {
                c.calls
                    .iter()
                    .filter(move |call| call.function_id == function)
                    .map(move |call| (owner, call))
            })
    }

    pub fn caller_count(&self, id: &str) -> usize {
        self.uses.get(id).map_or(0, |u| u.callers)
    }

    /// Count instance paths including roots, saturating at usize::MAX.
    /// Direct calls in uninstantiated definitions only affect caller_count.
    pub fn location_count(&self, id: &str) -> usize {
        self.uses.get(id).map_or(0, |u| u.locations)
    }

    /// An ordered pose call cannot start an animation or another solver, even
    /// if the caller currently uses only a different port.
    pub fn check_solver_function(&self, definition: &str) -> Result<(), Status> {
        // Reject stateful or non-scalar descendants even in unused exports.
        let mut todo = vec![definition];
        let mut seen = HashSet::new();
        while let Some(id) = todo.pop() {
            if !seen.insert(id) {
                continue;
            }
            match self.definition(id) {
                Some(FunctionDef::Composite(body)) => {
                    todo.extend(body.calls.iter().map(|c| c.function_id.as_str()))
                }
                Some(
                    FunctionDef::Curve(_)
                    | FunctionDef::Table(_)
                    | FunctionDef::ScalarOp(_)
                    | FunctionDef::Constant(_)
                    | FunctionDef::Mapping(_),
                ) => {}
                _ => return Err(Status::error("INVALID_SOLVER_FUNCTION", id)),
            }
        }
        Ok(())
    }

    /// Scalar type alone does not imply that the output can run at a given site.
    pub fn scalar_outputs(&self, id: &str) -> Vec<(&str, Unit)> {
        let scalar =
            |id: &str| Leaf::of(self.definition(id)?, self.units.get(id).copied()).scalar();
        match self.definition(id) {
            Some(FunctionDef::Composite(c)) => c
                .outputs
                .iter()
                .filter_map(|e| {
                    let (leaf, port) = self.output_leaf(id, &e.id).ok()?;
                    let unit = match self.definition(leaf)? {
                        FunctionDef::Table(t) => match t.outputs.get(port)? {
                            Column::Scalar { unit, .. } => *unit,
                            _ => return None,
                        },
                        _ => scalar(leaf)?.1,
                    };
                    Some((e.id.as_str(), unit))
                })
                .collect(),
            Some(FunctionDef::Table(t)) => t
                .outputs
                .iter()
                .filter_map(|(id, c)| match c {
                    Column::Scalar { unit, .. } => Some((id.as_str(), *unit)),
                    _ => None,
                })
                .collect(),
            _ => scalar(id).into_iter().collect(),
        }
    }

    /// Look up a call by its local ID in a compiled composite.
    pub fn call(&self, owner: &str, id: &str) -> Option<&Call> {
        let FunctionDef::Composite(body) = self.definition(owner)? else {
            return None;
        };
        let index = self.schedules[owner].calls.get(id)?;
        Some(&body.calls[*index])
    }

    /// A wiring menu must check the arguments of this occurrence as well as
    /// the exported port on its definition.
    pub fn sampleable_scalar_outputs(&self, owner: &str, call_id: &str) -> Vec<(&str, Unit)> {
        let Some(call) = self.call(owner, call_id) else {
            return vec![];
        };
        let s = &self.schedules[owner];
        self.scalar_outputs(&call.function_id)
            .into_iter()
            .filter(|(port, _)| !s.blocked_call(&self.graph, &self.schedules, call, port))
            .collect()
    }

    /// Called only for validated, structure-preserving ordinary motion writes.
    /// Keep a flat set of replacements, never a chain of historical snapshots.
    pub(crate) fn with_numeric_edits(
        &self,
        changes: BTreeMap<String, FunctionDef>,
    ) -> Option<Self> {
        let mut numeric = self.numeric.clone();
        let mut curves = self.curves.clone();
        for (id, body) in changes {
            match (self.definition(&id)?, &body) {
                (FunctionDef::Curve(old), FunctionDef::Curve(c))
                    if uses_fps(old) == uses_fps(c)
                        && old.before_first == c.before_first
                        && old.signature == c.signature
                        && old.input_id == c.input_id
                        && old.output_id == c.output_id =>
                {
                    for (&fps, cache) in Arc::make_mut(&mut curves).get_mut(&id)? {
                        *cache = Arc::new(compile_curve(c, f32::from_bits(fps)));
                    }
                }
                (
                    FunctionDef::Timeline(Timeline::MeshDeform(_)),
                    FunctionDef::Timeline(t @ Timeline::MeshDeform(_)),
                ) if self.caller_count(&id) == 1 => super::validate_timeline(t).ok()?,
                _ => return None,
            }
            numeric.insert(id, Arc::new(body));
        }
        Some(Self {
            graph: self.graph.clone(),
            // Share steps, but reject any results sampled before this numeric edit.
            controls: Arc::new((*self.controls).clone()),
            numeric,
            resolved: Default::default(),
            shared_columns: self.shared_columns.clone(),
            schedules: self.schedules.clone(),
            uses: self.uses.clone(),
            curves,
            tables: self.tables.clone(),
            units: self.units.clone(),
        })
    }

    pub fn definition_at<'a>(&'a self, root: &'a str, path: &[String]) -> Result<&'a str, Status> {
        let mut id = root;
        if !self.graph.functions.contains_key(root) {
            return Err(Status::error("MISSING_FUNCTION", root));
        }
        for (n, step) in path.iter().enumerate() {
            let invalid = || {
                Status::error(
                    "MISSING_FUNCTION_CALL",
                    format!("{root}/{}", path[..=n].join("/")),
                )
            };
            id = &self.call(id, step).ok_or_else(invalid)?.function_id;
        }
        Ok(id)
    }

    pub fn sample(&self, root: &str, inputs: &Arguments) -> Result<Samples, Status> {
        let schedule = self
            .schedules
            .get(root)
            .ok_or_else(|| Status::error("MISSING_COMPOSITE", root))?;
        let outputs = schedule
            .outputs
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>();
        self.sample_outputs(root, inputs, &outputs)
    }

    /// Sparse value dependencies. All declared axes are common prerequisites.
    pub fn value_inputs(&self, root: &str) -> BTreeMap<&str, Vec<&str>> {
        let mut result = BTreeMap::<_, Vec<_>>::new();
        if let Some(s) = self.schedules.get(root) {
            for (input, output) in s.consumers() {
                result.entry(output).or_default().push(input);
            }
            for ids in result.values_mut() {
                ids.sort_unstable();
            }
        }
        result
    }

    /// Shared axes and the values actually read, in signature order.
    pub fn output_inputs(&self, root: &str, output: &str) -> Option<Vec<&str>> {
        let FunctionDef::Composite(c) = self.definition(root)? else {
            return None;
        };
        let schedule = &self.schedules[root];
        schedule.outputs.get(output)?;
        Some(
            c.inputs
                .iter()
                .filter(|p| schedule.reads_input(&p.id, output))
                .map(|p| p.id.as_str())
                .collect(),
        )
    }

    pub fn requires_session(&self, root: &str, output: &str) -> bool {
        self.schedules
            .get(root)
            .is_some_and(|s| s.requires_session(output))
    }

    fn check_outputs(&self, root: &str, outputs: &[&str]) -> Result<(), Status> {
        let Some(FunctionDef::Composite(c)) = self.definition(root) else {
            return Err(Status::error("MISSING_COMPOSITE", root));
        };
        let schedule = &self.schedules[root];
        if !schedule.has_session_outputs() {
            // eval checks port IDs before invoking the first call.
            return Ok(());
        }
        for &output in outputs {
            if !schedule.outputs.contains_key(output) {
                return Err(Status::error(
                    "MISSING_FUNCTION_OUTPUT",
                    format!("{root}/{output}"),
                ));
            }
        }
        for &output in outputs {
            if schedule.requires_session(output) {
                let (call, e) = schedule.export(c, output)?;
                return Err(session_error(
                    &self.graph,
                    &self.schedules,
                    root,
                    output,
                    call,
                    &e.output_id,
                ));
            }
        }
        Ok(())
    }

    pub fn sample_outputs(
        &self,
        root: &str,
        inputs: &Arguments,
        outputs: &[&str],
    ) -> Result<Samples, Status> {
        self.check_outputs(root, outputs)?;
        self.eval(root, inputs, outputs, &mut vec![], &mut Trace::default())
    }

    // An argument query requests every formal of the selected call. At
    // ancestors walk only the argument edges that can reach that selection.
    fn inspection(&self, root: &str, path: &[String]) -> Vec<HashSet<String>> {
        let mut chain = Vec::new();
        let mut owner = root;
        for key in path {
            let Some(FunctionDef::Composite(body)) = self.definition(owner) else {
                unreachable!()
            };
            let schedule = &self.schedules[owner];
            let call = &body.calls[schedule.calls[key]];
            chain.push((schedule, body, call));
            owner = &call.function_id;
        }
        let mut result = Vec::new();
        let mut selected = None;
        for (schedule, body, call) in chain.into_iter().rev() {
            let requested: HashSet<String> = selected
                .take()
                .unwrap_or_else(|| call.arguments.keys().cloned().collect());
            let mut inputs: HashSet<_> = body
                .inputs
                .iter()
                .filter(|i| i.domain.is_axis())
                .map(|i| i.id.clone())
                .collect();
            let mut pending: Vec<_> = requested.iter().map(|k| &call.arguments[k]).collect();
            let mut seen = HashSet::new();
            while let Some(edge) = pending.pop() {
                match edge {
                    Argument::Input(id) => {
                        inputs.insert(id.clone());
                    }
                    Argument::Output { call_id, output_id }
                        if seen.insert((call_id, output_id)) =>
                    {
                        let from = &body.calls[schedule.calls[call_id]];
                        for (port, arg) in &from.arguments {
                            if Schedule::reads(&self.schedules, from, port, output_id) {
                                pending.push(arg);
                            }
                        }
                    }
                    _ => {}
                }
            }
            result.push(requested);
            selected = Some(inputs);
        }
        result.reverse();
        result
    }

    /// Inspect a call even when none of its outputs are exported from the root.
    pub fn arguments_at(
        &self,
        root: &str,
        inputs: &Arguments,
        path: &[String],
    ) -> Result<Arguments, Status> {
        self.definition_at(root, path)?;
        let mut trace = Trace {
            inspect: self.inspection(root, path),
            path,
            ..Default::default()
        };
        self.eval(root, inputs, &[], &mut vec![], &mut trace)?;
        trace
            .found
            .ok_or_else(|| Status::error("INACTIVE_FUNCTION_CALL", path.join("/")))
    }

    pub fn sample_in_context(
        &self,
        root: &str,
        inputs: &Arguments,
        outputs: &[&str],
        path: &[String],
        local: &Arguments,
    ) -> Result<Samples, Status> {
        self.definition_at(root, path)?;
        self.check_outputs(root, outputs)?;
        let mut trace = Trace {
            inspect: self.inspection(root, path),
            path,
            override_inputs: Some(local),
            ..Default::default()
        };
        let result = self.eval(root, inputs, outputs, &mut vec![], &mut trace)?;
        if trace.found.is_none() {
            return Err(Status::error("INACTIVE_FUNCTION_CALL", path.join("/")));
        }
        Ok(result)
    }

    pub fn sample_instance<'a>(
        &'a self,
        id: &str,
        inputs: &Arguments,
    ) -> Result<Vec<(&'a Application, FunctionSample)>, Status> {
        let instance = self
            .graph
            .instances
            .get(id)
            .ok_or_else(|| Status::error("MISSING_INSTANCE", id))?;
        let outputs = instance
            .applications
            .iter()
            .map(|a| a.output_id.as_str())
            .collect::<Vec<_>>();
        let samples = self.sample_outputs(&instance.function_id, inputs, &outputs)?;
        Ok(instance
            .applications
            .iter()
            .map(|a| (a, samples[&a.output_id].clone()))
            .collect())
    }

    fn eval(
        &self,
        id: &str,
        inputs: &Arguments,
        outputs: &[&str],
        path: &mut Vec<String>,
        trace: &mut Trace<'_>,
    ) -> Result<Samples, Status> {
        let Some(FunctionDef::Composite(c)) = self.graph.functions.get(id) else {
            return Err(Status::error("MISSING_COMPOSITE", id));
        };
        let schedule = &self.schedules[id];
        let inputs = if trace.path == path.as_slice() {
            trace.override_inputs.unwrap_or(inputs)
        } else {
            inputs
        };
        let mut local = Arguments::new();
        for port in &c.inputs {
            let err = |code: &str| Status::error(code, format!("{id}/{}", port.id));
            let Some(&v) = inputs.get(&port.id) else {
                // Missing nested Value entries represent inactive or unrequested
                // edges. Root inputs and explicit replacements are complete.
                if !path.is_empty()
                    && !port.domain.is_axis()
                    && !(trace.path == path.as_slice() && trace.override_inputs.is_some())
                {
                    continue;
                }
                return Err(err("MISSING_FUNCTION_INPUT"));
            };
            local.insert(port.id.clone(), checked_coordinate(id, port, v, path)?);
        }
        if local.len() != inputs.len() {
            return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", id));
        }
        if trace.path == path.as_slice() && local.len() == c.inputs.len() {
            trace.found = Some(local.clone());
        }

        // Propagate demand backwards in topological order. Never sample a
        // child event stream just because a different output was requested.
        let mut demand = vec![HashSet::new(); c.calls.len()];
        let mut selected = Vec::new();
        for &output in outputs {
            let i = *schedule.outputs.get(output).ok_or_else(|| {
                Status::error("MISSING_FUNCTION_OUTPUT", format!("{id}/{output}"))
            })?;
            let e = &c.outputs[i];
            let j = schedule.calls[&e.call_id];
            demand[j].insert(e.output_id.as_str());
            selected.push((e, j));
        }
        if path.is_empty() {
            for &(i, port) in trace.weights {
                demand[i].insert(port);
            }
        }
        let trace_call = trace
            .path
            .strip_prefix(path.as_slice())
            .and_then(|p| p.first())
            .and_then(|step| schedule.calls.get(step))
            .copied()
            .filter(|_| path.len() < trace.inspect.len());
        if let Some(i) = trace_call {
            let call = &c.calls[i];
            for (formal, arg) in &call.arguments {
                if !trace.inspect[path.len()].contains(formal) {
                    continue;
                }
                if let Argument::Output { call_id, output_id } = arg {
                    let j = schedule.calls[call_id];
                    let producer = &c.calls[j];
                    if schedule.blocked_call(&self.graph, &self.schedules, producer, output_id) {
                        return Err(session_error(
                            &self.graph,
                            &self.schedules,
                            id,
                            &format!("{}.{formal} ← {call_id}.{output_id}", call.id),
                            producer,
                            output_id,
                        ));
                    }
                    demand[j].insert(output_id);
                }
            }
        }
        let mut results = vec![Samples::new(); c.calls.len()];
        schedule.propagate_demand(c, &mut demand, &self.schedules, |i, ports| {
            if path.is_empty() && trace_call != Some(i) {
                if let Some(previous) = trace.controls.and_then(|f| f.retained(self, i, ports)) {
                    ports.retain(|port| !previous.contains_key(*port));
                    results[i] = previous;
                }
            }
        });
        for &i in &schedule.order {
            if demand[i].is_empty() && Some(i) != trace_call {
                continue;
            }
            let ports: Vec<_> = demand[i].iter().copied().collect();
            let fresh = self.invoke(
                c,
                &c.calls[i],
                &local,
                &ports,
                path,
                trace,
                |call, output| results[schedule.calls[call]][output].scalar(),
            )?;
            results[i].extend(fresh);
        }
        if path.is_empty() {
            trace.weight_values.extend(
                trace
                    .weights
                    .iter()
                    .map(|&(i, port)| results[i][port].scalar()),
            );
        }
        Ok(selected
            .into_iter()
            .map(|(e, i)| (e.id.clone(), results[i][&e.output_id].clone()))
            .collect())
    }

    /// Shared by pure sampling and the ordered character applications.
    fn invoke(
        &self,
        c: &Composite,
        call: &Call,
        local: &Arguments,
        ports: &[&str],
        path: &mut Vec<String>,
        trace: &mut Trace<'_>,
        read: impl Fn(&str, &str) -> Option<f32>,
    ) -> Result<Samples, Status> {
        #[cfg(test)]
        counters::INVOCATIONS.set(counters::INVOCATIONS.get() + 1);
        let mut sampled = Samples::new();
        let mut args = Arguments::new();
        let mut active = true;
        let callee = &call.function_id;
        let child = self.schedules.get(callee);
        path.push(call.id.clone());
        let inspecting = trace
            .inspect
            .get(path.len() - 1)
            .filter(|_| trace.path.starts_with(path));
        for (formal, arg) in &call.arguments {
            let by_value = child.is_some_and(|s| s.is_value(formal));
            if by_value
                && !inspecting.is_some_and(|ports| ports.contains(formal))
                && !ports
                    .iter()
                    .any(|port| child.unwrap().reads_input(formal, port))
            {
                continue;
            }
            let value = match arg {
                Argument::Input(p) => local.get(p).copied(),
                Argument::Constant { value, .. } => Some(*value),
                Argument::Output { call_id, output_id } => read(call_id, output_id),
            };
            match value {
                Some(v) => {
                    args.insert(formal.clone(), v);
                }
                None if by_value => {}
                None => {
                    active = false;
                    break;
                }
            }
        }
        let def = self.definition(callee).expect("scheduled definition");

        if active && matches!(def, FunctionDef::Composite(_)) {
            sampled = self.eval(callee, &args, ports, path, trace)?;
        } else {
            if active && trace.path == path.as_slice() {
                if let Some(replacement) = trace.override_inputs {
                    if !replacement.keys().eq(args.keys())
                        || replacement.values().any(|v| !v.is_finite())
                    {
                        return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", path.join("/")));
                    }
                    args.clone_from(replacement);
                }
                trace.found = Some(args.clone());
            }
            // Inspecting the arguments of a hosted leaf needs no solver.
            if ports.is_empty() {
                path.pop();
                return Ok(sampled);
            }
            let mut scratch = GridScratch::default();
            let value = if !active {
                SampleValue::Inactive
            } else if let FunctionDef::Table(t) = def {
                self.tables[callee].select(t, c, call, &mut scratch, |port| args[port]);
                SampleValue::Shape
            } else {
                if let FunctionDef::Curve(curve) = def {
                    if let Some(sig) = curve.signature {
                        let x = args.get_mut(&curve.input_id).unwrap();
                        *x = coordinate(sig.domain, *x);
                    }
                }
                self.leaf(c, call, def, |port| args[port])
                    .map_err(|error| {
                        if matches!(def, FunctionDef::ScalarOp(_)) {
                            scalar::at(error, path)
                        } else {
                            error
                        }
                    })?
            };
            let selection =
                (active && matches!(def, FunctionDef::Table(_))).then(|| Arc::new(scratch));
            for &port in ports {
                let value = match def {
                    FunctionDef::Table(t) if active => {
                        sample_port(t, port, selection.as_deref().unwrap())?
                    }
                    _ => value,
                };
                sampled.insert(
                    port.to_owned(),
                    FunctionSample {
                        selection: selection.clone(),
                        definition: callee.clone(),
                        path: path.clone(),
                        arguments: args.clone(),
                        value,
                    },
                );
            }
        }
        path.pop();
        Ok(sampled)
    }

    fn leaf(
        &self,
        c: &Composite,
        call: &Call,
        def: &FunctionDef,
        input: impl Fn(&str) -> f32,
    ) -> Result<SampleValue, Status> {
        let source = &call.function_id;
        let scalar = |unit, value: f32| {
            if value.is_finite() {
                Ok(SampleValue::Scalar { unit, value })
            } else {
                Err(Status::error("NON_FINITE", source))
            }
        };
        match def {
            FunctionDef::ScalarOp(op) => {
                let mut operands = [0.; scalar::MAX_OPERANDS];
                for (slot, (port, _)) in operands.iter_mut().zip(op.ports()) {
                    *slot = input(port);
                }
                super::scalar::sample(&call.id, *op, |i| operands[i])
            }
            FunctionDef::Mapping(m) => scalar(Unit::Control, m.sample(&input)),
            FunctionDef::Constant(c) => scalar(c.unit, c.value),
            FunctionDef::Curve(curve) => {
                let (fps, restricted) = timing(c, call, curve);
                let unit = curve.signature.map_or_else(
                    || self.units.get(source).copied().unwrap_or(Unit::Control),
                    |s| s.output,
                );
                let cache = &self.curves[source];
                let compiled = cache
                    .get(&fps.to_bits())
                    .unwrap_or_else(|| &cache[&1f32.to_bits()]);
                match compiled.sample(input(&curve.input_id), restricted) {
                    Some(value) => scalar(unit, value),
                    None => Ok(SampleValue::Inactive),
                }
            }
            FunctionDef::Timeline(body) => {
                let seconds = input(Timeline::INPUT);
                match body {
                    Timeline::Events(_) | Timeline::PhysicsReset(_) => Ok(SampleValue::Inactive),
                    _ => Ok(SampleValue::Timeline { seconds }),
                }
            }
            _ => match Leaf::of(def, None).context() {
                Some(context) => Err(Status::error(
                    "FUNCTION_SESSION_REQUIRED",
                    format!("{source} requires {context}"),
                )),
                None => Ok(SampleValue::Shape),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct FunctionLocation {
    pub instance: String,
    pub path: Vec<String>,
}

impl FunctionProgram {
    /// Preserve occurrences, including repeated references within one instance.
    /// Lazily walk one branch at a time. A short page must not expand the
    /// remainder of a shared call graph or allocate all its paths.
    pub fn locations<'a>(
        &'a self,
        definition: &'a str,
    ) -> impl Iterator<Item = FunctionLocation> + 'a {
        self.graph
            .instances
            .iter()
            .flat_map(move |(instance, root)| {
                let mut pending = Some((root.function_id.as_str(), None));
                let mut stack = Vec::<std::slice::Iter<'a, Call>>::new();
                let mut path = Vec::<&str>::new();
                std::iter::from_fn(move || loop {
                    let (id, step) = if let Some(id) = pending.take() {
                        id
                    } else {
                        let Some(call) = stack.last_mut()?.next() else {
                            stack.pop();
                            path.pop();
                            continue;
                        };
                        (call.function_id.as_str(), Some(call.id.as_str()))
                    };
                    if id == definition {
                        return Some(FunctionLocation {
                            instance: instance.clone(),
                            path: path
                                .iter()
                                .copied()
                                .chain(step)
                                .map(str::to_owned)
                                .collect(),
                        });
                    }
                    if let FunctionDef::Composite(c) = &self.graph.functions[id] {
                        path.extend(step);
                        stack.push(c.calls.iter());
                    }
                })
            })
    }

    /// The call and local port exported directly by this composite. Nested
    /// calls keep their own argument bindings. Use output_source to follow
    /// forwarding all the way to the leaf.
    pub fn output_call(&self, root: &str, output: &str) -> Result<(&Call, &str), Status> {
        let Some(FunctionDef::Composite(body)) = self.definition(root) else {
            return Err(Status::error("MISSING_COMPOSITE", root));
        };
        let (call, export) = self.schedules[root].export(body, output)?;
        Ok((call, &export.output_id))
    }

    /// Return both leaf ports only when the exports follow the same calls
    /// at every level. Two instances of one table may bind different inputs.
    pub fn shared_output_ports(
        &self,
        root: &str,
        left: &str,
        right: &str,
    ) -> Result<Option<(&str, &str)>, Status> {
        let (mut owner, mut a, mut b) = (root, left, right);
        loop {
            let (first, left_port) = self.output_call(owner, a)?;
            let (second, right_port) = self.output_call(owner, b)?;
            if first.id != second.id {
                return Ok(None);
            }
            owner = &first.function_id;
            if !matches!(self.definition(owner), Some(FunctionDef::Composite(_))) {
                return Ok(Some((left_port, right_port)));
            }
            (a, b) = (left_port, right_port);
        }
    }

    /// Motion hosts apply direct tracks first, then the outputs of nested calls.
    pub(crate) fn is_nested_output(&self, root: &str, output: &str) -> Result<bool, Status> {
        let (call, _) = self.output_call(root, output)?;
        Ok(matches!(
            self.definition(&call.function_id),
            Some(FunctionDef::Composite(_))
        ))
    }

    /// Trace export forwarding only. Input producers remain distinct from
    /// the leaf that actually owns the requested channel.
    pub fn output_path(&self, root: &str, output: &str) -> Result<Vec<String>, Status> {
        Ok(self.output_source(root, output)?.0)
    }

    /// Resolve the complete forwarding path and the final definition-local
    /// port. A root export name alone cannot identify a table column.
    pub fn output_source(
        &self,
        root: &str,
        output: &str,
    ) -> Result<(Vec<String>, &str, &str), Status> {
        let mut path = Vec::new();
        let (id, port) = self.trace_output(root, output, |call| path.push(call.id.clone()))?;
        Ok((path, id, port))
    }

    /// Resolve a sampled port without allocating a path for every mesh.
    pub fn output_leaf(&self, root: &str, output: &str) -> Result<(&str, &str), Status> {
        self.trace_output(root, output, |_| {})
    }

    fn trace_output(
        &self,
        root: &str,
        output: &str,
        mut visit: impl FnMut(&Call),
    ) -> Result<(&str, &str), Status> {
        let (mut call, mut port) = self.output_call(root, output)?;
        visit(call);
        while let Some(FunctionDef::Composite(body)) = self.graph.functions.get(&call.function_id) {
            let (child, export) = self.schedules[&call.function_id].export(body, port)?;
            visit(child);
            call = child;
            port = &export.output_id;
        }
        Ok((&call.function_id, port))
    }
}

impl FunctionProgram {
    /// Compare exactly the branches that can affect one output, including its
    /// argument producers. Shared definitions are visited once per output.
    pub(crate) fn same_output(
        &self,
        other: &Self,
        owner: &str,
        output: &str,
        weight: Option<&Argument>,
    ) -> bool {
        let mut pending = vec![(owner, output)];
        let mut seen = HashSet::new();
        while let Some((id, port)) = pending.pop() {
            if !seen.insert((id, port)) {
                continue;
            }
            let Some(b) = other.definition(id) else {
                return false;
            };
            let a = self.definition(id).expect("scheduled definition");
            if let (FunctionDef::Table(a), FunctionDef::Table(b)) = (a, b) {
                if a.axes != b.axes
                    || a.sampling != b.sampling
                    || a.outputs.get(port) != b.outputs.get(port)
                {
                    return false;
                }
                continue;
            }
            let (FunctionDef::Composite(a), FunctionDef::Composite(b)) = (a, b) else {
                if a != b {
                    return false;
                }
                continue;
            };
            if a.inputs != b.inputs {
                return false;
            }
            let sa = &self.schedules[id];
            let sb = &other.schedules[id];
            let e = &a.outputs[sa.outputs[port]];
            if sb.outputs.get(port).is_none_or(|&i| b.outputs[i] != *e) {
                return false;
            }
            let mut edges = vec![(&e.call_id, &e.output_id)];
            if id == owner {
                if let Some(Argument::Output { call_id, output_id }) = weight {
                    edges.push((call_id, output_id));
                }
            }
            let mut expanded = HashSet::new();
            while let Some((key, output)) = edges.pop() {
                let call = &a.calls[sa.calls[key]];
                pending.push((&call.function_id, output));
                if !expanded.insert(key) {
                    continue;
                }
                if sb.calls.get(key).is_none_or(|&i| b.calls[i] != *call) {
                    return false;
                }
                for v in call.arguments.values() {
                    if let Argument::Output { call_id, output_id } = v {
                        edges.push((call_id, output_id));
                    }
                }
            }
        }
        true
    }
}

mod sources;
pub use sources::{FunctionSource, SourceKind, SourceStatus};

fn compile_curve(c: &Curve, fps: f32) -> CompiledCurve {
    CompiledCurve::compile(c.initial.point(), &c.segments, fps).with_before_first(c.before_first)
}
