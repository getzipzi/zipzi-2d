//! Immutable generation previews and atomic, undoable topology replacement.
#[path = "mesh_generation_alpha.rs"]
mod alpha;
use super::Document;
pub use crate::adaptive_mesh::MeshSettings;
use crate::adaptive_mesh::{MeshGenerationStage, generate_mesh};
use crate::{ObjectKind, ObjectRef};
use alpha::TextureTransform;

use anyhow::{Context, Result, ensure};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use zipzi_contract::authoring::ManualMeshOperation;
use zipzi_contract::authoring::MeshGeometry;
use zipzi_sdk::{edit_manual_mesh, rectangle_grid_geometry};

/// Each backend owns its typed configuration. Preview and apply share this dispatch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MeshGenerationOptions {
    Grid(MeshGridOptions),
    Alpha(MeshSettings),
    ManualEdge(MeshSettings),
    ManualInterior(MeshSettings),
    ManualFull(MeshSettings),
    ManualReconnect,
}

/// Immutable input for background generation; no document or history is mutated.
#[derive(Clone, Debug)]
pub struct MeshGenerationSource {
    target: ObjectRef,
    revision: u64,
    geometry: MeshGeometry,
    generated_contour: bool,
    square: bool,
    alpha_transform: Option<TextureTransform>,
    alpha_error: Option<String>,
    grid_available: bool,
    pub texture: Option<crate::SceneTexture>,
    manual_target: Option<crate::ManualMeshTarget>,
    transfer: Option<Arc<zipzi_sdk::ManualMeshInspection>>,
    source: crate::runtime_host::HostedSource,
    limits: zipzi_core::state::ConversionLimits,
    allocator: Arc<std::sync::Mutex<zipzi_sdk::ManualVertexIdAllocator>>,
    generation: Arc<AtomicU64>,
}

#[derive(Clone, Debug)]
pub struct MeshGenerationPreview {
    target: ObjectRef,
    revision: u64,
    options: MeshGenerationOptions,
    geometry: MeshGeometry,
    minimum_angle: f64,
    source_bounds: [zipzi_core::Vec2; 2],
    padded_texture: Option<crate::SceneTexture>,
    manual_target: Option<crate::ManualMeshTarget>,
    texture_identity: Option<(String, u32, u32)>,
    plan: Option<crate::EditPreview<zipzi_sdk::ManualMeshOutcome>>,
    generation: Arc<AtomicU64>,
    generation_id: u64,
}

impl MeshGenerationSource {
    pub fn target(&self) -> &ObjectRef {
        &self.target
    }
    pub fn alpha_error(&self) -> Option<&str> {
        self.alpha_error.as_deref()
    }
    pub fn grid_available(&self) -> bool {
        self.grid_available
    }
    pub fn manual_rebuild_available(&self) -> bool {
        self.transfer.as_ref().is_none_or(|t| t.can_rebuild())
    }
    pub fn manual_available(&self) -> bool {
        self.manual_target.is_some()
    }
    pub fn replaces_modeling_topology(&self) -> bool {
        self.geometry.meshing.is_some()
    }
    pub fn invalidate_previews(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }
    pub fn is_current(&self, document: &Document) -> bool {
        document.mesh_generation_revision() == self.revision
            && document.gesture().is_none()
            && document.manual_gesture().is_none()
            && self
                .manual_target
                .as_ref()
                .is_none_or(|target| document.validate_manual_target(target).is_ok())
            && self.texture.as_ref().is_none_or(|original| {
                document
                    .mesh(&self.target.id)
                    .and_then(|mesh| document.textures.get(&mesh.texture_asset_id))
                    .is_some_and(|current| {
                        current.cache_key == original.cache_key
                            && current.width == original.width
                            && current.height == original.height
                    })
            })
    }

