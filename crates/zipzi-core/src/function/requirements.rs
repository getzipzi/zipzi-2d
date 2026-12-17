//! Export forwarding identifies the owner of a value. Sampling also needs
//! every argument of the chosen occurrence, including unexported producers.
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
                ConstraintKind::Slider { .. } => unreachable!("Slider uses a motion call"),
            },
            FunctionDef::AutoEyeBlink(_) => Self::Blink,
            FunctionDef::PhysicsRig(_) => Self::Physics,
            FunctionDef::PoseGroup(_) => Self::Pose,
            FunctionDef::MeshGrid(_)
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
    // First blocking formal in the call's sorted arguments. No expanded paths.
    via: HashMap<usize, usize>,
    outputs: HashSet<usize>,
}

impl Requirements {
    pub fn build(
        graph: &FunctionGraph,
        schedules: &HashMap<String, Schedule>,
        root: &str,
        c: &Composite,
    ) -> Self {
        let s = &schedules[root];
        let mut needs = Self::default();
        for &i in &s.order {
            let blocked = c.calls[i].arguments.values().position(|arg| {
                let Argument::Output { call_id, output_id } = arg else {
                    return false;
                };
                let j = s.calls[call_id];
                needs.via.contains_key(&j) || hosted(graph, schedules, &c.calls[j], output_id)
            });
            if let Some(port) = blocked {
                needs.via.insert(i, port);
            }
        }
        for (index, e) in c.outputs.iter().enumerate() {
            let i = s.calls[&e.call_id];
            if needs.via.contains_key(&i) || hosted(graph, schedules, &c.calls[i], &e.output_id) {
                needs.outputs.insert(index);
            }
        }
        needs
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
        self.needs.via.contains_key(&self.calls[&call.id]) || hosted(graph, schedules, call, port)
    }

    pub fn blocked_arguments(&self, i: usize) -> bool {
        self.needs.via.contains_key(&i)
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
        if let Some(&n) = s.needs.via.get(&s.calls[&call.id]) {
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
