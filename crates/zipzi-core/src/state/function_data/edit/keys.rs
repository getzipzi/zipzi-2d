//! Curve creation, occurrence-local copies and edits by stable key identity.
use super::*;

impl GraphEditor<'_> {
    pub(super) fn argument_key(
        &mut self,
        owner: String,
        call: String,
        port: String,
        axis: String,
        curve: String,
        create: bool,
        coordinate: f32,
        value: f32,
    ) -> Result<(), Status> {
        let c = definition(self.graph, &owner)?;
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
        let y = definition(self.graph, &child.function_id)?
            .inputs
            .iter()
            .find(|i| i.id == port)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &port))?
            .domain;
        if !x.is_axis() || !x.contains(coordinate) || !y.contains(value) {
            return Err(Status::error("INVALID_FUNCTION_COORDINATE", &call));
        }
        if create {
            if matches!(child.arguments.get(&port), Some(Argument::Output { .. })) {
                return Err(Status::error("FUNCTION_OUTPUT_CONNECTED", &call));
            }
            let source = id();
            let body = new_curve(x, y.unit(), coordinate, value);
            self.writes
                .record(&curve, &body.initial.id, coordinate, value)?;
            insert(self.graph, curve.clone(), FunctionDef::Curve(body))?;
            definition_mut(self.graph, &owner)?
                .calls
                .push(curve_call(source.clone(), curve, axis));
            set_argument(
                self.graph,
                &owner,
                &call,
                &port,
                Argument::Output {
                    call_id: source,
                    output_id: "value".into(),
                },
            )?;
        } else {
            let Some(Argument::Output { call_id, output_id }) = child.arguments.get(&port) else {
                return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &call));
            };
            let source = c
                .calls
                .iter()
                .find(|a| a.id == *call_id && a.function_id == curve)
                .ok_or_else(|| Status::error("STALE_FUNCTION_SOURCE", &curve))?;
            let Some(FunctionDef::Curve(body)) = self.graph.functions.get(&curve) else {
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
            key(
                &mut self.writes,
                self.graph,
                &curve,
                None,
                coordinate,
                value,
            )?;
        }
        Ok(())
    }

    pub(super) fn scalar_key(
        &mut self,
        owner: String,
        call: String,
        axis: String,
        unit: Unit,
        coordinate: f32,
        value: f32,
    ) -> Result<(), Status> {
        if owner != CHARACTER_INSTANCE && !self.catalog.contains_key(&owner) {
            return Err(Status::error("MISSING_FUNCTION_TEMPLATE", &owner));
        }
        let c = definition(self.graph, &owner)?;
        let domain = c
            .inputs
            .iter()
            .find(|i| i.id == axis)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", &axis))?
            .domain;
        if !domain.is_axis() || !domain.contains(coordinate) || !value.is_finite() {
            return Err(Status::error("INVALID_FUNCTION_COORDINATE", &call));
        }
        if let Some(old) = c.calls.iter().find(|p| p.id == call) {
            let source = old.function_id.clone();
            let Some(FunctionDef::Curve(body)) = self.graph.functions.get(&source) else {
                return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &call));
            };
            // The axis default and display precision can change without
            // rebinding the call. Both domains still check the coordinate.
            if body
                .signature
                .is_none_or(|sig| sig.domain.unit() != domain.unit() || sig.output != unit)
                || old.arguments.get(&body.input_id).and_then(Argument::input)
                    != Some(axis.as_str())
            {
                return Err(Status::error("STALE_FUNCTION_SOURCE", &call));
            }
            key(
                &mut self.writes,
                self.graph,
                &source,
                None,
                coordinate,
                value,
            )?;
        } else {
            let source = id();
            let body = new_curve(domain, unit, coordinate, value);
            self.writes
                .record(&source, &body.initial.id, coordinate, value)?;
            insert(self.graph, source.clone(), FunctionDef::Curve(body))?;
            let c = definition_mut(self.graph, &owner)?;
            c.calls.push(curve_call(call.clone(), source, axis));
            // Local root producers stay internal until explicitly applied.
            if owner != CHARACTER_INSTANCE {
                c.outputs.push(Export {
                    id: call.clone(),
                    call_id: call,
                    output_id: "value".into(),
                });
            }
        }
        Ok(())
    }

    pub(super) fn bone_key(
        &mut self,
        channel: BoneChannel,
        owner: String,
        bone: String,
        coordinate: f32,
        value: f32,
    ) -> Result<(), Status> {
        let target = Target::skeletal(bone, Channel::Bone(channel));
        let t = self
            .catalog
            .get(&owner)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
        let c = definition(self.graph, &owner)?;
        if let Some(a) = t.applications.iter().find(|a| a.target == target) {
            let entry = c
                .outputs
                .iter()
                .find(|e| e.id == a.output_id)
                .and_then(|e| c.calls.iter().find(|p| p.id == e.call_id))
                .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", &a.id))?;
            let curve = entry.function_id.clone();
            key(
                &mut self.writes,
                self.graph,
                &curve,
                None,
                coordinate,
                value,
            )?;
        } else {
            let [x] = c.inputs.as_slice() else {
                return Err(Status::error("INVALID_FUNCTION_ARGUMENTS", &owner));
            };
            let (axis, domain) = (x.id.clone(), x.domain);
            let curve = id();
            let track = id();
            let body = new_curve(domain, channel.unit(), coordinate, value);
            self.writes
                .record(&curve, &body.initial.id, coordinate, value)?;
            insert(self.graph, curve.clone(), FunctionDef::Curve(body))?;
            let c = definition_mut(self.graph, &owner)?;
            c.calls.push(curve_call(track.clone(), curve, axis));
            c.outputs.push(Export {
                id: track.clone(),
                call_id: track.clone(),
                output_id: "value".into(),
            });
            targets_mut(self.graph, self.catalog, &owner)?.push(Application {
                weight: None,
                id: track.clone(),
                output_id: track,
                target,
            });
        }
        Ok(())
    }
}