    /// Rebase the interior stage on an accepted contour preview, not on alpha.
    pub fn with_generated_contour(&self, geometry: MeshGeometry) -> Self {
        Self {
            geometry,
            generated_contour: true,
            ..self.clone()
        }
    }
    pub fn generate(&self, options: MeshGenerationOptions) -> Result<MeshGenerationPreview> {
        let generation_id = self.generation.load(Ordering::SeqCst);
        if matches!(
            options,
            MeshGenerationOptions::ManualEdge(_)
                | MeshGenerationOptions::ManualFull(_)
                | MeshGenerationOptions::Alpha(_)
        ) {
            if let Some(t) = &self.transfer {
                t.check_rebuild()?;
            }
        }
        let phase = options;
        let mut padded_texture = None;
        let mut sampling_uvs = None;
        let mut geometry = match options {
            MeshGenerationOptions::Alpha(alpha_options)
            | MeshGenerationOptions::ManualEdge(alpha_options)
            | MeshGenerationOptions::ManualInterior(alpha_options)
            | MeshGenerationOptions::ManualFull(alpha_options) => {
                if self.manual_target.is_some() {
                    ensure!(
                        alpha_options.clip_to_image,
                        "Mesh Edit stages require sites inside the complete source image"
                    );
                }
                ensure!(
                    self.alpha_error.is_none(),
                    "{}",
                    self.alpha_error
                        .as_deref()
                        .unwrap_or("Alpha generation unavailable")
                );
                let texture = self
                    .texture
                    .as_ref()
                    .ok_or_else(|| anyhow::anyhow!("Missing source texture"))?;
                // The chosen phase is kept in the outer enum, separate from
                // alpha tuning values shared by all phases.
                let mut geometry = match phase {
                    MeshGenerationOptions::ManualInterior(_) => {
                        // A fresh contour may include double/triple edge rows. They belong
                        // to the edge stage, while ordinary sites in a saved mesh are replaceable.
                        let anchors = if self.generated_contour {
                            &self.geometry.vertex_ids
                        } else {
                            &self
                                .transfer
                                .as_ref()
                                .context("No valid UV transfer source")?
                                .referenced_vertices
                        };
                        crate::adaptive_mesh::remesh_interior(
                            &self.geometry,
                            texture.width,
                            texture.height,
                            &alpha_options,
                            anchors,
                        )?
                    }
                    MeshGenerationOptions::ManualEdge(_)
                    | MeshGenerationOptions::ManualFull(_)
                    | MeshGenerationOptions::Alpha(_) => {
                        let alpha: Vec<_> = texture
                            .rgba
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .map(|p| p[3])
                            .collect();
                        let stage = if matches!(phase, MeshGenerationOptions::ManualEdge(_)) {
                            MeshGenerationStage::Edges
                        } else {
                            MeshGenerationStage::Full
                        };
                        generate_mesh(texture.width, texture.height, &alpha, &alpha_options, stage)?
                            .geometry
                    }
                    _ => unreachable!(),
                };
                if !matches!(phase, MeshGenerationOptions::ManualInterior(_)) {
                    self.alpha_transform.unwrap().map(&mut geometry);
                    sampling_uvs = Some(geometry.uvs.clone());
                    padded_texture = alpha::pad_texture(texture, &mut geometry)?;
                }
                if self.manual_target.is_some() {
                    zipzi_sdk::extract_manual_meshing(&geometry)
                        .context("Generated mesh is not editable")?;
                }
                geometry
            }
            MeshGenerationOptions::ManualReconnect => {
                edit_manual_mesh(&self.geometry, ManualMeshOperation::Reconnect)?.geometry
            }
            MeshGenerationOptions::Grid(grid) => {
                grid.validate()?;
                ensure!(
                    !self.square || grid.columns == grid.rows,
                    "Meshes with keyforms or BlendShapes require equal rows and columns"
                );
                rectangle_grid_geometry(&self.geometry, grid.columns, grid.rows)?
            }
        };
        let plan = if !matches!(options, MeshGenerationOptions::Grid(_)) {
            let transfer = self
                .transfer
                .as_ref()
                .context("No valid UV transfer source")?;
            let preserve = matches!(
                options,
                MeshGenerationOptions::ManualInterior(_) | MeshGenerationOptions::ManualReconnect
            );
            ensure!(
                preserve || transfer.can_rebuild(),
                "Full mesh rebuild would delete Glue endpoints; use interior fill or release the pairs first"
            );
            if !matches!(options, MeshGenerationOptions::ManualReconnect) {
                let mut allocator = self.allocator.lock().unwrap();
                let mut remap = std::collections::HashMap::new();
                for &id in &geometry.vertex_ids {
                    let fresh = if preserve && self.geometry.vertex_ids.contains(&id) {
                        id
                    } else {
                        allocator.allocate(&transfer.geometry)?
                    };
                    remap.insert(id, fresh);
                }
                for id in &mut geometry.vertex_ids {
                    *id = remap[id];
                }
                for triangle in &mut geometry.triangles {
                    for id in triangle {
                        *id = remap[id];
                    }
                }
                if let Some(m) = &mut geometry.meshing {
                    for id in &mut m.boundary {
                        *id = remap[id];
                    }
                    for c in &mut m.constraints {
                        c.endpoints = c.endpoints.map(|v| remap[&v]);
                        c.endpoints.sort_unstable();
                    }
                    m.constraints.sort_by_key(|c| c.endpoints);
                }
            }
            let mut sampled = geometry.clone();
            if let Some(uvs) = sampling_uvs {
                sampled.uvs = uvs;
            }
            let mesh_id = self.target.id.clone();
            let target_uvs = geometry.uvs.clone();
            let limits = self.limits;
            let padded = padded_texture.clone();
            let resources = self.source.resource_store();
            crate::EditPreview::convert(
                &self.source,
                "Generate mesh",
                limits,
                &Default::default(),
                move |commands, control| {
                    if let Some(padded) = padded {
                        commands.remesh_with_padded_texture(
                            &mesh_id, sampled, &padded, &resources, limits, control,
                        )
                    } else {
                        commands
                            .remesh_with_texture_uvs(&mesh_id, sampled, target_uvs, limits, control)
                    }
                },
            )?
        } else {
            let MeshGenerationOptions::Grid(grid) = options else {
                unreachable!()
            };
            let id = self.target.id.clone();
            let limits = self.limits;
            crate::EditPreview::convert(
                &self.source,
                "Generate grid mesh",
                limits,
                &Default::default(),
                move |commands, control| {
                    commands.remesh_rectangle_grid(&id, grid.columns, grid.rows, limits, control)
                },
            )?
        };
        // The transfer samples rounded UVs. Show those exact positions for grids
        // too, even when a grid fraction cannot be represented exactly in f32.
        if self.manual_target.is_none() {
            geometry.positions = plan
                .snapshot()
                .snapshot
                .document()
                .mesh(&self.target.id)
                .unwrap()
                .base_positions
                .clone();
        }
        let positions: std::collections::HashMap<_, _> = geometry
            .vertex_ids
            .iter()
            .copied()
            .zip(geometry.positions.iter())
            .collect();
        let mut minimum_angle = 180.0_f64;
        for triangle in &geometry.triangles {
            for i in 0..3 {
                let a = positions[&triangle[i]];
                let b = positions[&triangle[(i + 1) % 3]];
                let c = positions[&triangle[(i + 2) % 3]];
                let u = (b.x as f64 - a.x as f64, b.y as f64 - a.y as f64);
                let v = (c.x as f64 - a.x as f64, c.y as f64 - a.y as f64);
                let angle = (u.0 * v.1 - u.1 * v.0)
                    .abs()
                    .atan2(u.0 * v.0 + u.1 * v.1)
                    .to_degrees();
                minimum_angle = minimum_angle.min(angle);
            }
        }
        let mut source_bounds = match options {
            MeshGenerationOptions::Alpha(_)
            | MeshGenerationOptions::ManualEdge(_)
            | MeshGenerationOptions::ManualInterior(_)
            | MeshGenerationOptions::ManualFull(_)
            | MeshGenerationOptions::ManualReconnect => self.alpha_transform.unwrap().bounds(),
            MeshGenerationOptions::Grid(_) => {
                [self.geometry.positions[0], self.geometry.positions[2]]
            }
        };
        for p in &geometry.positions {
            source_bounds[0].x = source_bounds[0].x.min(p.x);
            source_bounds[0].y = source_bounds[0].y.min(p.y);
            source_bounds[1].x = source_bounds[1].x.max(p.x);
            source_bounds[1].y = source_bounds[1].y.max(p.y);
        }
        Ok(MeshGenerationPreview {
            target: self.target.clone(),
            revision: self.revision,
            options,
            geometry,
            minimum_angle,
            source_bounds,
            padded_texture: padded_texture.map(|p| crate::SceneTexture {
                asset_id: self
                    .texture
                    .as_ref()
                    .expect("padded source")
                    .asset_id
                    .clone(),
                width: p.image.width,
                height: p.image.height,
                rgba: p.image.rgba,
                cache_key: p.image.cache_key,
            }),
            manual_target: self.manual_target.clone(),
            texture_identity: self
                .texture
                .as_ref()
                .map(|texture| (texture.cache_key.clone(), texture.width, texture.height)),
            plan: Some(plan),
            generation: self.generation.clone(),
            generation_id,
        })
    }
}

