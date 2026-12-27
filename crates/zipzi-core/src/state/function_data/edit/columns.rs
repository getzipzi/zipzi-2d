//! Application-scoped edits. Group changes are admitted only from this path,
//! after both the ownership and the target's editor locks have been checked.
use super::*;
use crate::state::ConversionLimits;

impl DocumentBuilder {
    pub(super) fn edit_columns(
        &mut self,
        edits: Vec<FunctionEdit>,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        use FunctionEdit::*;
        if edits.is_empty() {
            return Ok(());
        }
        let doc = self.preview()?;
        let program = doc.function_snapshot()?;
        let instance = &program.instances()[CHARACTER_INSTANCE];
        let mut groups = BTreeSet::new();
        let mut sources = HashMap::new();
        let mut writes = BTreeMap::new();
        let mut orders = HashMap::new();
        let mut detached = HashSet::new();
        let mut terminal = HashSet::new();
        let mut joins = HashMap::new();
        let mut new_groups = BTreeMap::new();
        let readers = program.output_readers();
        for edit in &edits {
            let application = match edit {
                IsolateColumn { application }
                | RejoinColumn { application, .. }
                | DisconnectColumn { application }
                | EditColumnLayout { application, .. }
                | SetColumnScalar { application, .. } => application,
                _ => unreachable!(),
            };
            if terminal.contains(application) {
                return Err(Status::error("CONFLICTING_FUNCTION_EDIT", application));
            }
            let app = instance
                .applications
                .iter()
                .find(|a| a.id == *application)
                .ok_or_else(|| Status::error("MISSING_APPLICATION", application))?;
            let Some(key) = app.target.table_property() else {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", application));
            };
            let object = key
                .object()
                .ok_or_else(|| Status::error("INCOMPATIBLE_FUNCTION_TARGET", application))?;
            self.authoring_unlocked(object)?;
            let (path, definition, port) =
                program.output_source(&instance.function_id, &app.output_id)?;
            let Some(FunctionDef::Table(table)) = program.definition(definition) else {
                return Err(Status::error("MISSING_FUNCTION", definition));
            };
            let binding = doc
                .property_group(key)
                .filter(|s| s.call.function_id == definition);
            if key.shape_field().is_some() && binding.is_none() {
                return Err(Status::error("FUNCTION_SOURCE_REQUIRED", application));
            }
            if let Some(group) = binding {
                self.authoring_unlocked(&group.application.id)?;
                groups.insert(group.application.id.clone());
            }
            // Only arguments on the outer call refer to authoring parameters.
            let (call, _) = program.output_call(&instance.function_id, &app.output_id)?;
            for input in call.arguments.values().filter_map(Argument::input) {
                self.authoring_unlocked(input)?;
            }
            if matches!(edit, DisconnectColumn { .. } | RejoinColumn { .. }) {
                terminal.insert(application.clone());
                if let RejoinColumn {
                    binding: destination,
                    ..
                } = edit
                {
                    let group = match destination {
                        Some(id) => doc.property_table(id),
                        None if key.shape_field().is_none() => doc.mesh_shape_for_target(object),
                        None => {
                            let choices = || {
                                doc.scene_binding_ids(object)
                                    .iter()
                                    .filter_map(|id| doc.property_table(id))
                                    .filter(|g| Some(*g) != binding)
                            };
                            choices()
                                .find(|g| {
                                    matches!(
                                        g.application.target,
                                        Target::ShapeDomain { enable: true, .. }
                                    )
                                })
                                .or_else(|| {
                                    let mut iter = choices();
                                    let first = iter.next()?;
                                    iter.next().is_none().then_some(first)
                                })
                        }
                    }
                    .ok_or_else(|| Status::error("MISSING_BINDING", object))?;
                    let binding = &group.application.id;
                    self.authoring_unlocked(binding)?;
                    for parameter in group.call.arguments.values().filter_map(Argument::input) {
                        self.authoring_unlocked(parameter)?;
                    }
                    let domain = instance
                        .applications
                        .iter()
                        .find(|a| a.id == *binding)
                        .unwrap();
                    let join =
                        program.column_join(&readers, app, domain, (&path, definition, port))?;
                    joins.insert(application.clone(), join);
                    groups.insert(binding.clone());
                }
            } else if matches!(edit, IsolateColumn { .. }) {
                if binding.is_none() || !detached.insert(application.clone()) {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", application));
                }
                if let Target::ShapeDomain { target, .. } = &binding.unwrap().application.target {
                    let group = id();
                    groups.insert(group.clone());
                    new_groups.insert(application.clone(), (group, target.clone()));
                }
            } else if !detached.contains(application) {
                if !readers.private_to(definition, port, CHARACTER_INSTANCE, application) {
                    return Err(Status::error("SHARED_FUNCTION_SOURCE", application));
                }
                if let EditColumnLayout { .. } = edit {
                    let private = match binding {
                        None => readers.consumers(definition, None).len() == 1,
                        Some(group) => {
                            matches!(
                                group.application.target,
                                Target::ShapeDomain { enable: false, .. }
                            ) && group.ports.0.len() == 1
                                && readers.consumers(definition, None).len() == 2
                                && readers.private_to(
                                    definition,
                                    SampleTable::DOMAIN,
                                    CHARACTER_INSTANCE,
                                    &group.application.id,
                                )
                        }
                    };
                    if !private || table.outputs.len() != 1 {
                        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", application));
                    }
                }
            }
            if let EditColumnLayout {
                operation: crate::document::GridOperation::AddAxis { axis },
                ..
            } = edit
            {
                self.authoring_unlocked(&axis.parameter_id)?;
            }
            if let SetColumnScalar { samples, value, .. } = edit {
                if writes
                    .insert((application, samples), *value)
                    .is_some_and(|old| old != *value)
                {
                    return Err(Status::error("CONFLICTING_FUNCTION_EDIT", application));
                }
            }
            let order = doc.mesh(object).map_or(0., |mesh| {
                mesh.draw_order.unwrap_or_else(|| {
                    doc.mesh_order().iter().position(|m| m == object).unwrap() as f32
                })
            });
            orders.insert(application.clone(), order);
            sources.insert(
                application.clone(),
                IndependentColumn {
                    definition: definition.into(),
                    port: port.into(),
                    call: path.last().unwrap().clone(),
                },
            );
        }
        let changes_membership = !new_groups.is_empty() || !terminal.is_empty();
        self.edit_graph(&groups, |graph, _| {
            let mut edits = edits.into_iter().peekable();
            while let Some(edit) = edits.next() {
                control.check()?;
                match edit {
                    IsolateColumn { application } => {
                        let source = isolate_column(graph, CHARACTER_INSTANCE, &application)?;
                        if let Some((binding, target)) = new_groups.get(&application) {
                            link_shape_domain(graph, &application, binding, target.clone())?;
                        }
                        sources.insert(application, source);
                    }
                    RejoinColumn { application, .. } => {
                        rejoin(graph, &joins[&application], &sources[&application])?;
                    }
                    DisconnectColumn { application } => unlink_application(graph, &application)?,
                    SetColumnScalar {
                        application,
                        samples,
                        value,
                    } => {
                        let source = &sources[&application];
                        let Some(FunctionDef::Table(t)) =
                            graph.functions.get_mut(&source.definition)
                        else {
                            unreachable!()
                        };
                        set_table_scalar(t, &source.port, &samples, value)?;
                    }
                    EditColumnLayout {
                        application,
                        operation,
                    } => {
                        let source = &sources[&application];
                        let Some(FunctionDef::Table(t)) =
                            graph.functions.get_mut(&source.definition)
                        else {
                            unreachable!()
                        };
                        let operation = match operation {
                            crate::document::GridOperation::InsertSample { axis_id, id, value } => {
                                collect_insertions(axis_id, id, value, &mut edits, |e| match e {
                                    EditColumnLayout {
                                        application: key,
                                        operation,
                                    } if *key == application => Some(operation),
                                    _ => None,
                                })
                            }
                            other => other,
                        };
                        let signature = AxisChange::from_operation(&operation);
                        *t = edit_table(
                            t,
                            operation,
                            orders[&application],
                            ConversionLimits::default(),
                            control,
                        )?;
                        if let Some(change) = signature {
                            change.apply(graph, &source.definition)?;
                        }
                    }
                    _ => unreachable!(),
                }
            }
            if changes_membership {
                release_empty_groups(graph, &groups)?;
            }
            for (application, _) in new_groups {
                // Fresh authoring identities are allocated only after all operations
                // addressed with the source IDs in this batch have been applied.
                let source = &sources[&application];
                let app = instance
                    .applications
                    .iter()
                    .find(|a| a.id == application)
                    .unwrap();
                let (_, def, _) = program.output_source(&instance.function_id, &app.output_id)?;
                let Some(FunctionDef::Table(previous)) = program.definition(def) else {
                    unreachable!()
                };
                localize_group(graph, source, previous)?;
            }
            Ok(())
        })
    }
}

