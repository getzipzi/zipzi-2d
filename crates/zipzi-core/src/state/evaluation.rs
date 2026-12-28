use super::*;
use crate::evaluation::EvaluationModel;
use std::sync::{Mutex, OnceLock};
#[derive(Debug, Default)]
pub(super) struct StateReadCache {
    pub(super) motion_id_check: Mutex<Option<super::motions::MotionIdentityCheck>>,
    prepared: OnceLock<Result<crate::evaluation::PreparedEvaluation, Status>>,
    projection: OnceLock<Arc<SceneProjection>>,
    mesh_bindings: OnceLock<HashMap<String, String>>,
    scene_bindings: OnceLock<HashMap<String, Vec<String>>>,
    blend_bindings: OnceLock<HashMap<String, Vec<String>>>,
    part_offscreens: OnceLock<HashMap<String, String>>,
    pub(super) organization:
        OnceLock<Arc<crate::model_validation::organization::OrganizationIndex>>,
}
impl StateReadCache {
    pub(super) fn with_prepared_evaluation(
        &self,
        prepared: crate::evaluation::PreparedEvaluation,
    ) -> Self {
        Self {
            prepared: OnceLock::from(Ok(prepared)),
            projection: self.projection.clone(),
            ..Self::default()
        }
    }
}
impl DocumentState {
    pub(crate) fn blend_binding_ids_for_target(&self, target: &str) -> &[String] {
        let index = self.read_cache.blend_bindings.get_or_init(|| {
            let mut index = HashMap::<String, Vec<String>>::new();
            for id in self.blend_binding_order() {
                let binding = self.delta_rows(id).unwrap();
                index
                    .entry(binding.target.to_owned())
                    .or_default()
                    .push(id.clone());
            }
            index
        });
        index.get(target).map_or(&[], Vec::as_slice)
    }
    pub fn binding_for_mesh(&self, id: &str) -> Option<&MeshBinding> {
        self.binding(self.mesh_binding_id(id)?)
    }
    pub(super) fn mesh_binding_id(&self, id: &str) -> Option<&str> {
        let index = self.read_cache.mesh_bindings.get_or_init(|| {
            self.binding_order()
                .iter()
                .filter_map(|id| {
                    let crate::function::Target::MeshDomain { mesh_id } =
                        &self.mesh_shape(id)?.application.target
                    else {
                        return None;
                    };
                    Some((mesh_id.clone(), id.clone()))
                })
                .collect()
        });
        index.get(id).map(String::as_str)
    }
    pub fn scene_binding_ids(&self, id: &str) -> &[String] {
        let index = self.read_cache.scene_bindings.get_or_init(|| {
            let mut index = HashMap::<String, Vec<String>>::new();
            for binding in self.scene_binding_order() {
                let target = self.scene_function(binding).unwrap().layout().target;
                index
                    .entry(target.to_owned())
                    .or_default()
                    .push(binding.clone());
            }
            index
        });
        index.get(id).map_or(&[], Vec::as_slice)
    }
    pub fn bindings_for_scene(&self, id: &str) -> impl Iterator<Item = &SceneBinding> {
        self.scene_binding_ids(id)
            .iter()
            .filter_map(|b| self.scene_binding(b))
    }
    pub fn binding_for_property(
        &self,
        key: &crate::function::PropertyKey,
    ) -> Option<&SceneBinding> {
        let field = key.shape_field()?;
        self.bindings_for_scene(key.object()?).find(|b| {
            b.track.properties().is_some_and(|s| {
                s.ports.contains_key(field) && s.property(field).as_ref() == Some(key)
            })
        })
    }
    pub fn part_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.bindings_for_scene(id)
            .find(|v| matches!(v.track, SceneTrack::Part { .. }))
    }
    pub fn warp_binding(&self, id: &str) -> Option<&SceneBinding> {
        self.bindings_for_scene(id).find(|v| {
            v.track
                .properties()
                .is_some_and(|s| s.ports.contains_key(crate::function::WARP_POINTS))
        })
    }
    pub fn offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
        let index = self.read_cache.part_offscreens.get_or_init(|| {
            self.offscreen_order()
                .iter()
                .filter_map(|id| {
                    let o = self.offscreen(id)?;
                    Some((o.part_id.clone(), id.clone()))
                })
                .collect()
        });
        self.offscreen(index.get(id)?)
    }
    pub fn parent_offscreen_for_part(&self, id: &str) -> Option<&Offscreen> {
        let mut next = id;
        while let Some(p) = self.part(next) {
            if p.parent_id.is_empty() {
                break;
            }
            if let Some(o) = self.offscreen_for_part(&p.parent_id) {
                return Some(o);
            }
            next = &p.parent_id;
        }
        None
    }
    pub fn has_image_content(&self, id: &str) -> bool {
        self.asset(id)
            .is_some_and(|a| matches!(a.content, AssetContent::Image { .. }))
    }
    pub fn sorted_parts(&self) -> Vec<String> {
        self.content.model().sorted_parts()
    }
    pub fn sorted_transforms(&self) -> Vec<String> {
        self.content.model().sorted_transforms()
    }
    /// Parent-first global deformer indices for formats with a single mixed array.
    pub fn spatial_order(&self) -> Result<Vec<String>, Status> {
        use zipzi_eval::{GeometryNode, GeometryOrder};
        let bones = self.rig().map_or(&[][..], |r| r.bones.as_slice());
        let graph = GeometryOrder::from_model(
            bones.iter(),
            self.transform_order()
                .iter()
                .map(|id| self.transform(id).unwrap()),
        )?;
        Ok(graph
            .order()
            .iter()
            .map(|node| match *node {
                GeometryNode::Bone(i) => bones[i].id.clone(),
                GeometryNode::Warp(i) => self.transform_order()[i].clone(),
            })
            .collect())
    }
    pub(crate) fn shared_rig(&self) -> Option<&Arc<crate::skeleton::Skeleton>> {
        self.content.shared_rig()
    }
    pub fn prepared_rig(&self) -> Result<Option<&crate::skeleton::PreparedRig>, &Status> {
        self.prepared_evaluation().map(|p| p.rig.as_deref())
    }
    pub fn prepared_evaluation(&self) -> Result<&crate::evaluation::PreparedEvaluation, &Status> {
        self.read_cache
            .prepared
            .get_or_init(|| crate::evaluation::PreparedEvaluation::new(self))
            .as_ref()
    }
    pub fn scene_projection(&self) -> Arc<SceneProjection> {
        self.read_cache
            .projection
            .get_or_init(|| Arc::new(crate::evaluation::build_scene_projection(self)))
            .clone()
    }
}

