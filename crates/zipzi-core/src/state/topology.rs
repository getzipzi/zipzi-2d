use super::*;
use crate::evaluation::EvaluationModel;
use crate::function::{Column, FunctionDef, PropertyKey, CHARACTER_INSTANCE};
use crate::model_validation::mesh_topology::MeshTopologyChanges;
use crate::{BlendShapeTargetKind, VertexId};
use std::collections::HashSet;

/// Inputs for a single topology transfer, borrowed from the current workspace.
/// Glue and blend bindings keep document order, including inactive bindings.
#[derive(Debug, Clone)]
pub struct MeshTransferSource<'a> {
    pub mesh: &'a Mesh,
    pub binding: Option<&'a MeshBinding>,
    pub blends: Vec<&'a BlendShapeBinding>,
    pub glues: Vec<&'a Glue>,
    pub skeletal: bool,
    pub sampled_geometry: bool,
    pub non_affine_parent: bool,
    pub dependency_bytes: usize,
}

fn targets_geometry(app: &crate::function::Application, id: &str) -> bool {
    matches!(app.target.property_key(), Some(PropertyKey::MeshGeometry { mesh }) if mesh == id)
}

impl Content {
    fn sampled_geometry(&self, id: &str) -> bool {
        self.function_wiring
            .roots
            .get(CHARACTER_INSTANCE)
            .is_some_and(|root| root.applications.values().any(|a| targets_geometry(a, id)))
    }

    fn mesh_transfer_source(&self, id: &str) -> Result<MeshTransferSource<'_>, Status> {
        let mesh = self.meshes.get(id).ok_or_else(|| {
            Status::error("MISSING_MESH", format!("Mesh no longer exists [{id}]"))
        })?;
        // Even a rigid parent can have a nonlinear ancestor.
        let mut parent = mesh.parent_id.as_ref();
        let mut seen = HashSet::new();
        let mut non_affine_parent = false;
        while let Some(node) = parent.filter(|p| seen.insert(p.as_str())) {
            match node {
                crate::SpaceParentId::Bone(id) => {
                    parent = self.bones.get(id).and_then(|r| r.bone.parent_id.as_ref())
                }
                crate::SpaceParentId::Warp(_) => {
                    non_affine_parent = true;
                    break;
                }
            }
        }
        Ok(MeshTransferSource {
            mesh,
            binding: self
                .bindings
                .ordered()
                .find(|b| b.mesh_id == id)
                .map(std::ops::Deref::deref),
            blends: self
                .blend_bindings
                .ordered()
                .filter(|b| b.target_id == id)
                .map(std::ops::Deref::deref)
                .collect(),
            glues: self
                .glues
                .ordered()
                .filter(|g| g.mesh_a_id == id || g.mesh_b_id == id)
                .map(std::ops::Deref::deref)
                .collect(),
            skeletal: self.mesh_has_skeletal_topology(id),
            sampled_geometry: self.sampled_geometry(id),
            non_affine_parent,
            dependency_bytes: scene_payload(&self.model(), &HashSet::from([id.to_owned()])),
        })
    }
}

impl DocumentState {
    pub fn mesh_transfer_source(&self, id: &str) -> Result<MeshTransferSource<'_>, Status> {
        self.content.mesh_transfer_source(id)
    }
}

