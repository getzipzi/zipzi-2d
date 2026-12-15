//! Authoring at a composite boundary. A call has no playback state and
//! never implicitly acquires event cursors or a second constraint solver.
use super::*;
use crate::document::{MotionCurve, MotionKey, MotionSegment};
use crate::skeleton::{BoneChannel, Channel};
use std::collections::HashSet;

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

fn argument(value: FunctionValue) -> Argument {
    match value {
        FunctionValue::Constant { unit, value } => Argument::Constant { unit, value },
        FunctionValue::Input { input } => Argument::Input(input),
        FunctionValue::Output { call, output } => Argument::Output {
            call_id: call,
            output_id: output,
        },
    }
}

fn definition<'a>(graph: &'a FunctionGraph, owner: &str) -> Result<&'a Composite, Status> {
    match graph.functions.get(owner) {
        Some(FunctionDef::Composite(c)) => Ok(c),
        _ => Err(Status::error("MISSING_COMPOSITE", owner)),
    }
}
fn definition_mut<'a>(
    graph: &'a mut FunctionGraph,
    owner: &str,
) -> Result<&'a mut Composite, Status> {
    match graph.functions.get_mut(owner) {
        Some(FunctionDef::Composite(c)) => Ok(c),
        _ => Err(Status::error("MISSING_COMPOSITE", owner)),
    }
}
fn targets_mut<'a>(
    graph: &'a mut FunctionGraph,
    catalog: &'a mut FunctionCatalog,
    owner: &str,
) -> Result<&'a mut Vec<Application>, Status> {
    if let Some(instance) = graph
        .instances
        .values_mut()
        .find(|i| i.function_id == owner)
    {
        return Ok(&mut instance.applications);
    }
    catalog
        .get_mut(owner)
        .map(|t| &mut t.applications)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", owner))
}
fn insert(graph: &mut FunctionGraph, name: String, body: FunctionDef) -> Result<(), Status> {
    if name.trim().is_empty() || graph.functions.contains_key(&name) {
        return Err(Status::error("DUPLICATE_ID", name));
    }
    graph.functions.insert(name, body);
    Ok(())
}
fn set_argument(
    graph: &mut FunctionGraph,
    owner: &str,
    call: &str,
    port: &str,
    value: Argument,
) -> Result<(), Status> {
    let slot = definition_mut(graph, owner)?
        .calls
        .iter_mut()
        .find(|c| c.id == call)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call))?
        .arguments
        .get_mut(port)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", port))?;
    *slot = value;
    Ok(())
}