impl DocumentState {
    /// Whether topology transfer must supply source data for skeletal channels.
    pub fn mesh_has_skeletal_topology(&self, id: &str) -> bool {
        self.content.mesh_has_skeletal_topology(id)
    }

    pub fn mesh_dependency_bytes(&self, id: &str) -> usize {
        super::cost::scene_payload(&self.content.model(), &[id.to_owned()].into())
    }
}

impl Content {
    pub(super) fn mesh_has_skeletal_topology(&self, id: &str) -> bool {
        let model = self.model();
        self.meshes
            .get(id)
            .is_some_and(|mesh| mesh.skinning.is_some() || mesh.sequence.is_some())
            || self
                .slot_member(id)
                .is_some_and(|(_, m)| model.member_has_animated_positions(m))
            || model
                .skeletal_motions()
                .any(|motion| motion.channels.deforms.contains_key(id))
    }
}

impl DocumentState {
    pub fn scene_export_omissions(&self) -> Vec<DisabledSceneItem> {
        let projection = self.scene_projection();
        // Empty geometry is representable in foreign scene formats (including
        // helper meshes used by Glue). Export readiness is stricter only for
        // missing configuration and consumers that depend on it.
        let pending: std::collections::HashSet<_> = projection
            .disabled
            .iter()
            .filter(|v| {
                matches!(
                    v.reason,
                    SceneDisabledReason::UnspecifiedReference
                        | SceneDisabledReason::MissingImageContent { .. }
                        | SceneDisabledReason::UnresolvedReference { .. }
                )
            })
            .map(|v| v.id.as_str())
            .collect();
        let mut out: Vec<_> = projection
            .disabled
            .iter()
            .filter(|v| v.chain.iter().any(|id| pending.contains(id.as_str())))
            .cloned()
            .collect();
        let omitted: std::collections::HashSet<_> = out.iter().map(|v| v.id.clone()).collect();
        for id in &projection.glues {
            let g = self.glue(id).unwrap();
            if let Some(source) = [&g.mesh_a_id, &g.mesh_b_id]
                .iter()
                .filter_map(|r| r.resolved_id())
                .find(|id| omitted.contains(*id))
            {
                out.push(DisabledSceneItem {
                    id: id.clone(),
                    usage: SceneUse::Glue,
                    reason: SceneDisabledReason::DependencyUnavailable {
                        object_id: source.into(),
                    },
                    chain: vec![id.clone(), source.into()],
                });
            }
        }
        out
    }
    pub fn binding_export_omissions(&self) -> Vec<BindingOmission> {
        self.content.model().binding_export_omissions()
    }
}

