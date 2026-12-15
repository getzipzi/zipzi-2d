//! Pure sampling of a frozen definition. The caller supplies every input,
//! chooses outputs and owns all clocks, event cursors, fades and mixing.
//! A call evaluates once per occurrence. Only immutable curves are shared.
use super::*;
use crate::curve::{sample_motion_curve, sample_scalar_curve, CompiledCurve};
use std::sync::Arc;

pub type Arguments = BTreeMap<String, f32>;
pub type Samples = BTreeMap<String, FunctionSample>;

#[derive(Debug, Clone, PartialEq)]
pub struct FunctionSample {
    pub path: Vec<String>,
    pub definition: String,
    pub arguments: Arguments,
    pub value: SampleValue,
}
#[derive(Debug, Clone, Copy, PartialEq)]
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
        if let SampleValue::Scalar { value, .. } = self.value {
            Some(value)
        } else {
            None
        }
    }
}

#[derive(Debug)]
pub struct FunctionProgram {
    graph: Arc<FunctionGraph>,
    schedules: HashMap<String, Schedule>,
    curves: HashMap<String, HashMap<u32, CompiledCurve>>,
    units: HashMap<String, Unit>,
}

fn coordinate(domain: Domain, v: f32) -> f32 {
    match domain {
        Domain::Control(c) | Domain::Degrees(c) => {
            crate::evaluation::parameters::normalize(&c, v).0
        }
        Domain::Weight => v.clamp(0., 1.),
        Domain::Seconds { duration, .. } => v.clamp(0., duration),
    }
}

fn timing(scope: &Composite, call: &Call, curve: &Curve) -> (f32, bool) {
    let domain = curve
        .signature
        .map(|s| s.domain)
        .or_else(|| {
            call.arguments[&curve.input_id]
                .input()
                .and_then(|id| scope.inputs.iter().find(|p| p.id == id))
                .map(|p| p.domain)
        })
        .or_else(|| {
            scope
                .inputs
                .iter()
                .find(|p| p.domain.unit() == Unit::Seconds)
                .map(|p| p.domain)
        });
    match domain {
        Some(Domain::Seconds {
            fps,
            restricted_beziers,
            ..
        }) => (fps, restricted_beziers),
        _ => (1., false),
    }
}

/// Optional view-only override. No attempt to invert the parent's time mapping.
#[derive(Debug, Default)]
struct Trace<'a> {
    path: &'a [String],
    override_inputs: Option<&'a Arguments>,
    found: Option<Arguments>,
}

impl FunctionProgram {
    pub fn compile(graph: Arc<FunctionGraph>) -> Result<Self, Status> {
        Self::compile_with_ranges(graph, &HashMap::new())
    }
    pub(crate) fn compile_with_ranges(
        graph: Arc<FunctionGraph>,
        ranges: &HashMap<&str, MotionSourceRange>,
    ) -> Result<Self, Status> {
        let (_, schedules) = routes(&graph, ranges)?;
        let units = schedule::legacy_units(&graph)
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        let mut curves: HashMap<String, HashMap<u32, CompiledCurve>> = HashMap::new();
        for def in graph.functions.values() {
            let FunctionDef::Composite(c) = def else {
                continue;
            };
            for call in &c.calls {
                if let FunctionDef::Curve(curve) = &graph.functions[&call.function_id] {
                    let (fps, _) = timing(c, call, curve);
                    curves
                        .entry(call.function_id.clone())
                        .or_default()
                        .entry(fps.to_bits())
                        .or_insert_with(|| {
                            CompiledCurve::compile(curve.initial.point(), &curve.segments, fps)
                        });
                }
            }
        }
        Ok(Self {
            graph,
            schedules,
            curves,
            units,
        })
    }