impl MeshGenerationPreview {
    pub fn is_manual(&self) -> bool {
        self.manual_target.is_some()
    }
    pub fn render_texture(&self, source: crate::SceneTexture) -> crate::SceneTexture {
        self.padded_texture.clone().unwrap_or(source)
    }
    pub fn source_bounds(&self) -> [zipzi_core::Vec2; 2] {
        self.source_bounds
    }
    pub fn geometry(&self) -> &MeshGeometry {
        &self.geometry
    }
    pub fn options(&self) -> MeshGenerationOptions {
        self.options
    }
    /// Geometric diagnostic only; does not measure deformation suitability.
    pub fn minimum_angle(&self) -> f64 {
        self.minimum_angle
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MeshGridOptions {
    pub columns: usize,
    pub rows: usize,
}

impl Default for MeshGridOptions {
    fn default() -> Self {
        Self {
            columns: 8,
            rows: 8,
        }
    }
}

impl MeshGridOptions {
    pub fn vertex_count(self) -> Option<usize> {
        self.columns
            .checked_add(1)?
            .checked_mul(self.rows.checked_add(1)?)
    }

    pub fn validate(self) -> Result<()> {
        ensure!(
            self.columns > 0 && self.rows > 0 && self.vertex_count().is_some_and(|n| n <= 65_536),
            "Use positive row and column counts with at most 65536 vertices"
        );
        Ok(())
    }
}

impl Document {
    pub fn mesh_generation_source_manual(
        &self,
        target: &crate::ManualMeshTarget,
    ) -> Result<MeshGenerationSource> {
        let source = self.session.capture_authoring();
        self.validate_manual_target(target)?;
        ensure!(!self.has_pending_edit(), "Finish the current edit first");
        let mesh = self
            .mesh(&target.object.id)
            .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
        let geometry = MeshGeometry {
            vertex_ids: mesh.vertex_ids,
            positions: mesh
                .uvs
                .iter()
                .map(|&uv| target.mapping.position(uv))
                .collect(),
            uvs: mesh.uvs,
            triangles: mesh.triangles,
            meshing: mesh.meshing,
        };
        let transfer = zipzi_sdk::ManualMeshInspection::capture(
            &self.model(),
            &target.object.id,
            Default::default(),
        )?;
        let allocator = self.manual_vertex_allocator(&target.object.id, &geometry);
        ensure!(
            self.session.version() == source.version(),
            "Mesh source changed during capture"
        );
        Ok(MeshGenerationSource {
            transfer: Some(Arc::new(transfer)),
            source,
            limits: zipzi_core::state::ConversionLimits::default(),
            allocator,
            target: target.object.clone(),
            revision: self.mesh_generation_revision(),
            geometry: geometry.clone(),
            generated_contour: false,
            square: false,
            alpha_transform: Some(TextureTransform::from_geometry(&geometry)?),
            alpha_error: None,
            grid_available: false,
            texture: Some(target.texture.clone()),
            manual_target: Some(target.clone()),
            generation: Arc::new(AtomicU64::new(0)),
        })
    }

    pub fn mesh_generation_source(&self, object: &ObjectRef) -> Result<MeshGenerationSource> {
        let source = self.session.capture_authoring();
        self.validate_mesh_generation_target(object)?;
        ensure!(!self.has_pending_edit(), "Document has changed");
        let mesh = self
            .mesh(&object.id)
            .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
        let texture = self.textures.get(&mesh.texture_asset_id).cloned();
        let transfer = self
            .manual_mesh_target_for(object)
            .ok()
            .and_then(|_| {
                zipzi_sdk::ManualMeshInspection::capture(
                    &self.model(),
                    &object.id,
                    Default::default(),
                )
                .ok()
            })
            .map(Arc::new);
        let allocator = self.manual_vertex_allocator(
            &object.id,
            &MeshGeometry {
                vertex_ids: mesh.vertex_ids.clone(),
                positions: mesh.base_positions.clone(),
                uvs: mesh.uvs.clone(),
                triangles: mesh.triangles.clone(),
                meshing: mesh.meshing.clone(),
            },
        );
        ensure!(
            self.session.version() == source.version(),
            "Mesh source changed during capture"
        );
        Ok(MeshGenerationSource {
            transfer,
            source,
            limits: zipzi_core::state::ConversionLimits::default(),
            allocator,
            target: object.clone(),
            revision: self.mesh_generation_revision(),
            generated_contour: false,
            square: self.mesh_grid_requires_square(object),
            texture,
            alpha_transform: self.alpha_transform(object).ok(),
            alpha_error: self
                .validate_mesh_alpha(object)
                .err()
                .map(|e| e.to_string()),
            grid_available: self
                .validate_mesh_grid(
                    object,
                    MeshGridOptions {
                        columns: 1,
                        rows: 1,
                    },
                )
                .is_ok(),
            geometry: MeshGeometry {
                vertex_ids: mesh.vertex_ids,
                positions: mesh.base_positions,
                uvs: mesh.uvs,
                triangles: mesh.triangles,
                meshing: mesh.meshing,
            },
            manual_target: None,
            generation: Arc::new(AtomicU64::new(0)),
        })
    }

    /// A generation preview is disposable and never committed by FinishEdit/Save.
    pub fn clear_mesh_generation_preview(&mut self) -> bool {
        if !matches!(
            self.active_candidate,
            Some(super::ActiveCandidate::MeshGeneration(_))
        ) {
            return false;
        }
        self.active_candidate = None;
        self.preview_revision += 1;
        self.invalidate_canvas_topology(None);
        true
    }

    pub fn preview_mesh_generation(&mut self, preview: &MeshGenerationPreview) -> Result<()> {
        ensure!(
            self.projection_revision == preview.revision,
            "Document has changed"
        );
        ensure!(
            preview.generation.load(Ordering::SeqCst) == preview.generation_id,
            "Generation options changed"
        );
        ensure!(
            self.gesture().is_none() && self.manual_gesture().is_none(),
            "Finish the current edit first"
        );
        if let Some(target) = &preview.manual_target {
            self.validate_manual_target(target)?;
        }
        ensure!(
            preview.plan.is_some() || matches!(preview.options, MeshGenerationOptions::Grid(_)),
            "Missing mesh transfer plan"
        );
        let edit = preview
            .plan
            .clone()
            .context("Missing generated candidate")?;
        ensure!(
            self.session.version() == edit.version(),
            "Document has changed"
        );
        self.active_candidate = Some(super::ActiveCandidate::MeshGeneration(
            super::GenerationPending {
                edit,
                preview: zipzi_core::preview::PreviewState::with_rig_pose(),
                texture: preview.padded_texture.clone(),
            },
        ));
        self.preview_revision += 1;
        self.invalidate_canvas_topology(None);
        Ok(())
    }

    pub fn apply_mesh_generation(&mut self, preview: &MeshGenerationPreview) -> Result<()> {
        self.clear_mesh_generation_preview();
        ensure!(
            preview.generation.load(Ordering::SeqCst) == preview.generation_id,
            "Generation options changed"
        );
        if let Some(target) = &preview.manual_target {
            self.validate_manual_target(target)?;
        }
        ensure!(
            self.mesh_generation_revision() == preview.revision && !self.has_pending_edit(),
            "Document has changed"
        );
        if let Some((key, width, height)) = &preview.texture_identity {
            let mesh = self
                .mesh(&preview.target.id)
                .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
            let texture = self
                .textures
                .get(&mesh.texture_asset_id)
                .ok_or_else(|| anyhow::anyhow!("Source image was removed"))?;
            ensure!(
                texture.cache_key == *key && texture.width == *width && texture.height == *height,
                "Source image changed"
            );
        }
        let candidate = preview
            .plan
            .as_ref()
            .context("Missing generated candidate")?;
        let receipt = candidate.publish(&mut self.session)?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.refresh_textures()?;
            self.pristine_blank = None;
            self.consume_authoring_receipt(&receipt, None);
        }
        Ok(())
    }

    pub fn mesh_generation_revision(&self) -> u64 {
        self.projection_revision
    }
    /// The tool operates on one explicit mesh selection, using authored geometry.
    pub fn mesh_generation_target(&self) -> Result<ObjectRef> {
        let selection = &self.context().selections;
        ensure!(selection.len() == 1, "Select one mesh");
        let object = &selection[0];
        self.validate_mesh_generation_target(object)?;
        Ok(object.clone())
    }

    fn validate_mesh_generation_target(&self, object: &ObjectRef) -> Result<()> {
        self.validate_mesh_grid(
            object,
            MeshGridOptions {
                columns: 1,
                rows: 1,
            },
        )
        .or_else(|_| self.validate_mesh_alpha(object))
    }

    fn alpha_transform(&self, object: &ObjectRef) -> Result<TextureTransform> {
        let mesh = self
            .mesh(&object.id)
            .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
        let mut geometry = MeshGeometry {
            vertex_ids: mesh.vertex_ids,
            positions: mesh.base_positions,
            uvs: mesh.uvs,
            triangles: mesh.triangles,
            meshing: mesh.meshing,
        };
        TextureTransform::from_geometry(&geometry).or_else(|_| {
            // Non-affine authoring data has no global image-to-local map. The
            // generator works in source pixels; the shared plan supplies shapes.
            let texture = self
                .textures
                .get(&mesh.texture_asset_id)
                .ok_or_else(|| anyhow::anyhow!("Missing source texture"))?;
            geometry.positions = geometry
                .uvs
                .iter()
                .map(|uv| {
                    zipzi_core::Vec2::new(
                        uv.x * texture.width as f32,
                        (1. - uv.y) * texture.height as f32,
                    )
                })
                .collect();
            TextureTransform::from_geometry(&geometry)
        })
    }

    pub fn validate_mesh_alpha(&self, object: &ObjectRef) -> Result<()> {
        ensure!(object.kind == ObjectKind::Mesh, "Select one mesh");
        self.ensure_editable(std::slice::from_ref(object))?;
        zipzi_sdk::ManualMeshInspection::capture(&self.model(), &object.id, Default::default())?
            .check_rebuild()?;
        let mesh = self
            .mesh(&object.id)
            .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
        ensure!(
            self.textures.contains(&mesh.texture_asset_id),
            "Missing source texture"
        );
        self.model()
            .check_mesh_texture_ownership(&mesh)
            .map_err(|_| {
                anyhow::anyhow!(
                    "Alpha generation requires a dedicated source texture, not a shared atlas"
                )
            })?;
        self.alpha_transform(object)?;
        Ok(())
    }

    pub fn mesh_grid_requires_square(&self, object: &ObjectRef) -> bool {
        self.session
            .binding_for_mesh(&object.id)
            .is_some_and(|b| b.axes.iter().any(|a| !a.parameter_id.is_empty()))
            || self.session.blend_binding_ids().iter().any(|id| {
                self.session
                    .blend_binding(id)
                    .is_some_and(|b| b.target_id == object.id)
            })
    }

    pub fn validate_mesh_grid(&self, object: &ObjectRef, options: MeshGridOptions) -> Result<()> {
        options.validate()?;
        ensure!(object.kind == ObjectKind::Mesh, "Select one rectangle mesh");
        self.ensure_editable(std::slice::from_ref(object))?;
        let mesh = self
            .mesh(&object.id)
            .ok_or_else(|| anyhow::anyhow!("Mesh no longer exists"))?;
        // Let the SDK define supported corner ordering, UVs, diagonal and bounds.
        rectangle_grid_geometry(
            &MeshGeometry {
                vertex_ids: mesh.vertex_ids,
                positions: mesh.base_positions,
                uvs: mesh.uvs,
                triangles: mesh.triangles,
                meshing: mesh.meshing,
            },
            1,
            1,
        )?;
        ensure!(
            !self.mesh_grid_requires_square(object) || options.columns == options.rows,
            "Meshes with keyforms or BlendShapes require equal rows and columns"
        );
        Ok(())
    }

    pub fn generate_mesh_grid(
        &mut self,
        object: &ObjectRef,
        options: MeshGridOptions,
        expected_revision: u64,
    ) -> Result<()> {
        ensure!(
            self.mesh_generation_revision() == expected_revision && !self.has_pending_edit(),
            "Document has changed"
        );
        self.validate_mesh_grid(object, options)?;
        let expected = self.session.version();
        let receipt = self.session.remesh_rectangle_grid(
            &object.id,
            options.columns,
            options.rows,
            Some(expected),
        )?;
        if receipt.kind != zipzi_sdk::PublicationKind::Unchanged {
            self.pristine_blank = None;
            self.after_history(true);
        }
        Ok(())
    }
}