pub(super) fn apply(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    edit: FunctionEdit,
    names: &HashMap<String, String>,
) -> Result<(), Status> {
    use FunctionEdit::*;
    match edit {
        Create {
            id,
            name,
            domain,
            unit,
        } => {
            let domain = match unit {
                Unit::Control => Domain::Control(domain),
                Unit::Degrees => Domain::Degrees(domain),
                _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_INPUT", &id)),
            };
            insert(
                graph,
                id.clone(),
                FunctionDef::Composite(Composite {
                    inputs: vec![Input {
                        id: "x".into(),
                        name: "x".into(),
                        domain,
                    }],
                    ..Default::default()
                }),
            )?;
            catalog.insert(
                id,
                FunctionTemplate {
                    name,
                    applications: vec![],
                },
            );
        }
        AddCall {
            owner,
            id,
            function,
            arguments,
            outputs,
        } => {
            definition(graph, &function)?;
            let mut inputs = BTreeMap::new();
            for a in arguments {
                if inputs.insert(a.port.clone(), argument(a.value)).is_some() {
                    return Err(Status::error("DUPLICATE_FUNCTION_INPUT", &a.port));
                }
            }
            let source = targets_mut(graph, catalog, &function)?;
            let mut selected = outputs.map(|ids| ids.into_iter().collect::<HashSet<_>>());
            let mut exports = Vec::new();
            let mut apps = Vec::new();
            for app in source {
                if matches!(
                    app.target,
                    Target::Timeline {
                        channel: TimelineTarget::Events | TimelineTarget::PhysicsReset { .. }
                    }
                ) || selected
                    .as_mut()
                    .is_some_and(|ids| !ids.remove(&app.output_id))
                {
                    continue;
                }
                let output = format!("{id}/{}", app.output_id);
                exports.push(Export {
                    id: output.clone(),
                    call_id: id.clone(),
                    output_id: app.output_id.clone(),
                });
                apps.push(Application {
                    id: output.clone(),
                    output_id: output,
                    target: app.target.clone(),
                });
            }
            if let Some(missing) = selected.into_iter().flatten().next() {
                return Err(Status::error("MISSING_FUNCTION_OUTPUT", missing));
            }
            let c = definition_mut(graph, &owner)?;
            c.calls.push(Call {
                id,
                function_id: function,
                arguments: inputs,
                weights: None,
            });
            c.outputs.extend(exports);
            targets_mut(graph, catalog, &owner)?.extend(apps);
        }
        ExposeOutputs { owner, call } => {
            let c = definition(graph, &owner)?;
            let source = c
                .calls
                .iter()
                .find(|a| a.id == call)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?
                .function_id
                .clone();
            let existing: HashSet<_> = c
                .outputs
                .iter()
                .filter(|e| e.call_id == call)
                .map(|e| e.output_id.clone())
                .collect();
            let targets = targets_mut(graph, catalog, &source)?.clone();
            for app in targets {
                if existing.contains(&app.output_id)
                    || matches!(
                        app.target,
                        Target::Timeline {
                            channel: TimelineTarget::Events | TimelineTarget::PhysicsReset { .. }
                        }
                    )
                {
                    continue;
                }
                let output = format!("{call}/{}", app.output_id);
                definition_mut(graph, &owner)?.outputs.push(Export {
                    id: output.clone(),
                    call_id: call.clone(),
                    output_id: app.output_id,
                });
                targets_mut(graph, catalog, &owner)?.push(Application {
                    id: output.clone(),
                    output_id: output,
                    target: app.target,
                });
            }
        }
        SetArgument {
            owner,
            call,
            argument: a,
        } => set_argument(graph, &owner, &call, &a.port, argument(a.value))?,
        ArgumentKey {
            owner,
            call,
            port,
            axis,
            curve,
            create,
            coordinate,
            value,
        } => {
            let c = definition(graph, &owner)?;
            let x = c
                .inputs
                .iter()
                .find(|i| i.id == axis)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &axis))?
                .domain;
            let child = c
                .calls
                .iter()
                .find(|a| a.id == call)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
            let y = definition(graph, &child.function_id)?
                .inputs
                .iter()
                .find(|i| i.id == port)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &port))?
                .domain;
            if !x.contains(coordinate) || !y.contains(value) {
                return Err(Status::error("INVALID_FUNCTION_COORDINATE", &call));
            }
            if create {
                if matches!(child.arguments.get(&port), Some(Argument::Output { .. })) {
                    return Err(Status::error("FUNCTION_OUTPUT_CONNECTED", &call));
                }
                let source = id();
                insert(
                    graph,
                    curve.clone(),
                    new_curve(x, y.unit(), coordinate, value),
                )?;
                definition_mut(graph, &owner)?
                    .calls
                    .push(curve_call(source.clone(), curve, axis));
                set_argument(
                    graph,
                    &owner,
                    &call,
                    &port,
                    Argument::Output {
                        call_id: source,
                        output_id: "value".into(),
                    },
                )?;
            } else {
                let Some(Argument::Output { call_id, output_id }) = child.arguments.get(&port)
                else {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &call));
                };
                let source = c
                    .calls
                    .iter()
                    .find(|a| a.id == *call_id && a.function_id == curve)
                    .ok_or_else(|| Status::error("STALE_FUNCTION_SOURCE", &curve))?;
                let Some(FunctionDef::Curve(body)) = graph.functions.get(&curve) else {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &curve));
                };
                if output_id != &body.output_id
                    || source
                        .arguments
                        .get(&body.input_id)
                        .and_then(Argument::input)
                        != Some(&axis)
                {
                    return Err(Status::error("STALE_FUNCTION_SOURCE", &curve));
                }
                key(graph, &curve, None, coordinate, value)?;
            }
        }
        RotationKey {
            owner,
            bone,
            coordinate,
            value,
        } => {
            let target = Target::Timeline {
                channel: TimelineTarget::Scalar {
                    target: bone,
                    channel: Channel::Bone(BoneChannel::Rotation),
                },
            };
            let t = catalog
                .get(&owner)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
            let c = definition(graph, &owner)?;
            if let Some(a) = t.applications.iter().find(|a| a.target == target) {
                let entry = c
                    .outputs
                    .iter()
                    .find(|e| e.id == a.output_id)
                    .and_then(|e| c.calls.iter().find(|p| p.id == e.call_id))
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &a.id))?;
                let curve = entry.function_id.clone();
                key(graph, &curve, None, coordinate, value)?;
            } else {
                let [x] = c.inputs.as_slice() else {
                    return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", &owner));
                };
                let (axis, domain) = (x.id.clone(), x.domain);
                let curve = id();
                let track = id();
                insert(
                    graph,
                    curve.clone(),
                    new_curve(domain, Unit::Degrees, coordinate, value),
                )?;
                let c = definition_mut(graph, &owner)?;
                c.calls.push(curve_call(track.clone(), curve, axis));
                c.outputs.push(Export {
                    id: track.clone(),
                    call_id: track.clone(),
                    output_id: "value".into(),
                });
                targets_mut(graph, catalog, &owner)?.push(Application {
                    id: track.clone(),
                    output_id: track,
                    target,
                });
            }
        }
        MoveKey {
            definition,
            key: k,
            coordinate,
            value,
        } => key(graph, &definition, Some(&k), coordinate, value)?,
        ExtractMeshes {
            definition: id,
            name,
            call,
            bindings,
        } => extract_meshes(graph, catalog, id, name, call, bindings)?,
        IndependentKey {
            instance,
            path,
            definition: expected,
            key: k,
            coordinate,
            value,
        } => {
            let source = fork(graph, catalog, &instance, &path, &expected, names)?;
            key(graph, &source, Some(&k), coordinate, value)?;
        }
        RemoveCall { owner, call } => {
            let c = definition_mut(graph, &owner)?;
            let index = c
                .calls
                .iter()
                .position(|p| p.id == call)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &call))?;
            c.calls.remove(index);
            let outputs: HashSet<_> = c
                .outputs
                .iter()
                .filter(|e| e.call_id == call)
                .map(|e| e.id.clone())
                .collect();
            c.outputs.retain(|e| e.call_id != call);
            targets_mut(graph, catalog, &owner)?.retain(|a| !outputs.contains(&a.output_id));
        }
    }
    Ok(())
}

