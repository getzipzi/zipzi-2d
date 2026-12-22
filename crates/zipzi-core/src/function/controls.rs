//! One pre-physics pass. Control writes are dependencies of readers of the
//! corresponding input, never recursive calls into the character.
use super::*;
use crate::document::ExpressionBlend;
use std::{cmp::Reverse, collections::BinaryHeap};
#[path = "playback.rs"]
mod playback;
pub use playback::ControlWorkspace;
pub(crate) use playback::ScalarPlan;

#[derive(Debug, Default, Clone)]
pub(in crate::function) struct ControlPlan {
    steps: Arc<[Step]>,
    modes: Arc<HashMap<String, MixMode>>,
    layout: Arc<std::sync::OnceLock<Option<playback::Layout>>>,
    bones: Arc<std::sync::OnceLock<Option<BonePlan>>>,
}

#[derive(Debug)]
struct BonePlan {
    ports: Vec<(String, Option<Argument>)>,
    scalar: ScalarPlan,
}

impl BonePlan {
    fn matches(&self, apps: &[&Application]) -> bool {
        self.ports.len() == apps.len()
            && self
                .ports
                .iter()
                .zip(apps)
                .all(|((port, weight), app)| port == &app.output_id && weight == &app.weight)
    }
}

#[derive(Debug)]
enum Step {
    Call(usize, Vec<String>),
    Apply(usize, ControlDomain, MixMode),
}

/// The pre-physics samples of a specific occurrence survive for its later
/// mesh/bone consumers. This is evaluation state, not persistent document data.
#[derive(Debug, Default, Clone)]
pub struct ControlFrame {
    pub(super) samples: HashMap<usize, Samples>,
    plan: Arc<ControlPlan>,
    compact: Option<playback::Results>,
    // An editor override is scoped to this evaluation, including late mesh
    // and bone channels that are not sampled in the control pass.
    occurrence: Option<Arc<(Vec<String>, Arguments)>>,
    pub contributions: Vec<ControlContribution>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ControlContribution {
    pub application: String,
    pub parameter: String,
    pub blend: ExpressionBlend,
    pub source: FunctionSample,
    pub weight: Option<f32>,
    pub weight_source: Option<FunctionSample>,
    pub before: f32,
    pub after: f32,
}

impl ControlFrame {
    fn new(plan: &Arc<ControlPlan>) -> Self {
        Self {
            plan: plan.clone(),
            occurrence: None,
            samples: HashMap::new(),
            compact: None,
            contributions: Vec::new(),
        }
    }

    fn trace(&self) -> Trace<'_> {
        let mut trace = Trace::default();
        if let Some(occurrence) = &self.occurrence {
            trace.path = &occurrence.0;
            trace.override_inputs = Some(&occurrence.1);
        }
        trace
    }

    pub(crate) fn validate(&self, program: Option<&FunctionProgram>) -> Result<(), Status> {
        if program.is_some_and(|p| Arc::ptr_eq(&self.plan, &p.controls)) {
            Ok(())
        } else {
            Err(Status::error("STALE_CONTROL_FRAME", CHARACTER_INSTANCE))
        }
    }

    /// Charge the per-occurrence samples, arguments and provenance to seek
    /// checkpoints. The immutable plan is shared with the document.
    pub fn estimated_bytes(&self) -> usize {
        fn sample(s: &FunctionSample) -> usize {
            std::mem::size_of::<FunctionSample>()
                + s.definition.capacity()
                + s.path.capacity() * std::mem::size_of::<String>()
                + s.path.iter().map(String::capacity).sum::<usize>()
                + s.arguments.keys().map(|k| k.capacity() + 64).sum::<usize>()
        }
        std::mem::size_of::<Self>()
            + 64
            + self
                .compact
                .as_ref()
                .map_or(0, playback::Results::estimated_bytes)
            + self.samples.capacity() * 64
            + self
                .samples
                .values()
                .flat_map(|r| r.iter())
                .map(|(k, v)| 64 + k.capacity() + sample(v))
                .sum::<usize>()
            + self.contributions.capacity() * std::mem::size_of::<ControlContribution>()
            + self
                .contributions
                .iter()
                .map(|c| {
                    c.application.capacity()
                        + c.parameter.capacity()
                        + sample(&c.source)
                        + c.weight_source.as_ref().map_or(0, sample)
                })
                .sum::<usize>()
    }
}

