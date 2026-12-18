//! A mesh grid is defined in its target's admitted vertex order. Publish the
//! layout and the sampled geometry in the same snapshot as a topology edit.
use super::shape_functions::{project_axes, split_axes};
use super::*;
use crate::document::MeshAppearanceChannel as Channel;
use crate::function::{
    Application, Call, Column, Export, GridLayout, MeshPorts, SampleTable, Sampling, Target, Unit,
    COMPONENTS, ORDER, POSITIONS,
};

#[derive(Debug, Clone, PartialEq)]
pub struct MeshFunction {
    pub call: Call,
    pub application: Application,
    pub definition: SampleTable,
    pub ports: MeshPorts,
}

impl MeshFunction {
    pub(crate) fn convert(
        mut self,
        mesh: &Mesh,
        plan: &crate::model_validation::conversion::grid_plan::GridEditPlan<BindingAxis>,
        base_order: f32,
        control: &ConversionControl,
    ) -> Result<(Self, Option<Mesh>), Status> {
        use crate::function::{resample_columns, validate_table};
        let was_active = GridLayout::new(&self.definition.axes)
            .active()
            .next()
            .is_some();
        let (axes, inputs) = split_axes(plan.axes.clone());
        let active = GridLayout::new(&axes).active().next().is_some();
        if !was_active && active {
            // The first assigned dimension starts at the target's base, and
            // only seeds fields that are still members of this group.
            for (field, port) in &self.ports.0 {
                let value = match field.as_str() {
                    POSITIONS => Column::Positions {
                        vertex_ids: Arc::new(mesh.vertex_ids.clone()),
                        values: Arc::new(vec![Arc::new(mesh.base_positions.clone())]),
                    },
                    ORDER => Column::OptionalOrder {
                        values: Arc::new(vec![mesh.draw_order]),
                    },
                    _ => {
                        let channel =
                            Channel::ALL[COMPONENTS.iter().position(|p| p == field).unwrap()];
                        Column::Scalar {
                            unit: Unit::Ratio,
                            values: Arc::new(vec![channel.get(mesh.appearance)]),
                        }
                    }
                };
                self.definition.outputs.insert(port.clone(), value);
            }
            if self.definition.outputs.len() != self.ports.0.len() {
                return Err(Status::error(
                    "FUNCTION_SOURCE_REQUIRED",
                    &self.call.function_id,
                ));
            }
        }
        if was_active || active {
            self.definition.outputs =
                resample_columns(&self.definition, plan, false, |_| Some(base_order), control)?;
        }
        let base = if was_active && !active {
            let mut next = mesh.clone();
            let cols = self.columns();
            if let Some(values) = cols.positions {
                next.base_positions = values[0].as_ref().clone();
            }
            if let Some(values) = cols.order {
                next.draw_order = values[0];
            }
            next.appearance = cols.appearance(0, mesh.appearance);
            for column in self.definition.outputs.values_mut() {
                match column {
                    Column::Positions { values, .. } => *values = Arc::default(),
                    Column::OptionalOrder { values } => *values = Arc::default(),
                    Column::Scalar { values, .. } => *values = Arc::default(),
                    Column::VertexOffsets { values } => *values = Arc::default(),
                }
            }
            Some(next)
        } else {
            None
        };
        self.definition.axes = Arc::new(axes);
        self.call.arguments = inputs
            .into_iter()
            .map(|(id, input)| (id, input.into()))
            .collect();
        validate_table(&self.call.function_id, &self.definition)?;
        Ok((self, base))
    }

    pub fn export(&self) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: SampleTable::DOMAIN.into(),
        }
    }
    pub fn columns(&self) -> crate::function::MeshColumns<'_> {
        self.ports.columns(&self.definition)
    }
}

impl FunctionPayload for MeshBinding {
    type Source = MeshFunction;
    type Layout = (Vec<VertexId>, Option<Arc<Self::Source>>);