struct ColumnJoin {
    parent: String,
    dest: String,
}

impl FunctionProgram {
    /// Check ownership and layout against a single frozen graph. The builder
    /// also checks authoring locks and rechecks the layout after earlier edits.
    pub fn can_rejoin_column(
        &self,
        readers: &OutputReaders<'_>,
        app: &Application,
        domain: &Application,
    ) -> bool {
        let Ok((path, definition, port)) = self.output_source(CHARACTER_INSTANCE, &app.output_id)
        else {
            return false;
        };
        let Ok(join) = self.column_join(readers, app, domain, (&path, definition, port)) else {
            return false;
        };
        let Some(FunctionDef::Composite(body)) = self.definition(&join.parent) else {
            return false;
        };
        path.last().is_some_and(|source| {
            join.compatible(body, source, |id| self.definition(id))
                .is_some()
        })
    }

    fn column_join(
        &self,
        readers: &OutputReaders<'_>,
        app: &Application,
        domain: &Application,
        (path, definition, port): (&[String], &str, &str),
    ) -> Result<ColumnJoin, Status> {
        let invalid = || Status::error("FUNCTION_SOURCE_REQUIRED", &app.id);
        let target = match &domain.target {
            Target::MeshDomain { mesh_id } => mesh_id.as_str(),
            Target::ShapeDomain { target, .. } => target.as_str(),
            _ => return Err(invalid()),
        };
        if app.target.table_property().and_then(PropertyKey::object) != Some(target) {
            return Err(invalid());
        }
        let (mut target, group, _) = self.output_source(CHARACTER_INSTANCE, &domain.output_id)?;
        let dest = target.pop().ok_or_else(invalid)?;
        let (source, parent) = path.split_last().ok_or_else(invalid)?;
        if target != parent
            || dest == *source
            || !readers.private_to(definition, port, CHARACTER_INSTANCE, &app.id)
            || !readers.private_to(group, SampleTable::DOMAIN, CHARACTER_INSTANCE, &domain.id)
        {
            return Err(invalid());
        }
        Ok(ColumnJoin {
            parent: self.definition_at(CHARACTER_INSTANCE, parent)?.to_owned(),
            dest,
        })
    }
}

