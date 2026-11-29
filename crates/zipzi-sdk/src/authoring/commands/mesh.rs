use super::*;
use crate::manual_mesh_transfer::{ManualMeshSource, MeshTransfer};
use crate::{ManualMeshOperation, ManualMeshOutcome, MeshCreateSpec, MeshGeometry};
impl Commands<'_> {
    pub(super) fn move_skeletal_base_positions(
        &mut self,
        mesh: &mut Mesh,
        displacements: &[(usize, [f64; 2])],
    ) -> Result<(), Status> {
        if let Some(skinning) = &mut mesh.skinning {
            let worlds = self.builder.bone_bind_worlds()?;
            let deltas: HashMap<_, _> = displacements
                .iter()
                .map(|&(slot, delta)| (mesh.vertex_ids[slot], delta))
                .collect();
            for vertex in &mut std::sync::Arc::make_mut(skinning).vertices {
                let Some(&delta) = deltas.get(&vertex.vertex_id) else {
                    continue;
                };
                for influence in vertex.influences.iter_mut().filter(|i| i.bind.weight != 0.) {
                    let world = worlds
                        .get(&influence.bind.bone_id)
                        .ok_or_else(|| Status::error("MISSING_BONE", &influence.bind.bone_id))?;
                    let [x, y] = world
                        .inverse_vector(delta)
                        .ok_or_else(|| Status::error("SINGULAR_BIND_BASIS", &mesh.id))?;
                    let p = &mut influence.bind.local;
                    p.x = (f64::from(p.x) + x) as f32;
                    p.y = (f64::from(p.y) + y) as f32;
                }
            }
        }
        let sequence = self.builder.rig().and_then(|rig| {
            let attachment = rig.attachments.iter().find(|a| a.mesh_id == mesh.id)?;
            let sequence = rig.sequences.get(&attachment.id)?;
            sequence
                .frames
                .iter()
                .any(|f| f.positions.is_some())
                .then(|| (attachment.id.clone(), sequence.clone()))
        });
        if let Some((attachment, mut sequence)) = sequence {
            self.unlocked(&attachment)?;
            for positions in sequence
                .frames
                .iter_mut()
                .filter_map(|f| f.positions.as_mut())
            {
                for &(slot, [x, y]) in displacements {
                    let p = positions.get_mut(slot).ok_or_else(|| {
                        Status::error(
                            "INVALID_LENGTH",
                            "Sequence frame does not match mesh vertex count",
                        )
                    })?;
                    p.x = (f64::from(p.x) + x) as f32;
                    p.y = (f64::from(p.y) + y) as f32;
                }
            }
            self.builder
                .replace_attachment_sequence(&attachment, sequence)?;
        }
        Ok(())
    }

    fn mesh_transfer(
        &mut self,
        id: &str,
        limits: ConversionLimits,
        control: &ConversionControl,
        plan: impl FnOnce(&ManualMeshSource<'_>) -> Result<MeshTransfer, Status>,
    ) -> Result<ManualMeshOutcome, Status> {
        self.track_failure(|this| {
            control.check()?;
            if !this.mesh_transfer_inputs_ready {
                this.builder.validate_candidate()?;
            }
            let source = ManualMeshSource::new(this.builder.mesh_transfer_source(id)?, limits)?;
            let changes = plan(&source)?;
            let result = this.install_mesh_transfer(changes, limits, control)?;
            this.mesh_transfer_inputs_ready = true;
            Ok(result)
        })
    }

    fn install_mesh_transfer(
        &mut self,
        mut changes: MeshTransfer,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.builder.stage_mesh_topology_with_sources(
            changes.mesh,
            changes.binding,
            changes.blend_bindings,
            changes.glues,
            changes.topology,
            limits,
            control,
            &mut changes.report.cost,
        )?;
        Ok(ManualMeshOutcome {
            report: changes.report,
            provenance: changes.provenance,
            affected_edges: changes.affected_edges,
        })
    }
    pub fn edit_manual_mesh(
        &mut self,
        id: &str,
        operation: ManualMeshOperation,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.mesh_transfer(id, limits, control, |source| {
            source.plan(operation, limits, control)
        })
    }
    pub fn remesh(
        &mut self,
        id: &str,
        geometry: MeshGeometry,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.mesh_transfer(id, limits, control, |source| {
            source.plan_geometry(geometry, limits, control)
        })
    }
    pub fn remesh_with_texture_uvs(
        &mut self,
        id: &str,
        geometry: MeshGeometry,
        texture_uvs: Vec<Vec2>,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.mesh_transfer(id, limits, control, |source| {
            source.plan_geometry_with_texture_uvs(geometry, texture_uvs, limits, control)
        })
    }
    pub fn create_mesh_spec(&mut self, spec: MeshCreateSpec) -> Result<String, Status> {
        let id = spec.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.create_mesh(Mesh {
            id: id.clone(),
            runtime_id: id.clone(),
            name: spec.name,
            texture_asset_id: spec.texture_asset_id.into(),
            vertex_ids: spec.geometry.vertex_ids,
            base_positions: spec.geometry.positions,
            uvs: spec.geometry.uvs,
            triangles: spec.geometry.triangles,
            meshing: spec.geometry.meshing,
            ..Default::default()
        })?;
        Ok(id)
    }
    pub fn remesh_rectangle_grid(
        &mut self,
        id: &str,
        columns: usize,
        rows: usize,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.mesh_transfer(id, limits, control, |source| {
            let geometry = crate::rectangle_grid_geometry(source.geometry(), columns, rows)?;
            source.plan_geometry(geometry, limits, control)
        })
    }
}
