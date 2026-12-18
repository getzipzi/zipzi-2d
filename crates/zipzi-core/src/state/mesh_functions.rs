//! A mesh grid is defined in its target's admitted vertex order. Publish the
//! layout and the sampled geometry in the same snapshot as a topology edit.
use super::shape_functions::{coordinates, project_axes, split_axes};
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
                resample_columns(&self.definition, plan, None, base_order, control)?;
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
        let ports = prev.map_or_else(MeshPorts::all, |old| old.ports.clone());
        let mut outputs = prev.map_or_else(BTreeMap::new, |f| f.definition.outputs.clone());
        let mut rows = self.keyforms;
        for (field, port) in &ports.0 {
            let column = match field.as_str() {
                POSITIONS => {
                    let old = prev.and_then(|f| f.columns().positions);
                    let values = rows
                        .iter_mut()
                        .enumerate()
                        .map(|(i, row)| {
                            if let Some(cell) = old
                                .and_then(|cells| cells.get(i))
                                .filter(|v| ***v == row.positions)
                            {
                                return cell.clone();
                            }
                            Arc::new(std::mem::take(&mut row.positions))
                        })
                        .collect();
                    Column::Positions {
                        vertex_ids: Arc::new(vertex_ids.clone()),
                        values: Arc::new(values),
                    }
                }
                ORDER => Column::OptionalOrder {
                    values: Arc::new(rows.iter().map(|f| f.draw_order).collect()),
                },
                _ => {
                    let channel = Channel::ALL[COMPONENTS.iter().position(|p| p == field).unwrap()];
                    Column::Scalar {
                        unit: Unit::Ratio,
                        values: Arc::new(rows.iter().map(|f| channel.get(f.appearance)).collect()),
                    }
                }
            };
            if outputs.get(port) != Some(&column) {
                outputs.insert(port.clone(), column);
            }
        }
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
            bone_weight: None,
            control: None,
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
        let layout = GridLayout::new(&axes);
        let cols = source.columns();
        let keyforms = (0..layout.row_count().expect("admitted axes"))
            .map(|i| crate::MeshKeyform {
                keys: coordinates(&axes, i),
                samples: layout
                    .coordinates_at(i)
                    .map(|(_, s)| s.id.clone())
                    .collect(),
                positions: cols.positions.map_or_else(Vec::new, |v| (*v[i]).clone()),
                draw_order: cols.order.and_then(|v| v[i]),
                appearance: cols.appearance(i, Default::default()),
            })
            .collect();
        Self {
            id: source.application.id.clone(),
            mesh_id: mesh_id.clone(),
            axes,
            keyforms,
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
    pub(super) fn publish_mesh_functions(&mut self) {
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
        if let Some(ids) = self.touched.get(&RecordDomain::Binding) {
            for id in ids {
                let Some(FunctionRecord::Domain(binding)) = self.content.bindings.get(id) else {
                    continue;
                };
                let layout = self
                    .content
                    .meshes
                    .get(&binding.mesh_id)
                    .expect("admitted target")
                    .vertex_ids
                    .clone();
                self.content
                    .bindings
                    .publish(id, (layout, self.base.content.bindings.source_at(id)));
            }
        }
    }
}