pub(super) fn new_curve(domain: Domain, output: Unit, time: f32, value: f32) -> Curve {
    Curve {
        signature: Some(CurveSignature { domain, output }),
        input_id: "x".into(),
        output_id: "value".into(),
        initial: MotionKey {
            id: id(),
            time,
            value,
        },
        segments: Arc::default(),
    }
}
/// Follow only the exported result. A switch holds until the next parameter key.
fn switch_source(graph: &FunctionGraph, source: &str) -> bool {
    let Some(root) = graph.instances.get(CHARACTER_INSTANCE) else {
        return false;
    };
    root.applications.iter().any(|app| {
        if !crate::function::constraint_input(app).is_some_and(|(_, ch)| ch.is_discrete())
            && !matches!(&app.target,Target::Property{key,..} if key.is_reflection())
        {
            return false;
        }
        let mut function = &root.function_id;
        let mut port = &app.output_id;
        for _ in 0..=crate::function::MAX_CALL_DEPTH {
            if function == source {
                return true;
            }
            let Some(FunctionDef::Composite(c)) = graph.functions.get(function) else {
                return false;
            };
            let Some(export) = c.outputs.iter().find(|e| e.id == *port) else {
                return false;
            };
            let Some(call) = c.calls.iter().find(|a| a.id == export.call_id) else {
                return false;
            };
            function = &call.function_id;
            port = &export.output_id;
        }
        false
    })
}
pub(super) fn key(
    writes: &mut BatchWrites,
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
        writes.record(source, key, time, value)?;
        point.value = value;
        point.time = time;
        return Ok(());
    }
    let edge = if existing.is_none() && switch_source(graph, source) {
        MotionCurve::Stepped {}
    } else {
        MotionCurve::Linear {}
    };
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
    // Another view may still refer to the original position of a moved
    // key. Do not silently create a second key there if the move ran first.
    if existing.is_none()
        && writes
            .moved
            .get(source)
            .is_some_and(|old| old.contains(&time))
    {
        return Err(Status::error("CONFLICTING_FUNCTION_KEY", source));
    }
    let segments = Arc::make_mut(&mut curve.segments);
    let mut keys =
        std::iter::once(&mut curve.initial).chain(segments.iter_mut().map(|s| &mut s.end));
    if let Some(k) = keys.find(|k| existing.map_or(k.time == time, |id| k.id == id)) {
        writes.record(source, &k.id, time, value)?;
        if k.time != time {
            writes.moved.entry(source.into()).or_default().push(k.time);
        }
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
        writes.record(source, &k.id, time, value)?;
        let index = segments.partition_point(|s| s.end.time < time);
        if time < curve.initial.time {
            std::mem::swap(&mut k, &mut curve.initial);
            segments.insert(0, MotionSegment::new(k, edge));
        } else if index == segments.len() {
            segments.push(MotionSegment::new(k, edge));
        } else {
            let restricted = matches!(
                curve.signature.map(|s| s.domain),
                Some(Domain::Seconds {
                    restricted_beziers: true,
                    ..
                })
            );
            if matches!(segments[index].curve, MotionCurve::AutoSmooth {}) {
                crate::curve::editing::check_auto_insert(
                    curve.initial.point(),
                    segments,
                    index,
                    &k,
                    restricted,
                )?;
            }
            let start = index
                .checked_sub(1)
                .map_or(curve.initial.point(), |i| segments[i].end.point());
            let (mut left, mut right) =
                crate::curve::editing::split(start, &segments[index], k, restricted)?;
            // A numeric edit can explicitly request a different value than the
            // sampled split. Translate only the two handles owned by this key.
            if let (MotionCurve::Bezier { control2, .. }, MotionCurve::Bezier { control1, .. }) =
                (&mut left.curve, &mut right.curve)
            {
                let delta = f64::from(value) - f64::from(left.end.value);
                for handle in [control2, control1] {
                    handle.value = (f64::from(handle.value) + delta) as f32;
                }
                left.end.value = value;
            }
            segments.splice(index..=index, [left, right]);
        }
    }
    Ok(())
}

/// Copy just the spine of the path. Each copy retains the call and key IDs
/// local to that definition. An unchanged sibling still refers to its original.
pub(super) fn fork(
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
                    output_names: catalog
                        .get(&source)
                        .map(|t| t.output_names.clone())
                        .unwrap_or_default(),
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