/// Resolve a single source through local value links. A joint sampler
/// belongs to all its axes, so no one axis may change its composition.
/// Weight links affect strength, never the identity of the producer.
fn source_mix<'a>(
    schedules: &HashMap<String, Schedule>,
    instance: &Instance,
    root: &'a Composite,
    producer: &'a Call,
    port: &'a str,
) -> Option<MixMode> {
    if instance.mix_modes.is_empty() {
        return None;
    }
    let schedule = &schedules[&instance.function_id];
    let mut axis = None;
    let mut pending = vec![(producer, port)];
    let mut visited = HashSet::new();
    while let Some((call, port)) = pending.pop() {
        if !visited.insert((&call.id, port)) {
            continue;
        }
        for (formal, arg) in &call.arguments {
            if !Schedule::reads(schedules, call, formal, port) {
                continue;
            }
            match arg {
                Argument::Input(id) => {
                    if axis.is_some_and(|other| other != id) {
                        return None;
                    }
                    axis = Some(id);
                }
                Argument::Output { call_id, output_id } => {
                    pending.push((&root.calls[schedule.calls[call_id]], output_id));
                }
                Argument::Constant { .. } => {}
            }
        }
    }
    instance.mix_modes.get(axis?).copied()
}

impl ControlPlan {
    pub(in crate::function) fn compile(
        graph: &FunctionGraph,
        schedules: &HashMap<String, Schedule>,
        routes: &Routes<'_>,
        units: &HashMap<&str, Unit>,
    ) -> Result<Self, Status> {
        for (id, instance) in &graph.instances {
            for a in &instance.applications {
                if let Some(weight) = a.weight().filter(|_| a.target.control_id().is_none()) {
                    let ordered = a.rotation_bone().is_some()
                        && id.starts_with("rig/")
                        && id == &instance.function_id
                        && matches!(weight,Argument::Constant{unit:Unit::Weight,value} if (0.0..=1.).contains(value));
                    if a.bone_channel().is_none() || (id != CHARACTER_INSTANCE && !ordered) {
                        return Err(Status::error("INVALID_BONE_APPLICATION", &a.id));
                    }
                }
                if let Some((_, component)) = a.bone_channel().filter(|_| id == CHARACTER_INSTANCE)
                {
                    let schedule = &schedules[&instance.function_id];
                    if schedule.requires_session(&a.output_id) {
                        return Err(Status::error("FUNCTION_SESSION_REQUIRED", &a.id));
                    }
                    if schedule::output_unit(
                        graph,
                        routes,
                        units,
                        &instance.function_id,
                        &a.output_id,
                    )? != component.unit()
                    {
                        return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &a.id));
                    }
                }
                if a.target.control_id().is_some()
                    && id != CHARACTER_INSTANCE
                    && (a.weight.is_some() || a.control_blend() != ExpressionBlend::Overwrite)
                {
                    return Err(Status::error("INVALID_CONTROL_APPLICATION", &a.id));
                }
            }
        }
        let Some(instance) = graph.instances.get(CHARACTER_INSTANCE) else {
            return Ok(Self::default());
        };
        let apps = &instance.applications;
        let has_controls = apps
            .iter()
            .any(|a| a.target.control_id().is_some() || a.weight.is_some());
        if !has_controls && instance.mix_modes.is_empty() {
            return Ok(Self::default());
        }
        let root = &instance.function_id;
        let Some(FunctionDef::Composite(c)) = graph.functions.get(root) else {
            // A standalone table or step can be compiled in isolation while
            // authoring. It has no local calls or control schedule.
            if !has_controls {
                return Ok(Self::default());
            }
            return Err(Status::error("MISSING_COMPOSITE", root));
        };
        let schedule = &schedules[root];
        let mut modes = HashMap::new();
        if !instance.mix_modes.is_empty() {
            for app in apps {
                let (producer, export) = schedule.export(c, &app.output_id)?;
                if let Some(mode) = source_mix(schedules, instance, c, producer, &export.output_id)
                {
                    modes.insert(app.output_id.clone(), mode);
                }
            }
        }
        let plan = Self {
            modes: Arc::new(modes),
            ..Self::default()
        };
        if !has_controls {
            return Ok(plan);
        }
        let domains: HashMap<_, _> = c
            .inputs
            .iter()
            .filter_map(|p| match p.domain {
                Domain::Control(d) => Some((p.id.as_str(), d)),
                _ => None,
            })
            .collect();
        // Calls and applications share one DAG. An application depends on
        // its producers and the preceding contribution to the same target.
        let n = apps.len();
        let mut deps = vec![Vec::new(); n];
        let mut sources = vec![Vec::new(); n];
        let mut previous = HashMap::new();
        let mut ports = vec![HashSet::new(); c.calls.len()];
        let mut pending = Vec::new();
        for (i, app) in apps.iter().enumerate() {
            if let Some(weight) = app.weight() {
                match weight {
                    Argument::Constant {
                        unit: Unit::Weight,
                        value,
                    } if (0.0..=1.0).contains(value) => {}
                    Argument::Output { call_id, output_id } => {
                        let j = *schedule
                            .calls
                            .get(call_id)
                            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call_id))?;
                        if schedule::output_unit(
                            graph,
                            routes,
                            units,
                            &c.calls[j].function_id,
                            output_id,
                        )? != Unit::Weight
                        {
                            return Err(Status::error("INVALID_CONTROL_WEIGHT", &app.id));
                        }
                        if schedule.blocked_call(graph, schedules, &c.calls[j], output_id) {
                            return Err(session_error(
                                graph,
                                schedules,
                                root,
                                &format!("{}.weight", app.id),
                                &c.calls[j],
                                output_id,
                            ));
                        }
                        ports[j].insert(output_id.as_str());
                        if app.target.control_id().is_some() {
                            sources[i].push((j, output_id.as_str()));
                        }
                    }
                    _ => return Err(Status::error("INVALID_CONTROL_WEIGHT", &app.id)),
                }
            }
            let Some(input_id) = app.target.control_id() else {
                continue;
            };
            if !domains.contains_key(input_id.as_str()) {
                return Err(Status::error("MISSING_CONTROL", input_id));
            }
            let (producer, export) = schedule.export(c, &app.output_id)?;
            let from = schedule.calls[&producer.id];
            let unit = schedule::output_unit(
                graph,
                routes,
                units,
                &producer.function_id,
                &export.output_id,
            )?;
            if Some(unit) != schedule::application_unit(app) {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
            }
            if schedule.requires_session(&app.output_id) {
                return Err(session_error(
                    graph,
                    schedules,
                    root,
                    &app.output_id,
                    producer,
                    &export.output_id,
                ));
            }
            let node = i;
            pending.push(node);
            sources[node].push((from, export.output_id.as_str()));
            if let Some(prior) = previous.insert(input_id.as_str(), node) {
                deps[node].push(prior);
            }
        }
        if !apps.iter().any(|a| a.target.control_id().is_some()) {
            // A bone weight needs validation above, but no control steps.
            // Keep the source policies used by pose evaluation.
            return Ok(plan);
        }
        // Keep pre-physics siblings used by other applications, but don't
        // demand an unconnected export just because it shares an occurrence.
        for app in apps {
            if !schedule.requires_session(&app.output_id) {
                let (call, export) = schedule.export(c, &app.output_id)?;
                ports[schedule.calls[&call.id]].insert(export.output_id.as_str());
            }
        }
        schedule.propagate_demand(c, &mut ports, schedules, |_, _| {});
        // An occurrence can have an output that feeds a parameter and
        // another one that reads the updated parameter. Keep their dependency
        // edges separate until we know which ports can run together.
        let mut groups: Vec<(usize, Vec<String>)> = Vec::new();
        let mut siblings = vec![Vec::new(); c.calls.len()];
        let mut producer = HashMap::new();
        for &i in &schedule.order {
            let call = &c.calls[i];
            let mut requested: Vec<_> = ports[i].drain().collect();
            requested.sort_unstable();
            let mut together = HashMap::new();
            for port in requested {
                let mut reads = Vec::new();
                for (formal, arg) in &call.arguments {
                    if !Schedule::reads(schedules, call, formal, port) {
                        continue;
                    }
                    match arg {
                        Argument::Input(p) => {
                            if let Some(&writer) = previous.get(p.as_str()) {
                                reads.push(writer);
                            }
                        }
                        Argument::Output { call_id, output_id } => {
                            reads.push(producer[&(schedule.calls[call_id], output_id.as_str())])
                        }
                        Argument::Constant { .. } => {}
                    }
                }
                reads.sort_unstable();
                reads.dedup();
                let node = *together.entry(reads.clone()).or_insert_with(|| {
                    let index = deps.len();
                    deps.push(reads);
                    groups.push((i, Vec::new()));
                    siblings[i].push(index);
                    index
                });
                groups[node - n].1.push(port.to_owned());
                producer.insert((i, port), node);
            }
        }
        for (node, edges) in sources.into_iter().enumerate() {
            deps[node].extend(edges.iter().map(|edge| producer[edge]));
        }
        // Once an occurrence is used by a control, retain all its demanded
        // pure ports, including the extra predecessors of later consumers.
        // Unrelated calls remain in the geometry pass.
        let mut used = vec![false; deps.len()];
        let mut readers = vec![Vec::new(); deps.len()];
        let mut count = vec![0usize; deps.len()];
        // Calls are numbered in schedule order. Drain ready calls before
        // writes so siblings with different pure predecessors run together.
        let priority = |i: usize| Reverse((i < n, i));
        let mut ready = BinaryHeap::new();
        while let Some(i) = pending.pop() {
            if std::mem::replace(&mut used[i], true) {
                continue;
            }
            if i >= n {
                pending.append(&mut siblings[groups[i - n].0]);
            }
            count[i] = deps[i].len();
            if count[i] == 0 {
                ready.push(priority(i));
            }
            for &j in &deps[i] {
                readers[j].push(i);
                pending.push(j);
            }
        }
        let mut steps = Vec::new();
        while let Some(Reverse((_, i))) = ready.pop() {
            if i >= n {
                let (call, requested) = &mut groups[i - n];
                match steps.last_mut() {
                    Some(Step::Call(previous, ports)) if previous == call => {
                        ports.append(requested)
                    }
                    _ => steps.push(Step::Call(*call, std::mem::take(requested))),
                }
            } else if let Some(input_id) = apps[i].target.control_id() {
                let mode = plan
                    .modes
                    .get(&apps[i].output_id)
                    .copied()
                    .unwrap_or_else(|| apps[i].control_blend().into());
                steps.push(Step::Apply(i, domains[input_id.as_str()], mode));
            }
            for &reader in &readers[i] {
                count[reader] -= 1;
                if count[reader] == 0 {
                    ready.push(priority(reader));
                }
            }
        }
        if let Some(mut node) = count.iter().position(|&k| k != 0) {
            let mut seen = HashMap::new();
            let mut chain = Vec::new();
            loop {
                let label = if node >= n {
                    c.calls[groups[node - n].0].id.clone()
                } else {
                    let app = &apps[node];
                    let Some(input_id) = app.target.control_id() else {
                        unreachable!()
                    };
                    format!("{}({input_id})", app.id)
                };
                if let Some(start) = seen.insert(node, chain.len()) {
                    chain.push(label);
                    return Err(Status::error(
                        "CONTROL_CYCLE",
                        format!("{root}/{}", chain[start..].join(" ← ")),
                    ));
                }
                chain.push(label);
                node = *deps[node].iter().find(|&&j| count[j] > 0).unwrap();
            }
        }
        Ok(Self {
            steps: steps.into(),
            ..plan
        })
    }
}