    fn into_source(self, (vertex_ids, previous): Self::Layout) -> Self::Source {
        let (axes, inputs) = split_axes(self.axes);
        let prev = previous.as_deref();
        let mut ports = prev.map_or_else(MeshPorts::all, |old| old.ports.clone());
        let mut outputs = prev.map_or_else(BTreeMap::new, |f| f.definition.outputs.clone());
        let columns = self.columns;
        ports.0.retain(|field, port| {
            let column = match field.as_str() {
                POSITIONS => columns.positions.as_ref().map(|values| {
                    let ids = match outputs.get(port) {
                        Some(Column::Positions {
                            vertex_ids: ids, ..
                        }) if **ids == vertex_ids => ids.clone(),
                        _ => Arc::new(vertex_ids.clone()),
                    };
                    Column::Positions {
                        vertex_ids: ids,
                        values: values.clone(),
                    }
                }),
                ORDER => columns.order.as_ref().map(|values| Column::OptionalOrder {
                    values: values.clone(),
                }),
                _ => columns.components[COMPONENTS.iter().position(|p| p == field).unwrap()]
                    .as_ref()
                    .map(|values| Column::Scalar {
                        unit: Unit::Ratio,
                        values: values.clone(),
                    }),
            };
            if let Some(column) = column {
                outputs.insert(port.clone(), column);
                true
            } else {
                false
            }
        });
        let axes = prev
            .filter(|f| *f.definition.axes == axes)
            .map_or_else(|| Arc::new(axes), |f| f.definition.axes.clone());
        let definition = SampleTable {
            axes,
            outputs,
            sampling: Sampling::Ordinary,
        };
        let call = Call {
            weights: None,
            id: self.id.clone(),
            function_id: prev.map_or_else(
                || format!("mesh/{}", self.id),
                |f| f.call.function_id.clone(),
            ),
            arguments: inputs.into_iter().map(|(k, v)| (k, v.into())).collect(),
        };
        let application = Application {
            weight: None,
            id: self.id.clone(),
            output_id: self.id,
            target: Target::MeshDomain {
                mesh_id: self.mesh_id,
            },
        };
        MeshFunction {
            call,
            application,
            definition,
            ports,
        }
    }

    fn project(source: &Self::Source) -> Self {
        let Target::MeshDomain { mesh_id } = &source.application.target else {
            unreachable!()
        };
        let axes = project_axes(&source.definition.axes, &source.call);
        let at = |name: &str| source.definition.outputs.get(source.ports.0.get(name)?);
        let columns = MeshSamples {
            positions: match at(POSITIONS) {
                Some(Column::Positions { values, .. }) => Some(values.clone()),
                _ => None,
            },
            order: match at(ORDER) {
                Some(Column::OptionalOrder { values }) => Some(values.clone()),
                _ => None,
            },
            components: COMPONENTS.map(|field| match at(field) {
                Some(Column::Scalar { values, .. }) => Some(values.clone()),
                _ => None,
            }),
        };
        Self {
            id: source.application.id.clone(),
            mesh_id: mesh_id.clone(),
            axes,
            columns,
        }
    }
}

impl DocumentState {
    pub fn mesh_shape_for_target(&self, mesh: &str) -> Option<&MeshFunction> {
        self.mesh_shape(self.mesh_binding_id(mesh)?)
    }

    pub fn mesh_shape(&self, id: &str) -> Option<&MeshFunction> {
        self.content.bindings.get(id)?.source()
    }
}

impl DocumentBuilder {
    /// The source layout participates in equality even when a transfer
    /// produces identical numeric rows, e.g. replacing all the vertex IDs.
    pub(super) fn publish_mesh_functions(&mut self) -> Result<(), Status> {
        if let Some(meshes) = self.touched.get(&RecordDomain::Mesh) {
            let mut layouts = Vec::new();
            for mesh_id in meshes {
                let Some(old) = self.base.mesh(mesh_id) else {
                    continue;
                };
                let Some(mesh) = self.content.meshes.get(mesh_id) else {
                    continue;
                };
                if old.vertex_ids == mesh.vertex_ids {
                    continue;
                }
                let Some(id) = self.base.mesh_binding_id(mesh_id) else {
                    continue;
                };
                if self
                    .content
                    .bindings
                    .get(id)
                    .is_some_and(|b| b.source().is_some())
                {
                    layouts.push((id.to_owned(), mesh.vertex_ids.clone()));
                }
            }
            for (id, vertex_ids) in layouts {
                let record = self.content.bindings.get_mut(&id).unwrap();
                let FunctionRecord::Published { source, .. } = record else {
                    unreachable!()
                };
                let source = Arc::make_mut(source);
                if let Some(Column::Positions {
                    vertex_ids: ids, ..
                }) = source
                    .ports
                    .0
                    .get(POSITIONS)
                    .and_then(|p| source.definition.outputs.get_mut(p))
                {
                    *ids = Arc::new(vertex_ids);
                }
                self.touched
                    .entry(RecordDomain::Binding)
                    .or_default()
                    .insert(id);
            }
        }
        if let Some(ids) = self.touched.get(&RecordDomain::Binding).cloned() {
            for id in ids {
                self.publish_mesh_binding(&id)?;
            }
        }
        self.sync_mesh_columns()
    }

