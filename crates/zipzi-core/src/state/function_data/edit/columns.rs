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
        let readers = program.output_readers();
        for edit in &edits {
            let application = match edit {
                IsolateColumn { application }
                | RejoinColumn { application }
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
            let Some(key) = app.target.mesh_absolute() else {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", application));
            };
            let mesh = key
                .object()
                .ok_or_else(|| Status::error("MISSING_MESH", application))?;
            self.authoring_unlocked(mesh)?;
            let (path, definition, port) =
                program.output_source(&instance.function_id, &app.output_id)?;
            let Some(FunctionDef::Table(table)) = program.definition(definition) else {
                return Err(Status::error("MISSING_FUNCTION", definition));
            };
            let binding = doc
                .mesh_shape_for_target(mesh)
                .filter(|s| s.call.function_id == definition);
            if let Some(group) = binding {
                self.authoring_unlocked(&group.application.id)?;
                groups.insert(group.application.id.clone());
            }
            let mut owner = instance.function_id.as_str();
            for step in &path {
                let Some(FunctionDef::Composite(body)) = program.definition(owner) else {
                    unreachable!()
                };
                let call = body.calls.iter().find(|c| c.id == *step).unwrap();
                if owner == instance.function_id {
                    for input in call.arguments.values().filter_map(Argument::input) {
                        self.authoring_unlocked(input)?;
                    }
                }
                owner = &call.function_id;
            }
            if matches!(edit, DisconnectColumn { .. } | RejoinColumn { .. }) {
                terminal.insert(application.clone());
                if matches!(edit, RejoinColumn { .. }) {
                    let group = doc
                        .mesh_shape_for_target(mesh)
                        .ok_or_else(|| Status::error("MISSING_BINDING", mesh))?;
                    let binding = &group.application.id;
                    self.authoring_unlocked(binding)?;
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
            } else if !detached.contains(application) {
                if !readers.private_to(definition, port, CHARACTER_INSTANCE, application) {
                    return Err(Status::error("SHARED_FUNCTION_SOURCE", application));
                }
                if matches!(edit, EditColumnLayout { .. })
                    && (binding.is_some()
                        || table.outputs.len() != 1
                        || readers.consumers(definition, None).len() != 1)
                {
                    return Err(Status::error("FUNCTION_SOURCE_REQUIRED", application));
                }
            }
            if let SetColumnScalar { samples, value, .. } = edit {
                if writes
                    .insert((application, samples), *value)
                    .is_some_and(|old| old != *value)
                {
                    return Err(Status::error("CONFLICTING_FUNCTION_EDIT", application));
                }
            }
            let order =
                doc.mesh(mesh).unwrap().draw_order.unwrap_or_else(|| {
                    doc.mesh_order().iter().position(|m| m == mesh).unwrap() as f32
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
        self.edit_graph(&groups, |graph, _| {
            let mut edits = edits.into_iter().peekable();
            while let Some(edit) = edits.next() {
                control.check()?;
                match edit {
                    IsolateColumn { application } => {
                        let source = isolate_column(graph, CHARACTER_INSTANCE, &application)?;
                        sources.insert(application, source);
                    }
                    RejoinColumn { application } => {
                        rejoin(graph, &joins[&application], &sources[&application])?;
                    }
                    DisconnectColumn { application } => {
                        let (apps, exports) = character_links(graph)?;
                        let index = apps.iter().position(|a| a.id == application).unwrap();
                        let removed = apps.remove(index);
                        if !apps.iter().any(|a| a.output_id == removed.output_id) {
                            let slot = exports
                                .iter()
                                .position(|e| e.id == removed.output_id)
                                .unwrap();
                            let call = exports.remove(slot).call_id;
                            let mut writes = BatchWrites::default();
                            writes.release_control_source(&call);
                            writes.finish(graph)?;
                        }
                    }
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
                        *t = edit_table(
                            t,
                            operation,
                            orders[&application],
                            ConversionLimits::default(),
                            control,
                        )?;
                    }
                    _ => unreachable!(),
                }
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
        let Target::MeshDomain { mesh_id } = &domain.target else {
            return Err(invalid());
        };
        if app.target.mesh_absolute().and_then(PropertyKey::object) != Some(mesh_id.as_str()) {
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
        if from.arguments != to.arguments
            || from.weights != to.weights
            || from.function_id == to.function_id
        {
            return None;
        }
        let FunctionDef::Table(table) = definition(&from.function_id)? else {
            return None;
        };
        let FunctionDef::Table(group) = definition(&to.function_id)? else {
            return None;
        };
        (group.axes == table.axes && group.sampling == table.sampling)
            .then_some((table, to.function_id.as_str()))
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