impl FunctionProgram {
    /// Policy compiled for one character output, shared by playback and inspection.
    pub fn playback_controls(&self) -> impl Iterator<Item = (&Application, MixMode)> {
        self.controls.steps.iter().filter_map(|step| match step {
            Step::Apply(i, _, mode) => Some((
                &self.instances()[CHARACTER_INSTANCE].applications[*i],
                *mode,
            )),
            Step::Call(..) => None,
        })
    }
    pub fn character_mix(&self, output: &str) -> Option<MixMode> {
        self.controls.modes.get(output).copied()
    }

    /// Resolve a prospective connection before it has an application.
    pub fn character_call_mix(&self, call: &str, port: &str) -> Option<MixMode> {
        let actor = self.instances().get(CHARACTER_INSTANCE)?;
        let FunctionDef::Composite(root) = self.definition(&actor.function_id)? else {
            return None;
        };
        let producer = root
            .calls
            .get(*self.schedules[&actor.function_id].calls.get(call)?)?;
        source_mix(&self.schedules, actor, root, producer, port)
    }

    // A curve can be sampled at any coordinate, but a sparse application
    // contributes only from its first key. Do not change sampling for other uses.
    fn contribution_sample(&self, sample: &FunctionSample) -> FunctionSample {
        let mut result = sample.clone();
        if let Some(FunctionDef::Curve(curve)) = self.definition(&result.definition) {
            if result
                .arguments
                .get(&curve.input_id)
                .is_some_and(|v| *v < curve.initial.time)
            {
                result.value = SampleValue::Inactive;
            }
        }
        result
    }