    // Each binding projects only its own ports, but carries the full table
    // for graph assembly. Keep unprojected columns in sync without changing
    // a second reader's values or invalidating its cached binding view.
    pub(super) fn sync_mesh_columns(&mut self) -> Result<(), Status> {
        let Some(ids) = self.touched.get(&RecordDomain::Binding) else {
            return Ok(());
        };
        if self.content.bindings.order().len() < 2
            || (self.base.function_program().is_none() && self.edited_mesh_sources.is_empty())
        {
            return Ok(());
        }
        let definition = |id: &str| {
            self.edited_mesh_sources
                .get(id)
                .map(Arc::as_ref)
                .or_else(|| self.base.mesh_shape(id))
                .map(|source| source.call.function_id.as_str())
        };
        let mut owners: HashMap<_, Vec<_>> = ids
            .iter()
            .filter_map(|id| definition(id))
            .map(|def| (def, Vec::new()))
            .collect();
        for id in self.content.bindings.order() {
            if let Some(group) = definition(id).and_then(|def| owners.get_mut(def)) {
                group.push(id.clone());
            }
        }
        let groups: Vec<_> = owners.into_values().filter(|v| v.len() > 1).collect();
        if groups.is_empty() {
            return Ok(());
        }
        let touched = ids.clone();
        for group in groups {
            let mut columns = BTreeMap::new();
            for id in group.iter().filter(|id| touched.contains(*id)) {
                self.publish_mesh_binding(id)?;
                let source = self.content.bindings.get(id).unwrap().source().unwrap();
                for port in source.ports.0.values() {
                    let column = &source.definition.outputs[port];
                    if columns
                        .insert(port.clone(), column.clone())
                        .is_some_and(|c| &c != column)
                    {
                        return Err(Status::error("SHARED_FUNCTION_SOURCE", port));
                    }
                }
            }
            if columns.is_empty() {
                continue;
            }
            for id in &group {
                let source = self.content.bindings.get(id).unwrap().source().unwrap();
                if columns
                    .iter()
                    .all(|(port, c)| source.definition.outputs.get(port) == Some(c))
                {
                    continue;
                }
                let FunctionRecord::Published { source, .. } =
                    self.content.bindings.get_mut(id).unwrap()
                else {
                    unreachable!()
                };
                let source = Arc::make_mut(source);
                for (port, c) in &columns {
                    if source.definition.outputs.get(port) != Some(c) {
                        if source.ports.0.values().any(|p| p == port) {
                            return Err(Status::error("SHARED_FUNCTION_SOURCE", port));
                        }
                        source.definition.outputs.insert(port.clone(), c.clone());
                    }
                }
                self.touched
                    .entry(RecordDomain::Binding)
                    .or_default()
                    .insert(id.clone());
            }
        }
        Ok(())
    }

    pub(super) fn publish_mesh_binding(&mut self, id: &str) -> Result<(), Status> {
        let Some(FunctionRecord::Domain(binding)) = self.content.bindings.get(id) else {
            return Ok(());
        };
        let previous = self
            .edited_mesh_sources
            .get(id)
            .cloned()
            .or_else(|| self.base.content.bindings.source_at(id));
        if let Some(source) = &previous {
            let cols = &binding.columns;
            if source.ports.0.contains_key(POSITIONS) != cols.positions.is_some()
                || source.ports.0.contains_key(ORDER) != cols.order.is_some()
                || COMPONENTS
                    .into_iter()
                    .zip(&cols.components)
                    .any(|(name, c)| source.ports.0.contains_key(name) != c.is_some())
            {
                return Err(Status::error("FUNCTION_SOURCE_REQUIRED", id));
            }
            // A canonical group may itself have two properties wired to
            // one scalar output. Check before projecting them back into
            // the same dictionary entry, even without a compiled program.
            for (i, field) in COMPONENTS.iter().enumerate() {
                let Some(port) = source.ports.0.get(*field) else {
                    continue;
                };
                if !source
                    .ports
                    .0
                    .iter()
                    .any(|(name, p)| name != field && p == port)
                {
                    continue;
                }
                let Column::Scalar { values, .. } = &source.definition.outputs[port] else {
                    unreachable!()
                };
                if cols.components[i].as_ref() != Some(values) {
                    return Err(Status::error("SHARED_FUNCTION_SOURCE", port));
                }
            }
        }
        let layout = self
            .content
            .meshes
            .get(&binding.mesh_id)
            .ok_or_else(|| Status::error("MISSING_MESH", &binding.mesh_id))?
            .vertex_ids
            .clone();
        self.content.bindings.publish(id, (layout, previous));
        Ok(())
    }
}
