//! Extract a closed upstream slice. Boundary inputs keep the parent's exact
//! domains. A shared intermediate remains a single call and becomes an export.
use super::*;

pub(super) fn pure(
    graph: &mut FunctionGraph,
    catalog: &mut FunctionCatalog,
    owner: String,
    child: String,
    name: String,
    replacement: String,
    calls: Vec<String>,
) -> Result<(), Status> {
    let template = catalog
        .get(&owner)
        .ok_or_else(|| Status::error("MISSING_FUNCTION_TEMPLATE", &owner))?;
    let parent = definition(graph, &owner)?;
    let local: HashMap<_, _> = parent.calls.iter().map(|c| (c.id.as_str(), c)).collect();
    if calls.is_empty() || replacement.trim().is_empty() || local.contains_key(replacement.as_str())
    {
        return Err(Status::error("INVALID_FUNCTION_SELECTION", &replacement));
    }
    let mut pending = calls.iter().map(String::as_str).collect::<Vec<_>>();
    let mut selected = HashSet::new();
    let mut inputs = HashSet::new();
    let mut definitions = vec![];
    while let Some(key) = pending.pop() {
        if !selected.insert(key) {
            continue;
        }
        let call = local
            .get(key)
            .ok_or_else(|| Status::error("MISSING_FUNCTION_CALL", key))?;
        definitions.push(call.function_id.as_str());
        pending.extend(argument_sources(call));
        inputs.extend(call.arguments.values().filter_map(Argument::input));
    }
    // Traverse each nested definition once, even in a heavily shared graph.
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
                | FunctionDef::ScalarGrid(_)
                | FunctionDef::Constant(_),
            ) => {}
            Some(FunctionDef::Composite(body)) if catalog.contains_key(id) => {
                definitions.extend(body.calls.iter().map(|c| c.function_id.as_str()));
            }
            _ => return Err(Status::error("IMPURE_FUNCTION_SELECTION", id)),
        }
    }
    let mut inner = Composite {
        inputs: parent
            .inputs
            .iter()
            .filter(|i| inputs.contains(i.id.as_str()))
            .cloned()
            .collect(),
        ..Default::default()
    };
    let mut outer = Composite {
        inputs: parent.inputs.clone(),
        outputs: parent.outputs.clone(),
        calls: Vec::new(),
    };
    let mut ports = HashMap::new();
    let mut names = BTreeMap::new();
    for export in &mut outer.outputs {
        if selected.contains(export.call_id.as_str()) {
            ports.insert(
                (export.call_id.clone(), export.output_id.clone()),
                export.id.clone(),
            );
            if let Some(label) = template.output_names.get(&export.id) {
                names.insert(export.id.clone(), label.clone());
            }
            inner.outputs.push(export.clone());
            export.call_id.clone_from(&replacement);
            export.output_id.clone_from(&export.id);
        }
    }
    for mut call in parent.calls.iter().cloned() {
        if selected.contains(call.id.as_str()) {
            if inner.calls.is_empty() {
                outer.calls.push(Call {
                    id: replacement.clone(),
                    function_id: child.clone(),
                    arguments: inner
                        .inputs
                        .iter()
                        .map(|i| (i.id.clone(), Argument::Input(i.id.clone())))
                        .collect(),
                    weights: None,
                });
            }
            inner.calls.push(call);
            continue;
        }
        for arg in call.arguments.values_mut() {
            let Argument::Output { call_id, output_id } = arg else {
                continue;
            };
            if !selected.contains(call_id.as_str()) {
                continue;
            }
            let port = ports
                .entry((call_id.clone(), output_id.clone()))
                .or_insert_with(|| {
                    let port = id();
                    names.insert(port.clone(), format!("{call_id} · {output_id}"));
                    inner.outputs.push(Export {
                        id: port.clone(),
                        call_id: call_id.clone(),
                        output_id: output_id.clone(),
                    });
                    port
                });
            call_id.clone_from(&replacement);
            output_id.clone_from(port);
        }
        outer.calls.push(call);
    }
    if inner.outputs.is_empty() || inner.inputs.is_empty() {
        return Err(Status::error("INVALID_FUNCTION_SELECTION", &owner));
    }
    insert(graph, child.clone(), FunctionDef::Composite(inner))?;
    catalog.insert(
        child,
        FunctionTemplate {
            name,
            output_names: names,
            applications: vec![],
        },
    );
    *definition_mut(graph, &owner)? = outer;
    Ok(())
}
