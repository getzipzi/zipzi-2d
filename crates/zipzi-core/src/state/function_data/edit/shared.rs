//! Confirmation is scoped to one physical source. Re-resolve the reader set
//! inside the draft so a stale list can never silently affect another target.
use super::*;
use crate::document::GridOperation;
use crate::state::ConversionLimits;

impl DocumentState {
    pub fn table_readers(
        &self,
        binding: &str,
        port: Option<&str>,
    ) -> Result<Vec<Application>, Status> {
        let group = self
            .property_table(binding)
            .ok_or_else(|| Status::error("MISSING_BINDING", binding))?;
        let program = self.function_snapshot()?;
        TableReaders::new(&program).resolve(&group.call.function_id, port)
    }
}

struct TableReaders<'a> {
    index: OutputReaders<'a>,
    apps: HashMap<&'a str, &'a Application>,
}

impl<'a> TableReaders<'a> {
    fn new(program: &'a FunctionProgram) -> Self {
        let apps = program.instances()[CHARACTER_INSTANCE]
            .applications
            .iter()
            .map(|a| (a.id.as_str(), a))
            .collect();
        Self {
            index: program.output_readers(),
            apps,
        }
    }

    fn resolve(&self, def: &str, port: Option<&str>) -> Result<Vec<Application>, Status> {
        let uses = self.index.consumers(def, port);
        let mut result = Vec::new();
        for reader in uses {
            let Reader::Application {
                instance: CHARACTER_INSTANCE,
                application,
            } = reader
            else {
                return Err(Status::error(
                    "FUNCTION_SOURCE_REQUIRED",
                    format!("{def}: {reader:?}"),
                ));
            };
            result.push(self.apps[application].clone());
        }
        result.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(result)
    }
}

#[derive(Default)]
struct SharedEdits {
    edits: Vec<FunctionEdit>,
    // None means two consumers of the same port have different base orders.
    orders: HashMap<String, Option<f32>>,
}

impl DocumentBuilder {
    pub(super) fn edit_shared_tables(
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
        let index = TableReaders::new(&program);
        let mut tables = BTreeMap::<_, SharedEdits>::new();
        let mut groups = BTreeSet::new();
        let mut writes = BTreeMap::new();
        // These operations cannot rewire readers. Resolve all aliases against
        // the same snapshot, then apply the batch to each physical table once.
        for edit in edits {
            control.check()?;
            let (binding, port, expected) = match &edit {
                SetSharedScalar {
                    binding,
                    output,
                    applications,
                    ..
                } => (binding, Some(output.as_str()), applications),
                EditSharedLayout {
                    binding,
                    applications,
                    ..
                } => (binding, None, applications),
                _ => unreachable!(),
            };
            let group = doc
                .property_table(binding)
                .ok_or_else(|| Status::error("MISSING_BINDING", binding))?;
            let def = &group.call.function_id;
            let readers = index.resolve(def, port)?;
            let count = expected.len();
            let expected = expected.iter().collect::<BTreeSet<_>>();
            if readers.is_empty()
                || count != expected.len()
                || readers.len() != expected.len()
                || readers.iter().any(|a| !expected.contains(&a.id))
            {
                return Err(Status::error("SHARED_FUNCTION_SOURCE", binding));
            }
            if let EditSharedLayout {
                operation: GridOperation::AddAxis { axis },
                ..
            } = &edit
            {
                self.authoring_unlocked(&axis.parameter_id)?;
            }
            let batch = tables.entry(def).or_default();
            self.authoring_unlocked(binding)?;
            match &group.application.target {
                Target::MeshDomain { mesh_id } => self.authoring_unlocked(mesh_id)?,
                Target::ShapeDomain { target, .. } => self.authoring_unlocked(target.as_str())?,
                _ => unreachable!(),
            }
            for app in &readers {
                match &app.target {
                    Target::MeshDomain { mesh_id } => self.authoring_unlocked(mesh_id)?,
                    Target::ShapeDomain { target, .. } => {
                        self.authoring_unlocked(target.as_str())?
                    }
                    Target::Property { key, .. } => {
                        self.authoring_unlocked(key.object().unwrap_or(doc.id()))?;
                    }
                    _ => return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &app.id)),
                }
                if let Some(PropertyKey::MeshOrder { mesh }) = app.target.mesh_absolute() {
                    let (_, output) = program.output_leaf(CHARACTER_INSTANCE, &app.output_id)?;
                    let order = doc.mesh(mesh).unwrap().draw_order.unwrap_or_else(|| {
                        doc.mesh_order().iter().position(|m| m == mesh).unwrap() as f32
                    });
                    let base = batch.orders.entry(output.into()).or_insert(Some(order));
                    if *base != Some(order) {
                        *base = None;
                    }
                }
            }
            if let SetSharedScalar {
                output,
                samples,
                value,
                ..
            } = &edit
            {
                let key = (def, output.clone(), samples.clone());
                if writes.insert(key, *value).is_some_and(|v| v != *value) {
                    return Err(Status::error("CONFLICTING_FUNCTION_EDIT", binding));
                }
            }
            batch.edits.push(edit);
        }
        for id in doc.binding_order().iter().chain(doc.scene_binding_order()) {
            let Some(other) = doc.property_table(id) else {
                continue;
            };
            if !tables.contains_key(&other.call.function_id) {
                continue;
            }
            groups.insert(id.clone());
            self.authoring_unlocked(id)?;
            for input in other.call.arguments.values().filter_map(Argument::input) {
                self.authoring_unlocked(input)?;
            }
        }
        self.edit_graph(&groups, move |graph, _| {
            for (def, batch) in tables {
                let mut edits = batch.edits.into_iter().peekable();
                while let Some(edit) = edits.next() {
                    control.check()?;
                    let Some(FunctionDef::Table(table)) = graph.functions.get_mut(def) else {
                        return Err(Status::error("MISSING_FUNCTION", def));
                    };
                    let operation = match edit {
                        SetSharedScalar {
                            output,
                            samples,
                            value,
                            ..
                        } => {
                            set_table_scalar(table, &output, &samples, value)?;
                            continue;
                        }
                        EditSharedLayout { operation, .. } => operation,
                        _ => unreachable!(),
                    };
                    let operation = match operation {
                        GridOperation::InsertSample { axis_id, id, value } => {
                            collect_insertions(axis_id, id, value, &mut edits, |e| match e {
                                EditSharedLayout { operation, .. } => Some(operation),
                                _ => None,
                            })
                        }
                        GridOperation::AddAxis { .. }
                        | GridOperation::RemoveAxis { .. }
                        | GridOperation::InsertSamples { .. }
                        | GridOperation::ReorderAxes { .. }
                        | GridOperation::MoveSample { .. }
                        | GridOperation::DeleteSample { .. } => operation,
                        _ => return Err(Status::error("FUNCTION_SOURCE_REQUIRED", def)),
                    };
                    let signature = AxisChange::from_operation(&operation);
                    *table = edit_table_with_orders(
                        table,
                        operation,
                        |port| batch.orders.get(port).copied().flatten(),
                        ConversionLimits::default(),
                        control,
                    )?;
                    if let Some(change) = signature {
                        change.apply(graph, def)?;
                    }
                }
            }
            control.check()
        })
    }
}
