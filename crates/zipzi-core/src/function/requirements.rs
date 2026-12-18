//! Export forwarding identifies the owner of a value. Sampling also needs
//! the axes and only those value inputs actually read by a requested port.
use super::*;
use std::fmt::Write;

pub(super) enum Leaf<'a> {
    Scalar(&'a str, Unit),
    Shape,
    Timeline,
    Inactive,
    Blink,
    Physics,
    Pose,
    Rig,
    Path,
    Spring,
}

impl<'a> Leaf<'a> {
    pub fn of(def: &'a FunctionDef, timeline_unit: Option<Unit>) -> Self {
        use crate::skeleton::ConstraintKind;
        match def {
            FunctionDef::Composite(_) => unreachable!("expected a leaf"),
            FunctionDef::Mapping(_) => Self::Scalar(Constant::OUTPUT, Unit::Control),
            FunctionDef::ScalarGrid(grid) => Self::Scalar(ScalarGrid::OUTPUT, grid.unit),
            FunctionDef::ScalarOp(op) => Self::Scalar(ScalarOp::OUTPUT, op.unit()),
            FunctionDef::Constant(c) => Self::Scalar(Constant::OUTPUT, c.unit),
            FunctionDef::Curve(c) => Self::Scalar(
                &c.output_id,
                c.signature.map_or(Unit::Control, |s| s.output),
            ),
            FunctionDef::Timeline(t) => match t {
                Timeline::Scalar { .. } => {
                    Self::Scalar(Timeline::OUTPUT, timeline_unit.unwrap_or(Unit::Control))
                }
                Timeline::Events(_) | Timeline::PhysicsReset(_) => Self::Inactive,
                _ => Self::Timeline,
            },
            FunctionDef::RigSolver(r) => match r.solver {
                ConstraintKind::Physics(_) => Self::Spring,
                ConstraintKind::Path { .. } => Self::Path,
                ConstraintKind::Ik { .. } | ConstraintKind::Transform { .. } => Self::Rig,
                ConstraintKind::Slider { .. } | ConstraintKind::Function { .. } => {
                    unreachable!("composite step")
                }
            },
            FunctionDef::AutoEyeBlink(_) => Self::Blink,
            FunctionDef::PhysicsRig(_) => Self::Physics,
            FunctionDef::PoseGroup(_) => Self::Pose,
            FunctionDef::Table(_)
            | FunctionDef::Steps(_)
            | FunctionDef::DeformGrid(_)
            | FunctionDef::MeshGrid(_)
            | FunctionDef::WarpGrid(_)
            | FunctionDef::RotationGrid(_)
            | FunctionDef::BoneGrid(_)
            | FunctionDef::GlueGrid(_)
            | FunctionDef::PartGrid(_)
            | FunctionDef::MappedAppearance(_)
            | FunctionDef::SampleWeights(_)
            | FunctionDef::WeightConstraint(_)
            | FunctionDef::Delta(_) => Self::Shape,
        }
    }
    pub fn scalar(&self) -> Option<(&'a str, Unit)> {
        match self {
            Self::Scalar(port, unit) => Some((port, *unit)),
            Self::Blink => Some((Constant::OUTPUT, Unit::Control)),
            _ => None,
        }
    }
    pub fn context(&self) -> Option<&'static str> {
        Some(match self {
            Self::Scalar(..) | Self::Shape | Self::Inactive | Self::Timeline => return None,
            Self::Blink => "AutoEyeBlink scheduler and random state",
            Self::Physics => "physics workspace and particle history",
            Self::Pose => "part controls and opacity history",
            Self::Rig => "current rig pose",
            Self::Path => "current rig pose and deformed path",
            Self::Spring => "current rig pose and spring history",
        })
    }
}

#[derive(Debug, Default)]
pub(super) struct Requirements {
    // Formal indices in deterministic map order. Different outputs can be
    // blocked by different arguments of the same occurrence.
    via: HashMap<usize, Vec<(usize, String)>>,
    outputs: HashSet<usize>,
    // Only Value inputs are indexed. An axis is a prerequisite of every
    // output, including outputs with no direct edge to the axis.
    consumers: HashMap<String, HashSet<String>>,
}

