//! Confirmation is scoped to one physical source. Re-resolve the reader set
//! inside the draft so a stale list can never silently affect another target.
use super::*;
use crate::document::GridOperation;
use crate::state::ConversionLimits;

impl DocumentState {
    pub fn mesh_table_readers(
        &self,
        binding: &str,
        port: Option<&str>,
    ) -> Result<Vec<Application>, Status> {
        let group = self
            .mesh_shape(binding)
            .ok_or_else(|| Status::error("MISSING_BINDING", binding))?;
        let def = &group.call.function_id;
        let program = self.function_snapshot()?;
        let uses = program.output_readers().consumers(def, port);
        let apps = &program.instances()[CHARACTER_INSTANCE].applications;
        let by_id = apps
            .iter()
            .map(|a| (a.id.as_str(), a))
            .collect::<HashMap<_, _>>();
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
            result.push(by_id[application].clone());
        }
        result.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(result)
    }
}

impl DocumentBuilder {
    pub(super) fn edit_shared_table(
        &mut self,
        edit: FunctionEdit,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        use FunctionEdit::*;
        control.check()?;
        let doc = self.preview()?;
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
        let readers = doc.mesh_table_readers(binding, port)?;
        let expected = expected.iter().collect::<BTreeSet<_>>();
        if readers.is_empty()
            || readers.len() != expected.len()
            || readers.iter().any(|a| !expected.contains(&a.id))
        {
            return Err(Status::error("SHARED_FUNCTION_SOURCE", binding));
        }
        let group = doc.mesh_shape(binding).unwrap();
        let mut groups = BTreeSet::new();
        for id in doc.binding_order() {
            let other = doc.mesh_shape(id).unwrap();
            if other.call.function_id != group.call.function_id {
                continue;
            }
            groups.insert(id.clone());
            self.authoring_unlocked(id)?;
            for input in other.call.arguments.values().filter_map(Argument::input) {
                self.authoring_unlocked(input)?;
            }
        }
        for app in &readers {
            match &app.target {
                Target::MeshDomain { mesh_id } => self.authoring_unlocked(mesh_id)?,
                Target::Property { key, .. } => {
                    self.authoring_unlocked(key.object().unwrap_or(doc.id()))?;
                }
                _ => return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &app.id)),
            }
        }
        let Target::MeshDomain { mesh_id } = &group.application.target else {
            unreachable!()
        };
        self.authoring_unlocked(mesh_id)?;
        let order =
            doc.mesh(mesh_id).unwrap().draw_order.unwrap_or_else(|| {
                doc.mesh_order().iter().position(|m| m == mesh_id).unwrap() as f32
            });
        let def = group.call.function_id.clone();
        self.edit_graph(&groups, move |graph, _| {
            let Some(FunctionDef::Table(table)) = graph.functions.get_mut(&def) else {
                return Err(Status::error("MISSING_FUNCTION", &def));
            };
            match edit {
                SetSharedScalar {
                    output,
                    samples,
                    value,
                    ..
                } => set_table_scalar(table, &output, &samples, value)?,
                EditSharedLayout { operation, .. } => {
                    if !matches!(
                        operation,
                        GridOperation::InsertSample { .. }
                            | GridOperation::InsertSamples { .. }
                            | GridOperation::ReorderAxes { .. }
                            | GridOperation::MoveSample { .. }
                            | GridOperation::DeleteSample { .. }
                    ) {
                        return Err(Status::error("FUNCTION_SOURCE_REQUIRED", &def));
                    }
                    *table = edit_table(
                        table,
                        operation,
                        order,
                        ConversionLimits::default(),
                        control,
                    )?;
                }
                _ => unreachable!(),
            }
            control.check()
        })
    }
}