fn new_curve(domain: Domain, output: Unit, time: f32, value: f32) -> FunctionDef {
    FunctionDef::Curve(Curve {
        signature: Some(CurveSignature { domain, output }),
        input_id: "x".into(),
        output_id: "value".into(),
        initial: MotionKey {
            id: id(),
            time,
            value,
        },
        segments: Arc::default(),
    })
}
fn curve_call(id: String, function_id: String, axis: String) -> Call {
    Call {
        id,
        function_id,
        arguments: BTreeMap::from([("x".into(), axis.into())]),
        weights: None,
    }
}
fn key(
    graph: &mut FunctionGraph,
    source: &str,
    existing: Option<&str>,
    time: f32,
    value: f32,
) -> Result<(), Status> {
    if !time.is_finite() || !value.is_finite() {
        return Err(Status::error("INVALID_FUNCTION_COORDINATE", source));
    }
    if let Some(FunctionDef::Timeline(Timeline::Scalar {
        initial_key_id,
        curve,
    })) = graph.functions.get_mut(source)
    {
        let key = existing.ok_or_else(|| Status::error("FUNCTION_SOURCE_REQUIRED", source))?;
        let point = if initial_key_id == key {
            &mut curve.initial
        } else {
            &mut Arc::make_mut(&mut curve.segments)
                .iter_mut()
                .find(|s| s.key_id == key)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_KEY", key))?
                .end
        };
        point.value = value;
        point.time = time;
        return Ok(());
    }
    let Some(FunctionDef::Curve(curve)) = graph.functions.get_mut(source) else {
        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", source));
    };
    if curve.signature.is_none() && existing.is_none() {
        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", source));
    }
    if curve
        .signature
        .is_some_and(|sig| !sig.domain.contains(time))
    {
        return Err(Status::error("INVALID_FUNCTION_COORDINATE", source));
    }
    let segments = Arc::make_mut(&mut curve.segments);
    let mut keys =
        std::iter::once(&mut curve.initial).chain(segments.iter_mut().map(|s| &mut s.end));
    if let Some(k) = keys.find(|k| existing.map_or(k.time == time, |id| k.id == id)) {
        k.time = time;
        k.value = value;
    } else if let Some(missing) = existing {
        return Err(Status::error("MISSING_FUNCTION_KEY", missing));
    } else {
        let mut k = MotionKey {
            id: id(),
            time,
            value,
        };
        if time < curve.initial.time {
            std::mem::swap(&mut k, &mut curve.initial)
        }
        let index = segments.partition_point(|s| s.end.time < k.time);
        segments.insert(index, MotionSegment::new(k, MotionCurve::Linear {}));
    }
    Ok(())
}