impl ColumnJoin {
    fn compatible<'a>(
        &self,
        body: &'a Composite,
        source: &str,
        definition: impl Fn(&str) -> Option<&'a FunctionDef>,
    ) -> Option<(&'a SampleTable, &'a str)> {
        let call = |id: &str| body.calls.iter().find(|c| c.id == id);
        let from = call(source)?;
        let to = call(&self.dest)?;
        let FunctionDef::Table(table) = definition(&from.function_id)? else {
            return None;
        };
        let FunctionDef::Table(group) = definition(&to.function_id)? else {
            return None;
        };
        compatible_layout(from, table, to, group).then_some((table, to.function_id.as_str()))
    }
}

fn compatible_layout(from: &Call, table: &SampleTable, to: &Call, group: &SampleTable) -> bool {
    // Independent groups own fresh child IDs. Corresponding axes must still
    // have the same argument, sampling order and coordinates.
    from.weights == to.weights
        && from.function_id != to.function_id
        && table.sampling == group.sampling
        && table.axes.len() == group.axes.len()
        && table.axes.iter().zip(group.axes.iter()).all(|(a, b)| {
            a.unassigned == b.unassigned
                && from.arguments.get(&a.id) == to.arguments.get(&b.id)
                && a.samples
                    .iter()
                    .map(|s| s.value)
                    .eq(b.samples.iter().map(|s| s.value))
        })
}

impl PropertyFunction {
    /// Compare two direct calls. Forwarded calls also require a path and
    /// reader check through FunctionProgram::can_rejoin_column.
    pub fn compatible_layout(&self, other: &Self) -> bool {
        compatible_layout(&self.call, &self.definition, &other.call, &other.definition)
    }
}

