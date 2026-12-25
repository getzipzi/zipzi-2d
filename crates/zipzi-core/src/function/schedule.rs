//! Definition dependencies and intra-composite data dependencies are two
//! different DAGs. A schedule is local; never expand a shared definition
//! while checking untrusted input.
use super::*;

pub const MAX_CALL_DEPTH: usize = 64;
pub const MAX_EXPANDED_CALLS: usize = 100_000;

#[derive(Default, Debug)]
pub(super) struct Schedule {
    pub order: Vec<usize>,
    pub needs: requirements::Requirements,
    pub calls: HashMap<String, usize>,
    pub outputs: BTreeMap<String, usize>,
    pub depth: usize,
    pub cost: usize,
}

pub(super) fn validate_domain(id: &str, d: Domain) -> Result<(), Status> {
    match d {
        Domain::Seconds { duration, fps, .. } => {
            motions::validate_properties(id, duration, fps, None, None).into_result()
        }
        Domain::Control(c) | Domain::Degrees(c) => {
            if validate_parameter_range(c.minimum, c.maximum, c.default_value).is_err()
                || !(0..=9).contains(&c.decimal_places)
            {
                return Err(Status::error("INVALID_PARAMETER", id));
            }
            Ok(())
        }
        Domain::Value { .. } | Domain::Weight => Ok(()),
    }
}

pub(super) fn curve_limits(id: &str, c: &Curve) -> Result<CurveLimits, Status> {
    let Some(sig) = c.signature else {
        return Ok(CurveLimits {
            end: f32::MAX,
            restricted: false,
        });
    };
    validate_domain(id, sig.domain)?;
    if !sig.domain.contains(c.initial.time) {
        return Err(Status::error(
            "INVALID_FUNCTION_COORDINATE",
            format!("{id}/{}", c.initial.id),
        ));
    }
    let valid = |v: f32| match sig.output {
        Unit::Weight => (0.0..=1.).contains(&v),
        Unit::Seconds => v >= 0.,
        _ => true,
    };
    if !valid(c.initial.value) || c.segments.iter().any(|s| !valid(s.end.value)) {
        return Err(Status::error("INVALID_FUNCTION_VALUE", id));
    }
    if !matches!(sig.domain, Domain::Seconds { .. })
        && c.segments.iter().any(|s| {
            !matches!(
                s.frame_step,
                zipzi_contract::motion_curve::MotionFrameStep::Off {}
            )
        })
    {
        return Err(Status::error("INVALID_MOTION_FRAME_STEP", id));
    }
    Ok(match sig.domain {
        Domain::Seconds {
            duration,
            restricted_beziers,
            ..
        } => CurveLimits {
            end: duration,
            restricted: restricted_beziers,
        },
        Domain::Control(c) | Domain::Degrees(c) => CurveLimits {
            end: c.maximum,
            restricted: false,
        },
        Domain::Value { .. } => return Err(Status::error("INVALID_CURVE_DOMAIN", id)),
        Domain::Weight => CurveLimits {
            end: 1.,
            restricted: false,
        },
    })
}

pub(super) fn application_unit(app: &Application) -> Option<Unit> {
    target_unit(&app.target)
}

pub(super) fn target_unit(t: &Target) -> Option<Unit> {
    use crate::skeleton::Channel as C;
    match t {
        Target::Expression {
            blend: Some(crate::document::ExpressionBlend::Multiply),
            ..
        } => Some(Unit::Ratio),
        Target::Property {
            key: PropertyKey::Parameter { .. },
            contribution: Contribution::Factor,
        } => Some(Unit::Ratio),
        Target::Expression { .. }
        | Target::Property {
            key: PropertyKey::Parameter { .. },
            ..
        } => Some(Unit::Control),
        Target::Property {
            key: PropertyKey::MeshAppearance { .. },
            ..
        } => Some(Unit::Ratio),
        Target::Property {
            key: PropertyKey::ModelOpacity | PropertyKey::PartOpacity { .. },
            ..
        }
        | Target::ModelEffect { .. }
        | Target::Unresolved { .. }
        | Target::Unspecified => Some(Unit::Control),
        Target::Property { key, .. } if key.scene_scalar().is_some() => {
            key.scene_scalar().map(|s| s.unit)
        }
        _ => t.skeletal_channel().map(|(_, channel)| match channel {
            C::Bone(c) => c.unit(),
            C::Constraint(ch) => ch.input_unit(),
            _ => Unit::Weight,
        }),
    }
}