impl DocumentBuilder {
    pub fn mesh_transfer_source(&self, id: &str) -> Result<MeshTransferSource<'_>, Status> {
        self.content.mesh_transfer_source(id)
    }

    pub fn replace_mesh_topology(
        &mut self,
        mesh: Mesh,
        binding: Option<MeshBinding>,
        blend_bindings: Vec<BlendShapeBinding>,
        glues: Vec<Glue>,
        vertex_mapping: HashMap<VertexId, Option<VertexId>>,
    ) -> Result<(), Status> {
        self.replace_mesh_topology_with_sources(
            mesh,
            binding,
            blend_bindings,
            glues,
            MeshTopologyTransfer {
                mapping: vertex_mapping,
                ..Default::default()
            },
            Default::default(),
            &Default::default(),
            &mut Default::default(),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn replace_mesh_topology_with_sources(
        &mut self,
        mesh: Mesh,
        binding: Option<MeshBinding>,
        blend_bindings: Vec<BlendShapeBinding>,
        glues: Vec<Glue>,
        transfer: MeshTopologyTransfer,
        limits: ConversionLimits,
        control: &ConversionControl,
        work: &mut ConversionWork,
    ) -> Result<(), Status> {
        self.write(|this| {
            let mut candidate_cost = *work;
            this.stage_mesh_topology_with_sources(
                mesh,
                binding,
                blend_bindings,
                glues,
                transfer,
                limits,
                control,
                &mut candidate_cost,
            )?;
            this.validate_candidate()?;
            control.check()?;
            *work = candidate_cost;
            Ok(())
        })
    }

    /// Install a transfer in an enclosing SDK batch. Its publication boundary
    /// validates the complete candidate, including all preceding transfers.
    #[allow(clippy::too_many_arguments)]
    pub fn stage_mesh_topology_with_sources(
        &mut self,
        mesh: Mesh,
        binding: Option<MeshBinding>,
        blend_bindings: Vec<BlendShapeBinding>,
        glues: Vec<Glue>,
        transfer: MeshTopologyTransfer,
        limits: ConversionLimits,
        control: &ConversionControl,
        work: &mut ConversionWork,
    ) -> Result<(), Status> {
        self.write(|this| {
            this.validate_attachment_layouts()?;
            let model = this.content.model();
            model.authoring_unlocked(&mesh.id)?;
            model.authoring_unlocked(&mesh.part_id)?;
            let Some(previous) = model.get_mesh(&mesh.id) else {
                return Err(Status::error("MISSING_MESH", &mesh.id));
            };
            if model.binding_for_mesh(&mesh.id).map(|b| b.id.as_str())
                != binding.as_ref().map(|b| b.id.as_str())
                || binding.as_ref().is_some_and(|b| b.mesh_id != mesh.id)
            {
                return Err(Status::error(
                    "INVALID_BINDING",
                    "Supply the existing ordinary binding",
                ));
            }
            let expected_blends: HashSet<_> = model
                .content
                .blend_bindings
                .values()
                .filter(|b| b.target_id == mesh.id)
                .map(|b| b.id.clone())
                .collect();
            let expected_glues: HashSet<_> = model
                .glues_for_mesh(&mesh.id)
                .iter()
                .map(|g| g.id.clone())
                .collect();
            if blend_bindings
                .iter()
                .map(|b| b.id.clone())
                .collect::<HashSet<_>>()
                != expected_blends
                || blend_bindings.len() != expected_blends.len()
                || blend_bindings
                    .iter()
                    .any(|b| b.target_id != mesh.id || b.target_kind != BlendShapeTargetKind::Mesh)
                || glues.iter().map(|g| g.id.clone()).collect::<HashSet<_>>() != expected_glues
                || glues.len() != expected_glues.len()
            {
                return Err(Status::error("INCOMPLETE_DEPENDENCIES", &mesh.id));
            }
            // Carrying an equal dependency through a complete replacement is a read,
            // not a write. Prove field equality here, never trust a caller flag.
            let changed_dependencies: Vec<_> = binding
                .iter()
                .filter(|b| model.get_binding(&b.id) != Some(*b))
                .map(|b| b.id.clone())
                .chain(
                    blend_bindings
                        .iter()
                        .filter(|b| model.get_blend_binding(&b.id) != Some(*b))
                        .map(|b| b.id.clone()),
                )
                .chain(
                    glues
                        .iter()
                        .filter(|g| model.get_glue(&g.id) != Some(*g))
                        .map(|g| g.id.clone()),
                )
                .collect();
            for id in &changed_dependencies {
                if let Err(status) = model.authoring_unlocked(id) {
                    return Err(status);
                }
            }

            let payload = crate::state::scene_payload(&model, &HashSet::from([mesh.id.clone()]));
            let mut cost = limits
                .check_conversion(work.sample_combinations, work.payload_bytes.max(payload))?;
            let changes = model
                .plan_mesh_topology(previous, mesh, &transfer, false, limits, &mut cost, control)?;
            this.install_mesh_topology(changes)?;
            if let Some(mut binding) = binding.filter(|b| changed_dependencies.contains(&b.id)) {
                this.canonicalize_binding(&mut binding)?;
                this.replace_binding(binding)?;
            }
            for binding in blend_bindings {
                this.replace_blend_binding(binding)?;
            }
            for glue in glues {
                this.replace_glue(glue)?;
            }
            control.check()?;
            *work = cost;
            Ok(())
        })
    }
}

impl DocumentBuilder {
    pub(super) fn install_mesh_topology(
        &mut self,
        changes: MeshTopologyChanges,
    ) -> Result<(), Status> {
        let id = changes.mesh.id.clone();
        if let Some((transfer, remove)) = changes.transfer {
            if self.content.sampled_geometry(&id) {
                let snapshot = self.preview()?;
                let program = snapshot.function_program().unwrap();
                let readers = program.output_readers();
                let mut ports = Vec::new();
                for app in snapshot
                    .function_applications(CHARACTER_INSTANCE)
                    .filter(|a| targets_geometry(a, &id))
                {
                    let (definition, port) =
                        program.output_leaf(CHARACTER_INSTANCE, &app.output_id)?;
                    if snapshot.mesh_shape_for_target(&id).is_some_and(|s| {
                        s.call.function_id == definition
                            && s.ports
                                .0
                                .get(crate::function::POSITIONS)
                                .is_some_and(|p| p == port)
                    }) {
                        continue;
                    }
                    if !readers.private_to(definition, port, CHARACTER_INSTANCE, &app.id) {
                        return Err(Status::error("SHARED_FUNCTION_SOURCE", &app.id));
                    }
                    ports.push((definition, port, &app.id));
                }
                self.edit_functions(|graph, _| {
                    for (definition, port, app) in ports {
                        let Some(FunctionDef::Table(t)) = graph.functions.get_mut(definition)
                        else {
                            return Err(Status::error("MISSING_FUNCTION", definition));
                        };
                        match t.outputs.get_mut(port) {
                            Some(Column::Positions { vertex_ids, values }) => {
                                crate::model_validation::mesh_topology::transfer_positions(
                                    snapshot.mesh(&id).unwrap(),
                                    &changes.mesh,
                                    &transfer,
                                    Arc::make_mut(values).as_mut_slice(),
                                )?;
                                *vertex_ids = Arc::new(changes.mesh.vertex_ids.clone());
                            }
                            Some(Column::VertexOffsets { values }) => {
                                for cell in Arc::make_mut(values) {
                                    *cell = Arc::new(
                                        crate::model_validation::mesh_topology::transfer_offsets(
                                            app, cell, &transfer, remove,
                                        )?,
                                    );
                                }
                            }
                            _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", app)),
                        }
                    }
                    Ok(())
                })?;
            }
        }
        self.replace_mesh(changes.mesh)?;
        self.remapped_mesh_layouts
            .insert(id.clone(), self.content.meshes.shared_map()[&id].clone());
        for motion in changes.motions {
            self.replace_motion(motion)?;
        }
        Ok(())
    }

    /// Packed animation and sequence arrays require an explicit topology transfer
    /// if their layout changes. Compare against the last transferred layout in
    /// this draft so a later raw Mesh write cannot bypass that requirement.
    pub(super) fn validate_attachment_layouts(&self) -> Result<(), Status> {
        let model = self.content.model();
        for id in self.mesh_order() {
            let Some((old, new)) = self
                .remapped_mesh_layouts
                .get(id)
                .map(Arc::as_ref)
                .or_else(|| self.base.mesh(id))
                .zip(self.mesh(id))
            else {
                continue;
            };
            if old.vertex_ids == new.vertex_ids && old.skinning == new.skinning {
                continue;
            }
            let packed = self
                .slot_member(id)
                .is_some_and(|(_, member)| model.member_has_animated_positions(member));
            let sequence = new.sequence.is_some();
            if (packed || sequence) && old.vertex_ids != new.vertex_ids {
                return Err(Status::error("ATTACHMENT_TOPOLOGY_IN_USE", id));
            }
            if packed && old.skinning != new.skinning {
                if old
                    .skinning
                    .as_deref()
                    .map(crate::skeleton::MeshSkinning::packed_layout)
                    != new
                        .skinning
                        .as_deref()
                        .map(crate::skeleton::MeshSkinning::packed_layout)
                {
                    return Err(Status::error("ATTACHMENT_INFLUENCE_LAYOUT_IN_USE", id));
                }
            }
        }
        Ok(())
    }
}