    pub fn graph(&self) -> &FunctionGraph {
        &self.graph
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
            let FunctionDef::Composite(c) = &self.graph.functions[id] else {
                return Err(invalid());
            };
            let i = self.schedules[id].calls.get(step).ok_or_else(invalid)?;
            id = &c.calls[*i].function_id;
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

    pub fn sample_outputs(
        &self,
        root: &str,
        inputs: &Arguments,
        outputs: &[&str],
    ) -> Result<Samples, Status> {
        self.eval(root, inputs, outputs, &mut vec![], &mut Trace::default())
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
        let mut trace = Trace {
            path,
            override_inputs: Some(local),
            found: None,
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
            let v = *inputs
                .get(&port.id)
                .ok_or_else(|| err("MISSING_FUNCTION_INPUT"))?;
            if !v.is_finite() || (path.is_empty() && !port.domain.contains(v)) {
                return Err(err("INVALID_FUNCTION_COORDINATE"));
            }
            local.insert(port.id.clone(), coordinate(port.domain, v));
        }
        if local.len() != inputs.len() {
            return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", id));
        }
        if trace.path == path.as_slice() {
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
        let trace_call = trace
            .path
            .strip_prefix(path.as_slice())
            .and_then(|p| p.first())
            .and_then(|step| schedule.calls.get(step))
            .copied();
        for &i in schedule.order.iter().rev() {
            if demand[i].is_empty() && Some(i) != trace_call {
                continue;
            }
            for arg in c.calls[i].arguments.values() {
                if let Argument::Output { call_id, output_id } = arg {
                    demand[schedule.calls[call_id]].insert(output_id.as_str());
                }
            }
        }
        let mut results = vec![Samples::new(); c.calls.len()];
        for &i in &schedule.order {
            if demand[i].is_empty() && Some(i) != trace_call {
                continue;
            }
            let call = &c.calls[i];
            let mut args = Arguments::new();
            let mut active = true;
            for (formal, arg) in &call.arguments {
                let v = match arg {
                    Argument::Input(p) => local[p],
                    Argument::Constant { value, .. } => *value,
                    Argument::Output { call_id, output_id } => {
                        let Some(v) = results[schedule.calls[call_id]][output_id].scalar() else {
                            active = false;
                            break;
                        };
                        v
                    }
                };
                args.insert(formal.clone(), v);
            }
            path.push(call.id.clone());
            let callee = &call.function_id;
            let def = &self.graph.functions[callee];
            let ports: Vec<_> = demand[i].iter().copied().collect();
            if active && matches!(def, FunctionDef::Composite(_)) {
                results[i] = self.eval(callee, &args, &ports, path, trace)?;
            } else {
                if active && trace.path == path.as_slice() {
                    if let Some(replacement) = trace.override_inputs {
                        if !replacement.keys().eq(args.keys())
                            || replacement.values().any(|v| !v.is_finite())
                        {
                            return Err(Status::error(
                                "INVALID_FUNCTION_ARGUMENTS",
                                path.join("/"),
                            ));
                        }
                        args.clone_from(replacement);
                    }
                    trace.found = Some(args.clone());
                }
                let value = if active {
                    self.leaf(c, call, def, &mut args)?
                } else {
                    SampleValue::Inactive
                };
                for port in ports {
                    results[i].insert(
                        port.to_owned(),
                        FunctionSample {
                            definition: callee.clone(),
                            path: path.clone(),
                            arguments: args.clone(),
                            value,
                        },
                    );
                }
            }
            path.pop();
        }
        Ok(selected
            .into_iter()
            .map(|(e, i)| (e.id.clone(), results[i][&e.output_id].clone()))
            .collect())
    }

    fn leaf(
        &self,
        c: &Composite,
        call: &Call,
        def: &FunctionDef,
        args: &mut Arguments,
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
            FunctionDef::Curve(curve) => {
                let (fps, restricted) = timing(c, call, curve);
                let x = args.get_mut(&curve.input_id).unwrap();
                if let Some(sig) = curve.signature {
                    *x = coordinate(sig.domain, *x);
                }
                let v = sample_motion_curve(&self.curves[source][&fps.to_bits()], *x, restricted);
                scalar(curve.signature.map_or(Unit::Control, |s| s.output), v)
            }
            FunctionDef::Timeline(body) => {
                let seconds = args[Timeline::INPUT];
                match body {
                    Timeline::Events(_) | Timeline::PhysicsReset(_) => Ok(SampleValue::Inactive),
                    Timeline::Scalar { curve, .. } if seconds < curve.initial.time => {
                        Ok(SampleValue::Inactive)
                    }
                    Timeline::Scalar { curve, .. } => scalar(
                        self.units.get(source).copied().unwrap_or(Unit::Control),
                        sample_scalar_curve(curve, seconds, 0.),
                    ),
                    _ => Ok(SampleValue::Timeline { seconds }),
                }
            }
            _ => Ok(SampleValue::Shape),
        }
    }
}