/// Resolve every application of an unsigned motion curve to its defining
/// leaf. A forwarded port has the same unit as a direct application.
pub(super) fn timeline_units<'a>(
    graph: &'a FunctionGraph,
    schedules: &HashMap<String, Schedule>,
) -> Result<HashMap<&'a str, Unit>, Status> {
    let mut units = HashMap::new();
    for instance in graph.instances.values() {
        for app in &instance.applications {
            let Some(unit) = application_unit(app) else {
                continue;
            };
            // A forked timeline may only be reachable through a parent export.
            let mut id = instance.function_id.as_str();
            let mut port = app.output_id.as_str();
            while let Some(FunctionDef::Composite(c)) = graph.functions.get(id) {
                let (call, export) = schedules[id].export(c, port)?;
                id = &call.function_id;
                port = &export.output_id;
            }
            if matches!(
                graph.functions.get(id),
                Some(FunctionDef::Curve(curve)) if curve.signature.is_none() && !matches!(app.target, Target::Unspecified | Target::Unresolved { .. })
            ) && units
                .insert(id, unit)
                .is_some_and(|previous| previous != unit)
            {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &app.id));
            }
        }
    }
    Ok(units)
}

pub(super) fn output_unit(
    graph: &FunctionGraph,
    routes: &Routes<'_>,
    units: &HashMap<&str, Unit>,
    callee: &str,
    output: &str,
) -> Result<Unit, Status> {
    let (source, leaf, exported, port) = match &graph.functions[callee] {
        FunctionDef::Composite(_) => {
            let route = routes
                .get(&(callee, output))
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", output))?;
            (
                route.source_id,
                &graph.functions[route.source_id],
                true,
                route.port,
            )
        }
        leaf => (callee, leaf, false, output),
    };
    if let FunctionDef::Table(t) = leaf {
        return match t.outputs.get(port) {
            Some(Column::Scalar { unit, .. }) => Ok(*unit),
            Some(_) => Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", output)),
            None => Err(Status::error("MISSING_FUNCTION_OUTPUT", output)),
        };
    }
    match Leaf::of(leaf, units.get(source).copied()).scalar() {
        Some((port, unit)) if exported || port == output => Ok(unit),
        Some(_) => Err(Status::error("MISSING_FUNCTION_OUTPUT", output)),
        None => Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", output)),
    }
}