impl DocumentBuilder {
    pub fn edit_function(&mut self, edit: FunctionEdit) -> Result<(), Status> {
        self.edit_function_batch(vec![edit])
    }

    /// Validate a group of dependent edits as one graph. Multiple views of
    /// one source key must agree on its new value and coordinate.
    pub fn edit_function_batch(&mut self, edits: Vec<FunctionEdit>) -> Result<(), Status> {
        let mut names = HashMap::new();
        if edits
            .iter()
            .any(|e| matches!(e, FunctionEdit::IndependentKey { .. }))
        {
            for id in self.motion_order() {
                if let Some(m) = self.motion(id) {
                    names.insert(id.clone(), m.name.clone());
                }
            }
        }
        self.edit_functions(|graph, catalog| {
            let mut keys = HashMap::new();
            for edit in edits {
                let write = match &edit {
                    FunctionEdit::MoveKey {
                        definition,
                        key,
                        coordinate,
                        value,
                    } => Some(((definition.clone(), key.clone()), (*coordinate, *value))),
                    FunctionEdit::ArgumentKey {
                        curve,
                        coordinate,
                        value,
                        ..
                    } => Some((
                        (curve.clone(), coordinate.to_string()),
                        (*coordinate, *value),
                    )),
                    FunctionEdit::RotationKey {
                        owner,
                        bone,
                        coordinate,
                        value,
                    } => Some((
                        (owner.clone(), format!("{bone}/{coordinate}")),
                        (*coordinate, *value),
                    )),
                    _ => None,
                };
                if let Some((address, point)) = write {
                    if let Some(previous) = keys.insert(address.clone(), point) {
                        if previous != point {
                            return Err(Status::error("CONFLICTING_FUNCTION_KEY", address.1));
                        }
                        continue;
                    }
                }
                apply(graph, catalog, edit, &names)?;
            }
            Ok(())
        })
    }
}