    pub fn drives_controls(&self) -> bool {
        !self.controls.steps.is_empty()
    }

    /// Resolve the role's public inputs atomically. Unlike sample_outputs,
    /// this runs the instance's ordered applications and records their provenance.
    pub fn apply_controls(&self, values: &mut Arguments) -> Result<ControlFrame, Status> {
        self.resolve_controls(values, None, None)
    }

    /// Evaluate the same isolated control graph as the character viewport.
    pub fn apply_preview_controls(
        &self,
        values: &mut Arguments,
        exclusions: &crate::preview::CharacterExclusions,
    ) -> Result<ControlFrame, Status> {
        self.resolve_controls(values, None, Some(exclusions))
    }

    /// Freeze a single call's inputs without changing the other occurrences
    /// of that definition or bypassing the ordered control contributions.
    pub fn preview_control_call(
        &self,
        values: &mut Arguments,
        path: &[String],
        inputs: &Arguments,
    ) -> Result<ControlFrame, Status> {
        let actor = self
            .graph
            .instances
            .get(CHARACTER_INSTANCE)
            .ok_or_else(|| Status::error("MISSING_INSTANCE", CHARACTER_INSTANCE))?;
        let callee = self.definition_at(&actor.function_id, path)?;
        if path.is_empty() {
            return Err(Status::error("MISSING_FUNCTION_CALL", CHARACTER_INSTANCE));
        }
        self.sample_outputs(callee, inputs, &[])?;
        self.resolve_controls(
            values,
            Some(Arc::new((path.to_vec(), inputs.clone()))),
            None,
        )
    }

