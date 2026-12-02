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
        let sequence = self.builder.slot_member(&mesh.id).and_then(|(_, member)| {
            let sequence = member.sequence()?;
            sequence
                .frames
                .iter()
                .any(|f| f.positions.is_some())
                .then(|| (mesh.id.clone(), sequence.clone()))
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
                .replace_member_sequence(&attachment, sequence)?;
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
    pub fn pad_mesh_texture(
        &mut self,
        id: &str,
        margins: [u32; 4],
        store: &zipzi_project::ResourceStore,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.run(|this| {
            let doc = this.read_document()?;
            this.unlocked(id)?;
            let mesh = doc
                .mesh(id)
                .ok_or_else(|| Status::error("MISSING_MESH", id))?;
            let asset = mesh
                .texture_asset_id
                .resolved_id()
                .ok_or_else(|| Status::error("MISSING_ASSET", id))?;
            if margins == [0; 4] {
                return Ok(());
            }
            this.unlocked(asset)?;
            doc.check_mesh_texture_ownership(mesh)?;
            let Some(AssetContent::Image { resource, .. }) = doc.asset(asset).map(|a| &a.content)
            else {
                return Err(Status::error("MISSING_RESOURCE", asset));
            };
            let image = this
                .resources
                .image(*resource)
                .ok_or_else(|| Status::error("MISSING_RESOURCE", asset))?;
            let geometry = crate::ManualMeshInspection::capture(&doc, id, limits)?.geometry;
            let Some(padded) = zipzi_project::PaddedTexture::new(
                &image.texture(),
                margins,
                limits.max_workspace_bytes,
                control,
            )?
            else {
                return Ok(());
            };
            this.remesh_with_padded_texture(id, geometry, &padded, store, limits, control)?;
            Ok(())
        })
    }

    /// Publish geometry, all affected sequence UVs, and the padded image in one edit.
    pub fn remesh_with_padded_texture(
        &mut self,
        id: &str,
        geometry: MeshGeometry,
        padded: &zipzi_project::PaddedTexture,
        store: &zipzi_project::ResourceStore,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.run(|this| {
            let doc = this.read_document()?;
            let mesh = doc.mesh(id).ok_or_else(|| error("MISSING_MESH", id))?;
            let asset = mesh
                .texture_asset_id
                .resolved_id()
                .ok_or_else(|| error("MISSING_ASSET", id))?;
            this.unlocked(asset)?;
            doc.check_mesh_texture_ownership(mesh)?;
            let mut uvs = geometry.uvs.clone();
            padded.remap_uvs(&mut uvs)?;
            let original = doc
                .slot_member(id)
                .and_then(|(_, member)| member.sequence());
            let outcome = this.remesh_with_texture_uvs(id, geometry, uvs, limits, control)?;
            // Matching frames already follow mesh.uvs during topology transfer. Other
            // regions on this page still have their transferred UVs in the old image space.
            if let Some(original) = original {
                let mut changed = None;
                for (i, old) in original.frames.iter().enumerate() {
                    if old.asset == asset && old.uvs != mesh.uvs {
                        control.check()?;
                        let sequence = changed.get_or_insert_with(|| {
                            this.builder
                                .slot_member(id)
                                .and_then(|(_, m)| m.sequence())
                                .expect("transferred mesh sequence")
                                .clone()
                        });
                        padded.remap_uvs(&mut sequence.frames[i].uvs)?;
                    }
                }
                if let Some(sequence) = changed {
                    this.builder.replace_member_sequence(id, sequence)?;
                }
            }
            control.check()?;
            let image = &padded.image;
            this.replace_image(
                asset,
                store.prepare_rgba(image.width, image.height, image.rgba.clone())?,
            )?;
            Ok(outcome)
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
    pub fn create_mesh_under(
        &mut self,
        under: &zipzi_contract::kernel_commands::ObjectAddress,
        spec: MeshCreateSpec,
        skin: Option<&str>,
    ) -> Result<String, Status> {
        use zipzi_core::document::{SceneCreate, SceneEdit};
        self.run(|this| {
            let model = this.read_document()?;
            let (part, parent) = model.mesh_creation_parents(under, skin)?;
            let id = spec.id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
            this.builder.edit_scene(
                SceneEdit::Create {
                    id: id.clone(),
                    name: spec.name,
                    object: SceneCreate::Mesh {
                        texture: spec.texture_asset_id.into(),
                    },
                    part_id: Some(part.to_owned()),
                    parent_id: parent.map(str::to_owned),
                    before: None,
                    deformation_before: None,
                },
                Default::default(),
                &Default::default(),
            )?;
            let mut mesh = this.builder.mesh(&id).unwrap().clone();
            mesh.vertex_ids = spec.geometry.vertex_ids;
            mesh.base_positions = spec.geometry.positions;
            mesh.uvs = spec.geometry.uvs;
            mesh.triangles = spec.geometry.triangles;
            mesh.meshing = spec.geometry.meshing;
            this.builder.replace_mesh(mesh)?;
            if under.kind == zipzi_contract::authoring::ObjectKind::Slot {
                this.add_mesh_to_slot(&id, &under.id, skin, false)?;
            }
            Ok(id)
        })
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