/// Copy just the spine of the path. Each copy retains the call and key IDs
/// local to that definition. An unchanged sibling still refers to its original.
fn fork(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    instance: &str,
    path: &[String],
    expected: &str,
    names: &HashMap<String, String>,
) -> Result<String, Status> {
    if path.is_empty() || path.len() > MAX_CALL_DEPTH {
        return Err(Status::error("INVALID_FUNCTION_PATH", instance));
    }
    let mut owner = graph
        .instances
        .get(instance)
        .ok_or_else(|| Status::error("MISSING_INSTANCE", instance))?
        .function_id
        .clone();
    for step in path {
        let c = definition(graph, &owner)?;
        let source = c
            .calls
            .iter()
            .find(|c| c.id == *step)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", step))?
            .function_id
            .clone();
        let new_id = id();
        let body = graph
            .functions
            .get(&source)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_FUNCTION", &source))?;
        if matches!(body, FunctionDef::Composite(_)) {
            let name = catalog
                .get(&source)
                .map(|t| t.name.clone())
                .or_else(|| {
                    graph
                        .instances
                        .iter()
                        .find(|(_, i)| i.function_id == source)
                        .and_then(|(id, _)| names.get(id).cloned())
                })
                .or_else(|| {
                    definition(graph, &source)
                        .ok()?
                        .inputs
                        .first()
                        .map(|i| i.name.clone())
                })
                .unwrap_or_else(|| source.clone());
            let applications = targets_mut(graph, catalog, &source)?.clone();
            catalog.insert(
                new_id.clone(),
                FunctionTemplate {
                    name: format!("{name} · {}", &new_id[..6]),
                    applications,
                },
            );
        } else if source != expected {
            return Err(Status::error("STALE_FUNCTION_SOURCE", step));
        }
        insert(graph, new_id.clone(), body)?;
        let c = definition_mut(graph, &owner)?;
        c.calls
            .iter_mut()
            .find(|c| c.id == *step)
            .unwrap()
            .function_id = new_id.clone();
        owner = new_id;
    }
    Ok(owner)
}

fn extract_meshes(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    source: String,
    name: String,
    call: String,
    bindings: Vec<String>,
) -> Result<(), Status> {
    let selected: HashSet<_> = bindings.iter().collect();
    let root = definition(graph, CHARACTER_INSTANCE)?;
    let calls: Vec<_> = root
        .calls
        .iter()
        .filter(|c| {
            selected.contains(&c.id)
                && matches!(
                    graph.functions.get(&c.function_id),
                    Some(FunctionDef::MeshGrid(_))
                )
        })
        .cloned()
        .collect();
    if calls.is_empty() || calls.len() != bindings.len() {
        return Err(Status::error("INVALID_FUNCTION_SELECTION", source));
    }
    let dependencies: HashSet<_> = calls
        .iter()
        .flat_map(|c| c.arguments.values().filter_map(Argument::input))
        .collect();
    let inputs: Vec<_> = root
        .inputs
        .iter()
        .filter(|i| dependencies.contains(i.id.as_str()))
        .cloned()
        .collect();
    let arguments = inputs
        .iter()
        .map(|p| (p.id.clone(), p.id.clone().into()))
        .collect();
    let outputs = root
        .outputs
        .iter()
        .filter(|e| selected.contains(&e.id))
        .cloned()
        .collect();
    let applications = graph.instances[CHARACTER_INSTANCE]
        .applications
        .iter()
        .filter(|a| selected.contains(&a.id))
        .cloned()
        .collect();
    insert(
        graph,
        source.clone(),
        FunctionDef::Composite(Composite {
            inputs,
            calls,
            outputs,
        }),
    )?;
    catalog.insert(source.clone(), FunctionTemplate { name, applications });
    let root = definition_mut(graph, CHARACTER_INSTANCE)?;
    root.calls.retain(|a| !selected.contains(&a.id));
    root.calls.push(Call {
        id: call.clone(),
        function_id: source,
        arguments,
        weights: None,
    });
    for e in root.outputs.iter_mut().filter(|e| selected.contains(&e.id)) {
        e.call_id = call.clone();
        e.output_id = e.id.clone();
    }
    Ok(())
}