    fn resolve_controls(
        &self,
        values: &mut Arguments,
        occurrence: Option<Arc<(Vec<String>, Arguments)>>,
        exclusions: Option<&crate::preview::CharacterExclusions>,
    ) -> Result<ControlFrame, Status> {
        let instance = self
            .graph
            .instances
            .get(CHARACTER_INSTANCE)
            .ok_or_else(|| Status::error("MISSING_INSTANCE", CHARACTER_INSTANCE))?;
        for id in values.keys() {
            if !instance.drivers.contains_key(id) {
                return Err(Status::error("MISSING_PARAMETER", id));
            }
        }
        let root = &instance.function_id;
        let Some(FunctionDef::Composite(c)) = self.graph.functions.get(root) else {
            return Err(Status::error("MISSING_COMPOSITE", root));
        };
        let schedule = &self.schedules[root];
        let mut local = Arguments::new();
        for p in &c.inputs {
            local.insert(p.id.clone(), control_input(p, values)?);
        }
        let mut frame = ControlFrame::new(&self.controls);
        frame.occurrence = occurrence;
        for step in self.controls.steps.iter() {
            let sample = |call: &str, output: &str| &frame.samples[&schedule.calls[call]][output];
            match step {
                Step::Call(i, ports) => {
                    let ports = ports.iter().map(String::as_str).collect::<Vec<_>>();
                    let results = self.invoke(
                        c,
                        &c.calls[*i],
                        &local,
                        &ports,
                        &mut vec![],
                        &mut frame.trace(),
                        |id, port| sample(id, port).scalar(),
                    )?;
                    frame.samples.entry(*i).or_default().extend(results);
                }
                Step::Apply(i, domain, mode) => {
                    let app = &instance.applications[*i];
                    if exclusions.is_some_and(|e| !e.includes(app)) {
                        continue;
                    }
                    let Some(input_id) = app.target.control_id() else {
                        unreachable!()
                    };
                    let export = &c.outputs[schedule.outputs[&app.output_id]];
                    let source =
                        self.contribution_sample(sample(&export.call_id, &export.output_id));
                    let blend = (*mode).into();
                    let (weight, weight_source) = match app.weight() {
                        None => (Some(1.), None),
                        Some(Argument::Constant { value, .. }) => (Some(*value), None),
                        Some(Argument::Output { call_id, output_id }) => {
                            let result = self.contribution_sample(sample(call_id, output_id));
                            (result.scalar(), Some(result))
                        }
                        _ => unreachable!(),
                    };
                    let before = local[input_id];
                    let after =
                        blend_control(app, *mode, *domain, before, source.scalar(), weight)?;
                    *local.get_mut(input_id).unwrap() = after;
                    frame.contributions.push(ControlContribution {
                        application: app.id.clone(),
                        parameter: input_id.clone(),
                        blend,
                        source,
                        weight,
                        weight_source,
                        before,
                        after,
                    });
                }
            }
        }
        *values = local;
        Ok(frame)
    }