// Resolve both calls on the candidate so a layout change earlier in this
// batch cannot bypass the compatibility check.
fn rejoin(
    graph: &mut FunctionGraph,
    join: &ColumnJoin,
    source: &IndependentColumn,
) -> Result<(), Status> {
    let invalid = || Status::error("INCOMPATIBLE_COLUMN_LAYOUT", &source.definition);
    let body = definition(graph, &join.parent)?;
    let (table, dest_id) = join
        .compatible(body, &source.call, |id| graph.functions.get(id))
        .ok_or_else(invalid)?;
    let column = table.outputs.get(&source.port).ok_or_else(invalid)?.clone();
    let dest_id = dest_id.to_owned();
    let Some(FunctionDef::Table(group)) = graph.functions.get_mut(&dest_id) else {
        return Err(invalid());
    };
    // Never overwrite or alias a retained output, even if values agree today.
    let port = if group.outputs.contains_key(&source.port) {
        id()
    } else {
        source.port.clone()
    };
    group.outputs.insert(port.clone(), column);
    let body = definition_mut(graph, &join.parent)?;
    let e = body
        .outputs
        .iter_mut()
        .find(|e| e.call_id == source.call && e.output_id == source.port)
        .ok_or_else(invalid)?;
    e.call_id = join.dest.clone();
    e.output_id = port;
    let mut writes = BatchWrites::default();
    writes
        .released
        .entry(join.parent.clone())
        .or_default()
        .insert(source.call.clone());
    writes.finish(graph)
}

/// Add the domain edge along the same private route as the isolated column.
/// The old domain continues to gate the object, even if it loses every port.
fn link_shape_domain(
    graph: &mut FunctionGraph,
    application: &str,
    binding: &str,
    target: crate::SpaceParentId,
) -> Result<(), Status> {
    let invalid = || Status::error("MISSING_APPLICATION", application);
    let root = &graph.instances[CHARACTER_INSTANCE];
    let mut output = &root
        .applications
        .iter()
        .find(|a| a.id == application)
        .ok_or_else(invalid)?
        .output_id;
    let mut owner = &root.function_id;
    let mut route = vec![];
    loop {
        let c = definition(graph, owner)?;
        let e = c
            .outputs
            .iter()
            .find(|e| e.id == *output)
            .ok_or_else(invalid)?;
        let call = c
            .calls
            .iter()
            .find(|c| c.id == e.call_id)
            .ok_or_else(invalid)?;
        route.push((owner.clone(), call.id.clone()));
        if matches!(
            graph.functions.get(&call.function_id),
            Some(FunctionDef::Table(_))
        ) {
            break;
        }
        owner = &call.function_id;
        output = &e.output_id;
    }
    let mut forwarded = SampleTable::DOMAIN.to_string();
    for (owner, call_id) in route.into_iter().rev() {
        let edge = if owner == CHARACTER_INSTANCE {
            binding.to_owned()
        } else {
            id()
        };
        definition_mut(graph, &owner)?.outputs.push(Export {
            id: edge.clone(),
            call_id,
            output_id: forwarded,
        });
        forwarded = edge;
    }
    graph
        .instances
        .get_mut(CHARACTER_INSTANCE)
        .unwrap()
        .applications
        .push(Application {
            id: binding.into(),
            output_id: forwarded,
            weight: None,
            target: Target::ShapeDomain {
                target,
                enable: false,
            },
        });
    Ok(())
}

fn localize_group(
    graph: &mut FunctionGraph,
    source: &IndependentColumn,
    previous: &SampleTable,
) -> Result<(), Status> {
    let Some(FunctionDef::Table(table)) = graph.functions.get_mut(&source.definition) else {
        return Ok(());
    };
    let mut keys = HashMap::new();
    for a in Arc::make_mut(&mut table.axes) {
        let Some(old) = previous.axes.iter().find(|old| old.id == a.id) else {
            continue;
        };
        let key = id();
        keys.insert(std::mem::replace(&mut a.id, key.clone()), key);
        let original = old.samples.iter().map(|s| &s.id).collect::<HashSet<_>>();
        for s in &mut a.samples {
            if original.contains(&s.id) {
                s.id = id();
            }
        }
    }
    for body in graph.functions.values_mut() {
        if let FunctionDef::Composite(c) = body {
            for call in c
                .calls
                .iter_mut()
                .filter(|c| c.function_id == source.definition)
            {
                for (old, new) in &keys {
                    if let Some(arg) = call.arguments.remove(old) {
                        call.arguments.insert(new.clone(), arg);
                    }
                }
            }
        }
    }
    Ok(())
}

