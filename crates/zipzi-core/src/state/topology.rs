use super::*;
use crate::evaluation::EvaluationModel;
use crate::model_validation::mesh_topology::MeshTopologyChanges;
use crate::{BlendShapeTargetKind, VertexId};
use std::collections::HashSet;
impl DocumentBuilder {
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
            if let Some(mut binding) = binding {
                this.canonicalize_binding(&mut binding)?;
                this.replace_binding(binding)?;
            }
            for binding in blend_bindings {
                this.replace_blend_binding(binding)?;
            }
            for glue in glues {
                this.replace_glue(glue)?;
            }
            this.validate_candidate()?;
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
        self.replace_mesh(changes.mesh)?;
        self.remapped_mesh_layouts
            .insert(id.clone(), self.content.meshes.shared_map()[&id].clone());
        for motion in changes.motions {
            self.replace_motion(motion)?;
        }
        if let Some((attachment, sequence)) = changes.sequence {
            let rig = Arc::make_mut(self.content.rig.as_mut().expect("sequence has a rig"));
            Arc::make_mut(&mut rig.sequences).insert(attachment, sequence);
            self.roots_touched.insert(RootDomain::Rig);
            self.content.invalidate_rig_projection();
        }
        Ok(())
    }

    /// Packed animation and sequence arrays require an explicit topology transfer
    /// if their layout changes. Compare against the last transferred layout in
    /// this draft so a later raw Mesh write cannot bypass that requirement.
    pub(super) fn validate_attachment_layouts(&self) -> Result<(), Status> {
        let model = self.content.model();
        if let Some(rig) = model.rig() {
            for attachment in rig
                .attachments
                .iter()
                .filter(|attachment| !attachment.mesh_id.is_empty())
            {
                let id = &attachment.mesh_id;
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
                let packed = model.attachment_has_animated_positions(rig, attachment);
                let sequence = rig.sequences.contains_key(&attachment.id);
                if (packed || sequence) && old.vertex_ids != new.vertex_ids {
                    return Err(Status::error("ATTACHMENT_TOPOLOGY_IN_USE", id));
                }
                if packed && old.skinning != new.skinning {
                    let order = |binding: Option<&crate::skeleton::MeshSkinning>| {
                        binding.map(|binding| {
                            binding
                                .vertices
                                .iter()
                                .map(|vertex| {
                                    (
                                        vertex.vertex_id,
                                        vertex
                                            .influences
                                            .iter()
                                            .map(|influence| {
                                                (influence.id, influence.bind.bone_id.clone())
                                            })
                                            .collect::<Vec<_>>(),
                                    )
                                })
                                .collect::<BTreeMap<_, _>>()
                        })
                    };
                    if order(old.skinning.as_deref()) != order(new.skinning.as_deref()) {
                        return Err(Status::error("ATTACHMENT_INFLUENCE_LAYOUT_IN_USE", id));
                    }
                }
            }
        }
        Ok(())
    }
}
