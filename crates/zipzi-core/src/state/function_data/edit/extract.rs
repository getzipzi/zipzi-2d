//! Plan a contraction against one immutable snapshot, then publish both
//! definitions in the enclosing edit batch. IDs are local to the new body.
use super::*;
use std::collections::VecDeque;

struct Plan {
    outer: Composite,
    inner: Composite,
    names: BTreeMap<String, String>,
}

pub(super) fn pure(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    owner: String,
    child: String,
    name: String,
    replacement: String,
    calls: Vec<String>,
    scope: ExtractionScope,
) -> Result<(), Status> {
    let plan = plan(graph, catalog, &owner, &child, &replacement, &calls, scope)?;
    insert(graph, child.clone(), FunctionDef::Composite(plan.inner))?;
    catalog.insert(
        child,
        FunctionTemplate {
            name,
            output_names: plan.names,
            applications: vec![],
        },
    );
    *definition_mut(graph, &owner)? = plan.outer;
    Ok(())
}

// Following arguments backwards from all selected nodes finds a path
// leaving and re-entering the selection in linear time. Contraction would
// make the new occurrence depend on its own result.
fn reject_cycle<'a>(
    parent: &'a Composite,
    local: &HashMap<&'a str, &'a Call>,
    selected: &HashSet<&str>,
) -> Result<(), Status> {
    let mut queue = VecDeque::new();
    let mut next = HashMap::new();
    for call in &parent.calls {
        if selected.contains(call.id.as_str()) {
            for source in argument_sources(call) {
                if !selected.contains(source) && !next.contains_key(source) {
                    next.insert(source, call.id.as_str());
                    queue.push_back(source);
                }
            }
        }
    }
    while let Some(id) = queue.pop_front() {
        let call = local
            .get(id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", id))?;
        for source in argument_sources(call) {
            if selected.contains(source) {
                let mut path = vec![source, id];
                while let Some(&to) = next.get(path.last().unwrap()) {
                    path.push(to);
                }
                return Err(Status::error("FUNCTION_OUTPUT_CYCLE", path.join(" → ")));
            }
            if !next.contains_key(source) {
                next.insert(source, id);
                queue.push_back(source);
            }
        }
    }
    Ok(())
}

fn ports(def: &FunctionDef) -> Vec<(&str, Unit)> {
    match def {
        FunctionDef::Composite(c) => c
            .inputs
            .iter()
            .map(|p| (p.id.as_str(), p.domain.unit()))
            .collect(),
        FunctionDef::ScalarOp(op) => op.ports().collect(),
        FunctionDef::Table(g) => GridLayout::new(&g.axes)
            .active()
            .map(|a| (a.id.as_str(), Unit::Control))
            .collect(),
        FunctionDef::Curve(c) => vec![(&c.input_id, c.signature.unwrap().domain.unit())],
        _ => vec![],
    }
}

// Older curves may overshoot even if their keys are valid. Introducing
// a stricter port before an existing axis must never reject a legal sample.
fn verify_boundary(
    graph: &FunctionGraph,
    source: &Call,
    output: &str,
    unit: Unit,
) -> Result<(), Status> {
    if !matches!(unit, Unit::Seconds | Unit::Weight) {
        return Ok(());
    }
    let mut call = source;
    let mut port = output;
    for _ in 0..=MAX_CALL_DEPTH {
        match graph.functions.get(&call.function_id) {
            Some(FunctionDef::Composite(body)) => {
                let export = body
                    .outputs
                    .iter()
                    .find(|e| e.id == port)
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_OUTPUT", port))?;
                call = body
                    .calls
                    .iter()
                    .find(|c| c.id == export.call_id)
                    .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", &export.call_id))?;
                port = &export.output_id;
            }
            Some(FunctionDef::Curve(curve)) => {
                if curve.segments.iter().any(|s|matches!(&s.curve,MotionCurve::Bezier{control1,control2,..} if !unit.accepts(control1.value)||!unit.accepts(control2.value))){
                    return Err(Status::error("UNSAFE_FUNCTION_BOUNDARY",format!("{}.{}",source.id,output)));
                }
                return Ok(());
            }
            Some(FunctionDef::Table(t)) if t.scalar(output).is_some() => return Ok(()),
            Some(FunctionDef::ScalarOp(_)) => return Ok(()),
            Some(FunctionDef::Constant(c)) if unit.accepts(c.value) => return Ok(()),
            _ => {
                return Err(Status::error(
                    "UNSAFE_FUNCTION_BOUNDARY",
                    format!("{}.{}", source.id, output),
                ))
            }
        }
    }
    Err(Status::error("FUNCTION_DEPTH", &source.id))
}

fn unique_port(used: &mut HashSet<String>, key: &str) -> String {
    if used.insert(key.to_owned()) {
        return key.to_owned();
    }
    for i in 2.. {
        let id = format!("{key}-{i}");
        if used.insert(id.clone()) {
            return id;
        }
    }
    unreachable!()
}

fn plan(
    graph: &FunctionGraph,
    catalog: &FunctionCatalog,
    owner: &str,
    child: &str,
    replacement: &str,
    calls: &[String],
    scope: ExtractionScope,
) -> Result<Plan, Status> {
    let template = catalog
        .get(owner)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", owner))?;
    let parent = definition(graph, owner)?;
    let local: HashMap<_, _> = parent.calls.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut pending = calls.iter().map(String::as_str).collect::<Vec<_>>();
    if calls.is_empty()
        || replacement.trim().is_empty()
        || local.contains_key(replacement)
        || pending.iter().collect::<HashSet<_>>().len() != calls.len()
    {
        return Err(Status::error("INVALID_FUNCTION_SELECTION", replacement));
    }
    let mut selected = HashSet::new();
    let mut definitions = Vec::new();
    while let Some(id) = pending.pop() {
        if !selected.insert(id) {
            continue;
        }
        let call = local
            .get(id)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", id))?;
        if call.weights.is_some() {
            return Err(Status::error("IMPURE_FUNCTION_SELECTION", id));
        }
        definitions.push(call.function_id.as_str());
        if scope == ExtractionScope::Upstream {
            pending.extend(argument_sources(call));
        }
    }
    reject_cycle(parent, &local, &selected)?;
    let mut visited = HashSet::new();
    while let Some(id) = definitions.pop() {
        if !visited.insert(id) {
            continue;
        }
        match graph.functions.get(id) {
            Some(
                FunctionDef::Curve(Curve {
                    signature: Some(_), ..
                })
                | FunctionDef::ScalarOp(_)
                | FunctionDef::Constant(_),
            ) => {}
            Some(FunctionDef::Table(t))
                if t.outputs
                    .values()
                    .all(|c| matches!(c, Column::Scalar { .. })) => {}
            Some(FunctionDef::Composite(body))
                if catalog.contains_key(id) && body.calls.iter().all(|c| c.weights.is_none()) =>
            {
                definitions.extend(body.calls.iter().map(|c| c.function_id.as_str()));
            }
            _ => return Err(Status::error("IMPURE_FUNCTION_SELECTION", id)),
        }
    }

    let mut inner = Composite::default();
    let mut outer = Composite {
        inputs: parent.inputs.clone(),
        outputs: parent.outputs.clone(),
        calls: vec![],
    };
    let mut arguments = BTreeMap::new();
    let mut sources = HashMap::new();
    let mut used = HashSet::new();
    let parent_ports: HashMap<_, _> = parent.inputs.iter().map(|p| (p.id.as_str(), p)).collect();
    for edge in parent
        .calls
        .iter()
        .filter(|c| selected.contains(c.id.as_str()))
    {
        let mut moved = edge.clone();
        for (formal, unit) in ports(&graph.functions[&edge.function_id]) {
            let arg = edge
                .arguments
                .get(formal)
                .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", formal))?;
            let (source, label) = match arg {
                Argument::Input(input) => {
                    let p = parent_ports
                        .get(input.as_str())
                        .ok_or_else(|| Status::error("MISSING_FUNCTION_INPUT", input))?;
                    ((None, input.as_str()), p.name.clone())
                }
                Argument::Output { call_id, output_id } if !selected.contains(call_id.as_str()) => {
                    let external = local
                        .get(call_id.as_str())
                        .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", call_id))?;
                    verify_boundary(graph, external, output_id, unit)?;
                    let label = catalog
                        .get(&external.function_id)
                        .and_then(|t| t.output_names.get(output_id))
                        .unwrap_or(output_id)
                        .clone();
                    ((Some(call_id.as_str()), output_id.as_str()), label)
                }
                _ => continue,
            };
            let port = sources.entry(source).or_insert_with(|| {
                let id = unique_port(&mut used, source.1);
                inner.inputs.push(Input {
                    id: id.clone(),
                    name: label,
                    domain: Domain::Value { unit },
                });
                arguments.insert(id.clone(), arg.clone());
                id
            });
            moved
                .arguments
                .insert(formal.into(), Argument::Input(port.clone()));
        }
        inner.calls.push(moved);
    }

    let mut names = BTreeMap::new();
    let mut forwarded = HashMap::new();
    let mut used = HashSet::new();
    let mut public = parent
        .outputs
        .iter()
        .filter(|e| selected.contains(e.call_id.as_str()));
    let single = public.next().is_some() && public.next().is_none();
    let mut forward = |call: &str, port: &str, alias: Option<&str>| {
        forwarded
            .entry((call.to_owned(), port.to_owned()))
            .or_insert_with(|| {
                let id = unique_port(
                    &mut used,
                    if single && alias.is_some() {
                        "result"
                    } else {
                        alias.unwrap_or(port)
                    },
                );
                if let Some(label) = alias.and_then(|key| template.output_names.get(key)) {
                    names.insert(id.clone(), label.clone());
                } else if alias.is_none() {
                    names.insert(id.clone(), format!("{call} · {port}"));
                }
                inner.outputs.push(Export {
                    id: id.clone(),
                    call_id: call.into(),
                    output_id: port.into(),
                });
                id
            })
            .clone()
    };
    for export in &mut outer.outputs {
        if selected.contains(export.call_id.as_str()) {
            export.output_id = forward(&export.call_id, &export.output_id, Some(&export.id));
            export.call_id = replacement.into();
        }
    }
    let mut replacement_call = Some(Call {
        id: replacement.into(),
        function_id: child.into(),
        arguments,
        weights: None,
    });
    for edge in &parent.calls {
        if selected.contains(edge.id.as_str()) {
            outer.calls.extend(replacement_call.take());
            continue;
        }
        let mut edge = edge.clone();
        for arg in edge.arguments.values_mut() {
            if let Argument::Output { call_id, output_id } = arg {
                if selected.contains(call_id.as_str()) {
                    *output_id = forward(call_id, output_id, None);
                    *call_id = replacement.into();
                }
            }
        }
        outer.calls.push(edge);
    }
    if inner.outputs.is_empty() {
        return Err(Status::error("FUNCTION_SELECTION_UNUSED", owner));
    }
    Ok(Plan {
        inner,
        outer,
        names,
    })
}

pub(super) fn shapes(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    source: String,
    name: String,
    call: String,
    bindings: Vec<String>,
) -> Result<(), Status> {
    let bindings: HashSet<_> = bindings.iter().collect();
    let outputs: HashSet<_> = graph.instances[CHARACTER_INSTANCE]
        .applications
        .iter()
        .filter(|a| {
            bindings.contains(&a.id)
                && matches!(
                    a.target,
                    Target::MeshDomain { .. } | Target::ShapeDomain { .. }
                )
        })
        .map(|a| &a.output_id)
        .collect();
    let selected: HashSet<_> = definition(graph, CHARACTER_INSTANCE)?
        .outputs
        .iter()
        .filter(|e| outputs.contains(&e.id))
        .map(|e| e.call_id.clone())
        .collect();
    let root = definition(graph, CHARACTER_INSTANCE)?;
    let calls: Vec<_> = root
        .calls
        .iter()
        .filter(|c| {
            selected.contains(&c.id)
                && matches!(
                    graph.functions.get(&c.function_id),
                    Some(FunctionDef::Table(_))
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
        .filter(|e| selected.contains(&e.call_id))
        .cloned()
        .collect();
    let exported: HashSet<_> = root
        .outputs
        .iter()
        .filter(|e| selected.contains(&e.call_id))
        .map(|e| &e.id)
        .collect();
    let applications = graph.instances[CHARACTER_INSTANCE]
        .applications
        .iter()
        .filter(|a| exported.contains(&a.output_id))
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
    catalog.insert(
        source.clone(),
        FunctionTemplate {
            name,
            applications,
            output_names: Default::default(),
        },
    );
    let root = definition_mut(graph, CHARACTER_INSTANCE)?;
    root.calls.retain(|a| !selected.contains(&a.id));
    root.calls.push(Call {
        id: call.clone(),
        function_id: source,
        arguments,
        weights: None,
    });
    for e in root
        .outputs
        .iter_mut()
        .filter(|e| selected.contains(&e.call_id))
    {
        e.call_id = call.clone();
        e.output_id = e.id.clone();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source(id: &str) -> Argument {
        Argument::Output {
            call_id: id.into(),
            output_id: "value".into(),
        }
    }
    fn export(id: &str, call: &str) -> Export {
        Export {
            id: id.into(),
            call_id: call.into(),
            output_id: "value".into(),
        }
    }
    fn graph() -> (FunctionGraph, FunctionCatalog) {
        let mut g = FunctionGraph::default();
        g.functions.insert(
            "number".into(),
            FunctionDef::ScalarOp(ScalarOp::Constant {
                unit: Unit::Control,
                value: 0.2,
            }),
        );
        g.functions.insert(
            "sum".into(),
            FunctionDef::ScalarOp(ScalarOp::Add {
                unit: Unit::Control,
            }),
        );
        let number = |id: &str| Call {
            id: id.into(),
            function_id: "number".into(),
            ..Default::default()
        };
        let add = |id: &str, a: &str, b: &str| Call {
            id: id.into(),
            function_id: "sum".into(),
            arguments: BTreeMap::from([("a".into(), source(a)), ("b".into(), source(b))]),
            weights: None,
        };
        g.functions.insert(
            "root".into(),
            FunctionDef::Composite(Composite {
                inputs: vec![],
                calls: vec![
                    number("A"),
                    number("X"),
                    add("B", "A", "X"),
                    add("C", "B", "B"),
                ],
                outputs: vec![export("one", "C"), export("two", "C"), export("other", "A")],
            }),
        );
        let template = FunctionTemplate {
            name: "Root".into(),
            output_names: BTreeMap::from([("two".into(), "Second".into())]),
            applications: vec![],
        };
        (g, FunctionCatalog::from([("root".into(), template)]))
    }

    #[test]
    fn selection_preserves_aliases_constants_and_distinct_occurrences() {
        for (ids, count) in [
            (vec!["C"], 1),
            (vec!["B"], 2),
            (vec!["A"], 0),
            (vec!["B", "C"], 2),
        ] {
            let (mut g, mut catalog) = graph();
            let public = catalog["root"].clone();
            pure(
                &mut g,
                &mut catalog,
                "root".into(),
                "child".into(),
                "Child".into(),
                "use".into(),
                ids.iter().map(|s| s.to_string()).collect(),
                ExtractionScope::Selected,
            )
            .unwrap();
            let child = definition(&g, "child").unwrap();
            assert_eq!(child.inputs.len(), count);
            assert_eq!(child.outputs.len(), 1);
            assert_eq!(catalog["root"], public);
            let p = FunctionProgram::compile(std::sync::Arc::new(g)).unwrap();
            let samples = p.sample("root", &Arguments::new()).unwrap();
            assert_eq!(samples["one"], samples["two"]);
            assert_eq!(samples["one"].scalar(), Some(0.8));
            assert_eq!(samples["other"].scalar(), Some(0.2));
        }
    }
    #[test]
    fn selection_reports_a_real_path_before_contraction() {
        let (mut g, mut catalog) = graph();
        let before = g.clone();
        let err = pure(
            &mut g,
            &mut catalog,
            "root".into(),
            "child".into(),
            "Child".into(),
            "use".into(),
            vec!["C".into(), "A".into()],
            ExtractionScope::Selected,
        )
        .unwrap_err();
        assert_eq!(err.code, "FUNCTION_OUTPUT_CYCLE");
        assert_eq!(err.message, "A → B → C");
        assert_eq!(g, before);
    }
    #[test]
    fn presets_select_application_ids_and_share_a_single_export() {
        let (mut g, mut catalog) = graph();
        for id in ["left", "right"] {
            catalog
                .get_mut("root")
                .unwrap()
                .applications
                .push(Application {
                    id: id.into(),
                    output_id: "one".into(),
                    target: Target::parameter(
                        id.into(),
                        crate::document::ExpressionBlend::Overwrite,
                    ),
                    weight: None,
                });
        }
        calls::create_composite(&mut g, &mut catalog, "outer".into(), "Outer".into(), vec![])
            .unwrap();
        definition_mut(&mut g, "outer").unwrap().calls.push(Call {
            id: "use".into(),
            function_id: "root".into(),
            ..Default::default()
        });
        let mut apply = |ids: Vec<&str>| {
            apply_preset(
                &mut g,
                &mut catalog,
                "outer",
                "use",
                None,
                Some(ids.into_iter().map(str::to_string).collect()),
            )
        };
        assert_eq!(
            apply(vec!["one"]).unwrap_err().code,
            "MISSING_FUNCTION_PRESET"
        );
        apply(vec!["right", "left"]).unwrap();
        apply(vec!["left"]).unwrap();
        assert_eq!(definition(&g, "outer").unwrap().outputs.len(), 1);
        let apps = &catalog["outer"].applications;
        assert_eq!(
            apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(),
            ["use/right", "use/left"]
        );
        assert_eq!(apps[0].output_id, apps[1].output_id);
    }
}