impl DocumentState {
    pub fn scene_payload_bytes(&self, ids: &[String]) -> usize {
        super::cost::scene_payload(&self.content.model(), &ids.iter().cloned().collect())
    }
    pub fn authoring_rest_projection(&self) -> Result<Self, Status> {
        let mut builder = self.builder();
        for id in self.blend_binding_order() {
            builder.remove_blend_binding(id)?;
        }
        for id in self.glue_order() {
            builder.remove_glue(id)?;
        }
        let mut hierarchy = builder.hierarchy_order().clone();
        hierarchy.glues.clear();
        builder.set_hierarchy_order(hierarchy)?;
        let mut editor = builder.editor_state().clone();
        editor
            .objects
            .retain(|id, _| builder.content.model().contains_id(id));
        builder.set_editor_state(editor)?;
        Ok(builder.freeze()?.state)
    }
}

impl DocumentState {
    pub fn available_binding_export(&self) -> Result<Self, Status> {
        let mut b = self.builder();
        for id in self.binding_order() {
            let mut value = self.binding(id).unwrap().clone();
            value.axes.retain(|a| !a.parameter_id.is_empty());
            if value.axes.is_empty() {
                b.remove_binding(id)?;
            } else {
                b.replace_binding(value)?;
            }
        }
        for id in self.scene_binding_order() {
            let mut value = self.scene_binding(id).unwrap().clone();
            value.axes.retain(|a| !a.parameter_id.is_empty());
            if value.axes.is_empty() {
                b.remove_scene_binding(id)?;
            } else {
                b.replace_scene_binding(value)?;
            }
        }
        for id in self.glue_order() {
            let mut g = self.glue(id).unwrap().clone();
            if let Some(binding) = &mut g.binding {
                binding.axes.retain(|a| !a.parameter_id.is_empty());
                if binding.axes.is_empty() {
                    g.binding = None;
                }
            }
            b.replace_glue(g)?;
        }
        let model = self.content.model();
        for id in self.blend_binding_order() {
            if !model.blend_binding_active(self.blend_binding(id).unwrap()) {
                b.remove_blend_binding(id)?;
            }
        }
        for id in self.blend_key_table_order() {
            if self.blend_key_table(id).unwrap().parameter_id.is_empty() {
                b.remove_blend_key_table(id)?;
            }
        }
        for id in self.blend_constraint_order() {
            if self.blend_constraint(id).unwrap().parameter_id.is_empty() {
                b.remove_blend_constraint(id)?;
            }
        }
        let mut editor = b.editor_state().clone();
        editor
            .objects
            .retain(|id, _| b.content.model().contains_id(id));
        b.set_editor_state(editor)?;
        Ok(b.freeze()?.state)
    }
}