impl Schedule {
    pub(super) fn export<'a>(
        &self,
        c: &'a Composite,
        port: &str,
    ) -> Result<(&'a Call, &'a Export), Status> {
        let index = self
            .outputs
            .get(port)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
        let export = &c.outputs[*index];
        let call = self
            .calls
            .get(&export.call_id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &export.call_id))?;
        Ok((&c.calls[*call], export))
    }

    /// Playback and one-off sampling share the exact same demand closure.
    pub(super) fn propagate_demand<'a>(
        &self,
        c: &'a Composite,
        demand: &mut [HashSet<&'a str>],
        schedules: &HashMap<String, Schedule>,
        mut retain: impl FnMut(usize, &mut HashSet<&'a str>),
    ) {
        for &i in self.order.iter().rev() {
            if !demand[i].is_empty() {
                retain(i, &mut demand[i]);
            }
            if demand[i].is_empty() {
                continue;
            }
            let call = &c.calls[i];
            for (formal, arg) in &call.arguments {
                if !demand[i]
                    .iter()
                    .any(|port| Self::reads(schedules, call, formal, port))
                {
                    continue;
                }
                if let Argument::Output { call_id, output_id } = arg {
                    demand[self.calls[call_id]].insert(output_id.as_str());
                }
            }
        }
    }

    pub(super) fn build(
        id: &str,
        c: &Composite,
        children: &HashMap<String, Schedule>,
    ) -> Result<Self, Status> {
        let mut s = Self {
            calls: c
                .calls
                .iter()
                .enumerate()
                .map(|(i, a)| (a.id.clone(), i))
                .collect(),
            outputs: c
                .outputs
                .iter()
                .enumerate()
                .map(|(i, e)| (e.id.clone(), i))
                .collect(),
            ..Default::default()
        };
        let mut remaining = vec![0usize; c.calls.len()];
        let mut readers = vec![vec![]; c.calls.len()];
        let mut ready = std::collections::VecDeque::new();
        for (i, call) in c.calls.iter().enumerate() {
            let child = children.get(&call.function_id);
            s.depth = s.depth.max(child.map_or(0, |n| n.depth) + 1);
            s.cost = s.cost.saturating_add(child.map_or(0, |n| n.cost) + 1);
            if s.depth > MAX_CALL_DEPTH || s.cost > MAX_EXPANDED_CALLS {
                return Err(Status::error(
                    "FUNCTION_BUDGET",
                    format!("{id}/{} → {}", call.id, call.function_id),
                ));
            }
            for arg in call.arguments.values() {
                if let Argument::Output { call_id, .. } = arg {
                    let producer = *s.calls.get(call_id).ok_or_else(|| {
                        Status::error(
                            "MISSING_FUNCTION_CALL",
                            format!("{id}/{} ← {call_id}", call.id),
                        )
                    })?;
                    readers[producer].push(i);
                    remaining[i] += 1;
                }
            }
            if remaining[i] == 0 {
                ready.push_back(i)
            }
        }
        while let Some(i) = ready.pop_front() {
            s.order.push(i);
            for &reader in &readers[i] {
                remaining[reader] -= 1;
                if remaining[reader] == 0 {
                    ready.push_back(reader)
                }
            }
        }
        if s.order.len() != c.calls.len() {
            let mut i = remaining.iter().position(|r| *r > 0).unwrap();
            let mut chain = vec![];
            let mut seen = HashMap::new();
            loop {
                if let Some(start) = seen.insert(i, chain.len()) {
                    chain.push(c.calls[i].id.as_str());
                    return Err(Status::error(
                        "FUNCTION_OUTPUT_CYCLE",
                        format!("{id}/{}", chain[start..].join(" ← ")),
                    ));
                }
                chain.push(c.calls[i].id.as_str());
                i = c.calls[i]
                    .arguments
                    .values()
                    .find_map(|a| match a {
                        Argument::Output { call_id, .. } if remaining[s.calls[call_id]] > 0 => {
                            Some(s.calls[call_id])
                        }
                        _ => None,
                    })
                    .expect("blocked call has a blocked input");
            }
        }
        Ok(s)
    }
}

pub(super) fn cycle<'a>(
    graph: &'a FunctionGraph,
    pending: &HashMap<&'a str, usize>,
    mut id: &'a str,
) -> Status {
    let mut seen = HashMap::new();
    let mut chain = Vec::new();
    loop {
        if let Some(start) = seen.insert(id, chain.len()) {
            chain.push(id.to_owned());
            return Status::error("FUNCTION_CYCLE", chain[start..].join(" → "));
        }
        let FunctionDef::Composite(c) = &graph.functions[id] else {
            unreachable!()
        };
        let call = c
            .calls
            .iter()
            .find(|call| pending.contains_key(call.function_id.as_str()))
            .unwrap();
        chain.push(format!("{id}/{}", call.id));
        id = &call.function_id;
    }
}