    pub fn control_outputs(
        &self,
        inputs: &Arguments,
        outputs: &[String],
        frame: &ControlFrame,
    ) -> Result<Samples, Status> {
        if outputs.is_empty() {
            frame.validate(Some(self))?;
            return Ok(Samples::new());
        }
        let actor = self
            .graph
            .instances
            .get(CHARACTER_INSTANCE)
            .ok_or_else(|| Status::error("MISSING_INSTANCE", CHARACTER_INSTANCE))?;
        let ids = outputs.iter().map(String::as_str).collect::<Vec<_>>();
        self.sample_after_controls(&actor.function_id, inputs, &ids, Some(frame))
    }

    /// All character bone applications in the frozen document's application order.
    pub(crate) fn sample_bone_applications<'a>(
        &self,
        inputs: &Arguments,
        apps: Vec<&'a Application>,
        frame: Option<&ControlFrame>,
    ) -> Result<Vec<(&'a Application, Option<f32>, Option<f32>)>, Status> {
        let root = CHARACTER_INSTANCE;
        if let Some(frame) = frame {
            frame.validate(Some(self))?;
        }
        let outputs = || {
            apps.iter()
                .map(|a| a.output_id.as_str())
                .collect::<Vec<_>>()
        };
        let weights = || {
            let schedule = &self.schedules[root];
            apps.iter()
                .filter_map(|a| match &a.weight {
                    Some(Argument::Output { call_id, output_id }) => {
                        Some((schedule.calls[call_id], output_id.as_str()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        // Retained ports and occurrence overrides come from this particular
        // control frame. Their demand is not fixed by the document alone.
        let plan = if frame.is_none() {
            self.controls
                .bones
                .get_or_init(|| {
                    Some(BonePlan {
                        scalar: ScalarPlan::compile(self, root, &outputs(), &weights())?,
                        ports: apps
                            .iter()
                            .map(|a| (a.output_id.clone(), a.weight.clone()))
                            .collect(),
                    })
                })
                .as_ref()
                .filter(|plan| plan.matches(&apps))
        } else {
            None
        };
        let values = if let Some(plan) = plan {
            plan.scalar.sample(self, root, inputs)?
        } else {
            let outputs = outputs();
            self.check_outputs(root, &outputs)?;
            let weights = weights();
            let mut trace = Trace {
                controls: frame,
                weights: &weights,
                ..frame.map(ControlFrame::trace).unwrap_or_default()
            };
            let samples = self.eval(root, inputs, &outputs, &mut vec![], &mut trace)?;
            outputs
                .iter()
                .map(|id| samples[*id].scalar())
                .chain(trace.weight_values)
                .collect()
        };
        let mut weights = values[apps.len()..].iter().copied();
        Ok(apps
            .into_iter()
            .zip(&values)
            .map(|(a, &value)| {
                let weight = match &a.weight {
                    None => Some(1.),
                    Some(Argument::Constant { value, .. }) => Some(*value),
                    Some(Argument::Output { .. }) => weights.next().expect("sampled local weight"),
                    _ => unreachable!("validated bone weight"),
                };
                (a, value, weight)
            })
            .collect())
    }

    pub(crate) fn sample_after_controls(
        &self,
        root: &str,
        inputs: &Arguments,
        outputs: &[&str],
        frame: Option<&ControlFrame>,
    ) -> Result<Samples, Status> {
        if let Some(frame) = frame {
            frame.validate(Some(self))?;
        }
        self.check_outputs(root, outputs)?;
        let mut trace = Trace {
            controls: frame,
            ..frame.map(ControlFrame::trace).unwrap_or_default()
        };
        self.eval(root, inputs, outputs, &mut vec![], &mut trace)
    }
}

fn control_input(p: &Input, values: &Arguments) -> Result<f32, Status> {
    let Domain::Control(d) = p.domain else {
        return Err(Status::error("INVALID_FUNCTION_DRIVERS", &p.id));
    };
    let value = values.get(&p.id).copied().unwrap_or(d.default_value);
    if !value.is_finite() {
        return Err(Status::error("NON_FINITE", &p.id));
    }
    Ok(coordinate(p.domain, value))
}

fn blend_control(
    app: &Application,
    mode: MixMode,
    domain: ControlDomain,
    before: f32,
    source: Option<f32>,
    weight: Option<f32>,
) -> Result<f32, Status> {
    let (Some(x), Some(w)) = (source, weight) else {
        return Ok(before);
    };
    if !x.is_finite() || !(0.0..=1.0).contains(&w) {
        return Err(Status::error("INVALID_CONTROL_VALUE", &app.id));
    }
    if w == 0. {
        return Ok(before);
    }
    let next = mode.apply(before, x, w);
    if !next.is_finite() {
        return Err(Status::error("NON_FINITE", &app.id));
    }
    Ok(coordinate(Domain::Control(domain), next))
}