fn release_empty_groups(
    graph: &mut FunctionGraph,
    editable: &BTreeSet<String>,
) -> Result<(), Status> {
    let root = &graph.instances[CHARACTER_INSTANCE];
    let groups = property_groups(graph, root)?;
    let empty: Vec<_> = root
        .applications
        .iter()
        .filter(|a| {
            matches!(a.target, Target::ShapeDomain { enable: false, .. })
                && editable.contains(&a.id)
                && groups.get(&a.id).is_some_and(|g| g.ports.0.is_empty())
        })
        .map(|a| a.id.clone())
        .collect();
    for binding in empty {
        unlink_application(graph, &binding)?;
    }
    Ok(())
}

fn unlink_application(graph: &mut FunctionGraph, application: &str) -> Result<(), Status> {
    let (apps, exports) = character_links(graph)?;
    let invalid = || Status::error("MISSING_APPLICATION", application);
    let index = apps
        .iter()
        .position(|a| a.id == application)
        .ok_or_else(invalid)?;
    let removed = apps.remove(index);
    if !apps.iter().any(|a| a.output_id == removed.output_id) {
        let slot = exports
            .iter()
            .position(|e| e.id == removed.output_id)
            .ok_or_else(invalid)?;
        let call = exports.remove(slot).call_id;
        let mut writes = BatchWrites::default();
        writes.release_control_source(&call);
        writes.finish(graph)?;
    }
    Ok(())
}

/// Applying a new dimension also changes the call signature. All occurrences
/// must admit the same parameter through a unique chain of forwarded inputs.
pub(super) struct AxisChange {
    axis: String,
    input: Option<String>,
}
impl AxisChange {
    pub(super) fn from_operation(op: &crate::document::GridOperation) -> Option<Self> {
        use crate::document::GridOperation;
        match op {
            GridOperation::AddAxis { axis } if !axis.parameter_id.is_empty() => Some(Self {
                axis: axis.id.clone(),
                input: Some(axis.parameter_id.clone()),
            }),
            GridOperation::RemoveAxis { axis_id, .. } => Some(Self {
                axis: axis_id.clone(),
                input: None,
            }),
            _ => None,
        }
    }
    pub(super) fn apply(self, graph: &mut FunctionGraph, def: &str) -> Result<(), Status> {
        let invalid = || Status::error("FUNCTION_SOURCE_REQUIRED", def);
        let mut callers = HashMap::<_, Vec<_>>::new();
        for (owner, body) in &graph.functions {
            let FunctionDef::Composite(c) = body else {
                continue;
            };
            for call in &c.calls {
                callers
                    .entry(call.function_id.as_str())
                    .or_default()
                    .push((owner.as_str(), call));
            }
        }
        fn local(
            owner: &str,
            parameter: &str,
            callers: &HashMap<&str, Vec<(&str, &Call)>>,
            depth: usize,
        ) -> Option<Argument> {
            if owner == CHARACTER_INSTANCE {
                return Some(Argument::Input(parameter.into()));
            }
            if depth >= MAX_CALL_DEPTH {
                return None;
            }
            let mut port = None;
            for (parent, call) in callers.get(owner)? {
                let arg = local(parent, parameter, callers, depth + 1)?;
                let mut matches = call.arguments.iter().filter(|(_, v)| **v == arg);
                let (name, _) = matches.next()?;
                if matches.next().is_some() || port.replace(name).is_some_and(|p| p != name) {
                    return None;
                }
            }
            port.cloned().map(Argument::Input)
        }
        let mut edits = vec![];
        for (owner, call) in callers.get(def).ok_or_else(invalid)? {
            let arg = self
                .input
                .as_deref()
                .map(|p| local(owner, p, &callers, 0).ok_or_else(invalid))
                .transpose()?;
            edits.push((owner.to_string(), call.id.clone(), arg));
        }
        for (owner, id, arg) in edits {
            let call = definition_mut(graph, &owner)?
                .calls
                .iter_mut()
                .find(|c| c.id == id)
                .ok_or_else(invalid)?;
            if let Some(arg) = arg {
                call.arguments.insert(self.axis.clone(), arg);
            } else {
                call.arguments.remove(&self.axis);
            }
        }
        Ok(())
    }
}
