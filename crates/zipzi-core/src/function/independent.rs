//! Isolate one table output at a selected application. Resolve every forwarding
//! edge before modifying the draft. IDs in the new definition remain local.
use super::*;
use uuid::Uuid;

#[derive(Debug)]
pub struct IndependentColumn {
    pub definition: String,
    pub call: String,
    pub port: String,
}

/// Copy the shared suffix of the selected call path before rewiring exports.
/// Keep local call IDs so unrelated ports and argument references stay intact.
pub fn isolate_column(
    graph: &mut FunctionGraph,
    instance: &str,
    application: &str,
) -> Result<IndependentColumn, Status> {
    let root = graph
        .instances
        .get(instance)
        .ok_or_else(|| Status::error("MISSING_INSTANCE", instance))?;
    let index = root
        .applications
        .iter()
        .position(|a| a.id == application)
        .ok_or_else(|| Status::error("MISSING_APPLICATION", application))?;
    let app = &root.applications[index];
    let mut export_id = &app.output_id;
    let mut owner = &root.function_id;
    let missing = || Status::error("MISSING_FUNCTION_OUTPUT", application);
    let mut path = Vec::new();
    let (producer, port, table) = loop {
        if path.len() >= MAX_CALL_DEPTH {
            return Err(Status::error("FUNCTION_DEPTH", application));
        }
        let Some(FunctionDef::Composite(c)) = graph.functions.get(owner) else {
            return Err(missing());
        };
        let export = c
            .outputs
            .iter()
            .find(|e| e.id == *export_id)
            .ok_or_else(missing)?;
        let call = c
            .calls
            .iter()
            .find(|call| call.id == export.call_id)
            .ok_or_else(missing)?;
        path.push((owner, call, export));
        match graph.functions.get(&call.function_id) {
            Some(FunctionDef::Table(table)) => break (call, &export.output_id, table),
            Some(FunctionDef::Composite(_)) => {
                owner = &call.function_id;
                export_id = &export.output_id;
            }
            _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_OUTPUT", application)),
        }
    };
    let column = table.outputs.get(port).ok_or_else(missing)?;
    let mut uses = HashMap::<&str, usize>::new();
    for def in graph.functions.values() {
        if let FunctionDef::Composite(c) = def {
            for call in &c.calls {
                *uses.entry(&call.function_id).or_default() += 1;
            }
        }
    }
    for i in graph.instances.values() {
        *uses.entry(&i.function_id).or_default() += 1;
    }
    let first_shared = path.iter().position(|(id, _, _)| uses[id.as_str()] != 1);
    let mut exclusive = root
        .applications
        .iter()
        .filter(|a| a.output_id == app.output_id)
        .count()
        == 1;
    let mut route = vec![];
    for &(id, call, export) in &path {
        let FunctionDef::Composite(c) = &graph.functions[id] else {
            unreachable!()
        };
        let reads = |arg: &Argument| matches!(arg,Argument::Output {call_id,output_id} if call_id==&call.id && output_id==&export.output_id);
        let other =
            c.outputs.iter().any(|e| {
                e.id != export.id && e.call_id == call.id && e.output_id == export.output_id
            }) || c.calls.iter().flat_map(|c| c.arguments.values()).any(reads)
                || (id == &root.function_id
                    && root
                        .applications
                        .iter()
                        .filter_map(Application::weight)
                        .any(reads));
        route.push((id.clone(), export.clone(), exclusive));
        exclusive &= !other;
    }
    let uuid = || Uuid::new_v4().to_string();
    let call = uuid();
    // Scene groups own their private tables. Use the private namespace so
    // the library releases an isolated table with its last reader.
    let definition = if app
        .target
        .table_property()
        .is_some_and(|k| k.shape_field().is_some())
    {
        format!("scene/{call}")
    } else {
        uuid()
    };
    let port = port.clone();
    let original = producer.function_id.clone();
    let mut producer = producer.clone();
    producer.id = call.clone();
    producer.function_id = definition.clone();
    let new_table = SampleTable {
        axes: table.axes.clone(),
        sampling: table.sampling,
        outputs: BTreeMap::from([(port.clone(), column.clone())]),
    };
    let remove = first_shared.is_none()
        && exclusive
        && uses[original.as_str()] == 1
        && (table.outputs.len() > 1
            || matches!(
                app.target,
                Target::Property {
                    contribution: Contribution::Absolute,
                    ..
                }
            ));
    if graph.functions.contains_key(&definition) {
        return Err(Status::error("DUPLICATE_ID", definition));
    }
    if let Some(start) = first_shared {
        // Retarget the actual inbound call. A child used once by a shared
        // definition is shared as well, even with only one incoming edge.
        for i in start..route.len() {
            let copy = uuid();
            let composite = graph.functions[&route[i].0].clone();
            graph.functions.insert(copy.clone(), composite);
            if i == 0 {
                graph.instances.get_mut(instance).unwrap().function_id = copy.clone();
            } else {
                let (owner, e, _) = &route[i - 1];
                let Some(FunctionDef::Composite(c)) = graph.functions.get_mut(owner) else {
                    unreachable!()
                };
                c.calls
                    .iter_mut()
                    .find(|c| c.id == e.call_id)
                    .unwrap()
                    .function_id = copy.clone();
            }
            route[i].0 = copy;
        }
    }
    graph
        .functions
        .insert(definition.clone(), FunctionDef::Table(new_table));
    if remove {
        let Some(FunctionDef::Table(t)) = graph.functions.get_mut(&original) else {
            unreachable!()
        };
        t.outputs.remove(&port);
    }
    let mut forwarded = port.clone();
    let mut new_call = Some(producer);
    for (id, mut export, private) in route.into_iter().rev() {
        let Some(FunctionDef::Composite(c)) = graph.functions.get_mut(&id) else {
            unreachable!()
        };
        if let Some(next) = new_call.take() {
            export.call_id = next.id.clone();
            c.calls.push(next);
        }
        export.output_id = forwarded;
        if private {
            forwarded = export.id.clone();
            *c.outputs.iter_mut().find(|e| e.id == forwarded).unwrap() = export;
        } else {
            export.id = uuid();
            forwarded = export.id.clone();
            c.outputs.push(export);
        }
    }
    graph.instances.get_mut(instance).unwrap().applications[index].output_id = forwarded;
    Ok(IndependentColumn {
        definition,
        call,
        port,
    })
}
