use super::*;
use crate::manual_mesh_transfer::{ManualMeshSource, MeshTransfer};
use crate::{ManualMeshOperation, ManualMeshOutcome, MeshCreateSpec, MeshGeometry, MeshPatch};
impl Commands<'_> {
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
        self.remesh_with_outline(id, geometry, false, limits, control)
    }

    pub fn remesh_with_outline(
        &mut self,
        id: &str,
        geometry: MeshGeometry,
        extend_outline: bool,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<ManualMeshOutcome, Status> {
        self.mesh_transfer(id, limits, control, |source| {
            source.plan_geometry(geometry, limits, control, extend_outline)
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
            let original = doc.mesh_sequence(id);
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
                                .mesh_sequence(id)
                                .expect("transferred mesh sequence")
                                .clone()
                        });
                        padded.remap_uvs(&mut sequence.frames[i].uvs)?;
                    }
                }
                if let Some(sequence) = changed {
                    this.builder.set_mesh_sequence(id, Some(sequence))?;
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
            source.plan_geometry(geometry, limits, control, false)
        })
    }

    pub fn patch_mesh(&mut self, id: &str, patch: MeshPatch) -> Result<(), Status> {
        self.run(|this| {
            this.unlocked(id)?;
            let mut mesh = this
                .builder
                .mesh(id)
                .cloned()
                .ok_or_else(|| Status::error("MISSING_MESH", id))?;
            patch.apply_to(&mut mesh);
            this.unlocked(&mesh.part_id)?;
            this.builder.replace_mesh(mesh)
        })
    }
}

trait MeshPatchApply {
    fn apply_to(self, mesh: &mut Mesh);
}

impl MeshPatchApply for MeshPatch {
    fn apply_to(self, mesh: &mut Mesh) {
        if let Some(value) = self.name {
            mesh.name = value;
        }
        if let Some(value) = self.part_id {
            mesh.part_id = value;
        }
        if let Some(value) = self.draw_order {
            mesh.draw_order = Some(value);
        }
        if let Some(value) = self.enabled {
            mesh.enabled = value;
        }
        if let Some(value) = self.double_sided {
            mesh.double_sided = value;
        }
        if let Some(value) = self.inverted_mask {
            mesh.inverted_mask = value;
        }
        if let Some(value) = self.blend_mode {
            mesh.blend_mode = value;
            // The renderer gives an imported extended mode priority over blend_mode.
            mesh.raw_blend_mode = None;
        }
        if let Some(value) = self.appearance {
            mesh.appearance = value;
        }
        if let Some(value) = self.texture_repeat {
            mesh.texture_repeat = Some(value);
        }
        if let Some(value) = self.masks {
            mesh.masks = value;
        }
        if let Some(value) = self.texture_asset_id {
            mesh.texture_asset_id = value.into();
        }
    }
}