impl Requirements {
    pub fn build(
        graph: &FunctionGraph,
        schedules: &HashMap<String, Schedule>,
        root: &str,
        c: &Composite,
    ) -> Result<Self, Status> {
        let s = &schedules[root];
        let mut needs = Self::default();
        for p in &c.inputs {
            if !p.domain.is_axis() {
                needs.consumers.insert(p.id.clone(), HashSet::new());
            }
        }
        for &i in &s.order {
            for (n, (formal, arg)) in c.calls[i].arguments.iter().enumerate() {
                let Argument::Output { call_id, output_id } = arg else {
                    continue;
                };
                let j = s.calls[call_id];
                if needs
                    .blocker(j, &c.calls[j], output_id, schedules)
                    .is_some()
                    || hosted(graph, schedules, &c.calls[j], output_id)
                {
                    needs.via.entry(i).or_default().push((n, formal.clone()));
                }
            }
        }
        let mut budget = MAX_EXPANDED_CALLS;
        for (index, e) in c.outputs.iter().enumerate() {
            let i = s.calls[&e.call_id];
            if needs
                .blocker(i, &c.calls[i], &e.output_id, schedules)
                .is_some()
                || hosted(graph, schedules, &c.calls[i], &e.output_id)
            {
                needs.outputs.insert(index);
            }
            if needs.consumers.is_empty() {
                continue;
            }
            let mut pending = vec![(i, e.output_id.as_str())];
            let mut seen = HashSet::new();
            while let Some((j, port)) = pending.pop() {
                if !seen.insert((j, port)) {
                    continue;
                }
                let call = &c.calls[j];
                for (formal, arg) in &call.arguments {
                    if !Schedule::reads(schedules, call, formal, port) {
                        continue;
                    }
                    budget = budget
                        .checked_sub(1)
                        .ok_or_else(|| Status::error("FUNCTION_BUDGET", root))?;
                    match arg {
                        Argument::Input(name) => {
                            if let Some(uses) = needs.consumers.get_mut(name) {
                                uses.insert(e.id.clone());
                            }
                        }
                        Argument::Output { call_id, output_id } => {
                            pending.push((s.calls[call_id], output_id))
                        }
                        Argument::Constant { .. } => {}
                    }
                }
            }
        }
        Ok(needs)
    }

    fn blocker(
        &self,
        i: usize,
        call: &Call,
        port: &str,
        schedules: &HashMap<String, Schedule>,
    ) -> Option<usize> {
        self.via
            .get(&i)?
            .iter()
            .find(|(_, formal)| port.is_empty() || Schedule::reads(schedules, call, formal, port))
            .map(|(n, _)| *n)
    }
}

impl Schedule {
    pub(super) fn reads(
        schedules: &HashMap<String, Schedule>,
        call: &Call,
        formal: &str,
        port: &str,
    ) -> bool {
        schedules
            .get(&call.function_id)
            .is_none_or(|s| s.reads_input(formal, port))
    }

    pub(super) fn reads_input(&self, formal: &str, port: &str) -> bool {
        self.needs
            .consumers
            .get(formal)
            .is_none_or(|ports| ports.contains(port))
    }

    pub(super) fn consumers(&self) -> impl Iterator<Item = (&str, &str)> {
        self.needs.consumers.iter().flat_map(|(input, outputs)| {
            outputs
                .iter()
                .map(move |output| (input.as_str(), output.as_str()))
        })
    }

    pub(super) fn is_value(&self, formal: &str) -> bool {
        self.needs.consumers.contains_key(formal)
    }
}

fn hosted(
    graph: &FunctionGraph,
    schedules: &HashMap<String, Schedule>,
    call: &Call,
    port: &str,
) -> bool {
    let id = &call.function_id;
    match schedules.get(id) {
        Some(child) => child.requires_session(port),
        None => Leaf::of(&graph.functions[id], None).context().is_some(),
    }
}

impl Schedule {
    pub fn has_session_outputs(&self) -> bool {
        !self.needs.outputs.is_empty()
    }

    pub fn requires_session(&self, port: &str) -> bool {
        !self.needs.outputs.is_empty()
            && self
                .outputs
                .get(port)
                .is_some_and(|i| self.needs.outputs.contains(i))
    }

    pub fn blocked_call(
        &self,
        graph: &FunctionGraph,
        schedules: &HashMap<String, Schedule>,
        call: &Call,
        port: &str,
    ) -> bool {
        self.needs
            .blocker(self.calls[&call.id], call, port, schedules)
            .is_some()
            || hosted(graph, schedules, call, port)
    }
}

// Walk one selected route iteratively. A long chain of sibling calls does
// not count towards definition nesting depth and must not use the Rust stack.
pub(super) fn session_error<'a>(
    graph: &'a FunctionGraph,
    schedules: &HashMap<String, Schedule>,
    root: &'a str,
    label: &str,
    mut call: &'a Call,
    mut port: &'a str,
) -> Status {
    let mut message = format!("{root}/{label}");
    let mut owner = root;
    loop {
        let s = &schedules[owner];
        let FunctionDef::Composite(c) = &graph.functions[owner] else {
            unreachable!()
        };
        if let Some(n) = s.needs.blocker(s.calls[&call.id], call, port, schedules) {
            let (formal, Argument::Output { call_id, output_id }) =
                call.arguments.iter().nth(n).unwrap()
            else {
                unreachable!()
            };
            write!(message, " → {}.{formal} ← {call_id}.{output_id}", call.id).unwrap();
            call = &c.calls[s.calls[call_id]];
            port = output_id;
            continue;
        }
        write!(message, " → {}.{port}", call.id).unwrap();
        owner = &call.function_id;
        match &graph.functions[owner] {
            FunctionDef::Composite(child) => {
                let (next, e) = schedules[owner].export(child, port).unwrap();
                call = next;
                port = &e.output_id;
            }
            def => {
                let context = Leaf::of(def, None).context().expect("blocked leaf");
                write!(message, " ({owner} requires {context})").unwrap();
                return Status::error("FUNCTION_SESSION_REQUIRED", message);
            }
        }
    }
}
