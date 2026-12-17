//! A mesh grid is defined in its target's admitted vertex order. Publish the
//! layout and the sampled geometry in the same snapshot as a topology edit.
use super::shape_functions::{coordinates, project_axes, split_axes};
use super::*;
use crate::function::{Export, MeshGrid, Target};

impl ShapeFunction<MeshGrid> {
    pub fn export(&self) -> Export {
        self.export_port(&self.definition.output_id)
    }
}

impl FunctionPayload for MeshBinding {
    type Source = ShapeFunction<MeshGrid>;
    type Layout = (Vec<VertexId>, Option<Arc<Self::Source>>);

    fn into_source(mut self, (vertex_ids, previous): Self::Layout) -> Self::Source {
        let (axes, inputs) = split_axes(self.axes);
        for form in &mut self.keyforms {
            form.keys = Vec::new();
        }
        let grid = MeshGrid {
            output_id: previous
                .as_ref()
                .map_or_else(|| "mesh".into(), |f| f.definition.output_id.clone()),
            vertex_ids,
            table: crate::function::Grid {
                axes,
                rows: self.keyforms,
            },
        };
        ShapeFunction::new(
            previous.as_deref(),
            "mesh",
            self.id,
            grid,
            inputs,
            Target::Mesh {
                mesh_id: self.mesh_id,
            },
        )
    }

    fn project(source: &Self::Source) -> Self {
        let Target::Mesh { mesh_id } = &source.application.target else {
            unreachable!()
        };
        let axes = project_axes(&source.definition.table.axes, &source.call);
        let mut keyforms = source.definition.table.rows.clone();
        for (slot, form) in keyforms.iter_mut().enumerate() {
            form.keys = coordinates(&axes, slot);
        }
        Self {
            id: source.application.id.clone(),
            mesh_id: mesh_id.clone(),
            axes,
            keyforms,
        }
    }
}

impl DocumentState {
    pub fn mesh_grid_for_target(&self, mesh: &str) -> Option<&ShapeFunction<MeshGrid>> {
        self.mesh_grid(self.mesh_binding_id(mesh)?)
    }

    pub fn mesh_grid(&self, id: &str) -> Option<&ShapeFunction<MeshGrid>> {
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
                Arc::make_mut(source).definition.vertex_ids = vertex_ids;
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
