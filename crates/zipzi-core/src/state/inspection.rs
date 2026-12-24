//! Immutable native inspection projections; identities remain stable domain IDs.
use super::*;
impl DocumentState {
    /// A texture edit also affects every sequence frame that samples this image.
    pub fn check_mesh_texture_ownership(&self, mesh: &Mesh) -> Result<(), Status> {
        let shared = self
            .mesh_order()
            .iter()
            .filter(|id| *id != &mesh.id)
            .any(|id| {
                self.mesh(id)
                    .is_some_and(|other| other.texture_asset_id == mesh.texture_asset_id)
            })
            || self
                .mesh_order()
                .iter()
                .filter(|id| *id != &mesh.id)
                .any(|id| {
                    self.mesh_sequence(id).is_some_and(|s| {
                        s.frames
                            .iter()
                            .any(|f| mesh.texture_asset_id.resolved_id() == Some(&f.asset))
                    })
                });
        if shared {
            return Err(Status::error(
                "SHARED_TEXTURE",
                "Mesh Edit requires an independent source image",
            ));
        }
        Ok(())
    }

    pub fn parameter_group_for(&self, id: &str) -> Option<&str> {
        self.display_info().parameters.iter().flatten()
            .find(|entry| matches!(entry, CdiParameterEntry::Resolved { parameter_id, .. } if parameter_id == id))
            .and_then(|entry| entry.group_id())
    }
    pub fn motion_group(&self, id: &str) -> Option<&MotionGroup> {
        self.motion_groups().iter().find(|g| g.id == id)
    }
    /// Find an authored curve or skeletal track and its owning clip.
    pub fn motion_track(&self, id: &str) -> Option<(&MotionClipView, MotionTrackView<'_>)> {
        self.motion_order()
            .iter()
            .filter_map(|id| self.motion(id))
            .find_map(|clip| {
                clip.all_tracks()
                    .find(|track| track.id() == id)
                    .map(|track| (clip, track))
            })
    }
    /// Find an authored key together with its owning track and clip.
    pub fn motion_key(
        &self,
        id: &str,
    ) -> Option<(&MotionClipView, MotionTrackView<'_>, MotionKeyView<'_>)> {
        self.motion_order()
            .iter()
            .filter_map(|id| self.motion(id))
            .find_map(|clip| {
                clip.all_tracks().find_map(|track| {
                    track
                        .keys()
                        .find(|key| key.id == id)
                        .map(|key| (clip, track, key))
                })
            })
    }
    pub fn parameter_group(&self, id: &str) -> Option<&CdiParameterGroup> {
        self.display_info()
            .parameter_groups
            .iter()
            .flatten()
            .find(|g| g.id == id)
    }
    pub fn pose_group(&self, id: &str) -> Option<&PoseGroup> {
        self.pose().as_deref()?.groups.iter().find(|g| g.id == id)
    }
    pub fn pose_entry(&self, id: &str) -> Option<(&PoseGroup, &PoseEntry)> {
        self.pose()
            .as_deref()?
            .groups
            .iter()
            .find_map(|g| g.entries.iter().find(|e| e.id == id).map(|e| (g, e)))
    }
    pub fn pose_link(&self, id: &str) -> Option<(&PoseEntry, &PoseLink)> {
        self.pose()
            .as_deref()?
            .groups
            .iter()
            .flat_map(|g| &g.entries)
            .find_map(|e| {
                e.links
                    .iter()
                    .flatten()
                    .find(|l| l.id == id)
                    .map(|l| (e, l))
            })
    }
    pub fn model_parameter_group(&self, id: &str) -> Option<&ModelParameterGroup> {
        self.model3_settings()
            .groups
            .iter()
            .flatten()
            .find(|g| g.id == id)
    }
    pub fn model_hit_area(&self, id: &str) -> Option<&ModelHitArea> {
        self.model3_settings()
            .hit_areas
            .iter()
            .flatten()
            .find(|g| g.id == id)
    }
    pub fn physics_group(&self, id: &str) -> Option<&PhysicsSetting> {
        self.physics()
            .as_deref()?
            .data
            .settings
            .iter()
            .find(|group| group.id == id)
            .map(AsRef::as_ref)
    }
    pub fn physics_input(&self, id: &str) -> Option<(&PhysicsSetting, &PhysicsInput)> {
        self.physics()
            .as_deref()?
            .data
            .settings
            .iter()
            .find_map(|group| {
                group
                    .inputs
                    .iter()
                    .find(|input| input.id == id)
                    .map(|input| (group.as_ref(), input))
            })
    }
    pub fn physics_output(&self, id: &str) -> Option<(&PhysicsSetting, &PhysicsOutput)> {
        self.physics()
            .as_deref()?
            .data
            .settings
            .iter()
            .find_map(|group| {
                group
                    .outputs
                    .iter()
                    .find(|output| output.id == id)
                    .map(|output| (group.as_ref(), output))
            })
    }
    pub fn organization_owner(&self, id: &str) -> Option<&str> {
        self.organization_index().owner(id)
    }
    pub fn scene_deformer_parent(&self, id: &str) -> Option<&str> {
        self.mesh(id)
            .map(|mesh| mesh.parent())
            .or_else(|| self.transform(id).map(Transform::parent))
    }
    fn scene_space_parent(&self, id: &str) -> Result<Option<&crate::SpaceParentId>, Status> {
        self.mesh(id)
            .map(|m| m.parent_id.as_ref())
            .or_else(|| self.transform(id).map(|t| t.parent_id.as_ref()))
            .ok_or_else(|| Status::error("MISSING_SCENE_OBJECT", id))
    }

    /// Row-major grid point bindings on a Warp or vertex bindings on a Mesh.
    pub fn geometry_skinning(&self, id: &str) -> Option<&crate::skeleton::MeshSkinning> {
        self.mesh(id)
            .and_then(|m| m.skinning.as_deref())
            .or_else(|| {
                self.transform(id)?
                    .warp_skinning
                    .as_ref()
                    .map(|s| &s.binding)
            })
    }

    /// Meshes and warps whose geometry depends on native bone transforms.
    pub fn bone_driven_geometry(&self) -> impl Iterator<Item = &str> {
        self.mesh_order()
            .iter()
            .filter(|id| {
                self.mesh(id).is_some_and(|m| {
                    m.skinning.is_some()
                        || matches!(m.parent_id, Some(crate::SpaceParentId::Bone(_)))
                })
            })
            .chain(self.transform_order().iter().filter(|id| {
                self.transform(id).is_some_and(|t| {
                    t.warp_skinning.is_some()
                        || matches!(t.parent_id, Some(crate::SpaceParentId::Bone(_)))
                })
            }))
            .map(String::as_str)
    }

    /// Authoring positions of a Mesh or Warp are expressed in its parent's space.
    pub fn geometry_space(
        &self,
        id: &str,
    ) -> Result<zipzi_contract::authoring::GeometrySpace, Status> {
        use crate::evaluation::EvaluationModel;
        use zipzi_contract::authoring::GeometrySpace;
        let parent = self.scene_space_parent(id)?;
        let space = self.geometry_parent_space(parent)?;
        let id = parent.map_or("", crate::SpaceParentId::as_str);
        Ok(match space {
            crate::CoordinateSpace::Model => GeometrySpace::Model,
            crate::CoordinateSpace::WarpParameter => GeometrySpace::WarpParameter(id.to_owned()),
            crate::CoordinateSpace::RotationLocal => GeometrySpace::RotationLocal(id.to_owned()),
            crate::CoordinateSpace::BoneLocal => GeometrySpace::BoneLocal(id.to_owned()),
        })
    }
    pub fn check_parameter_runtime_id(
        &self,
        except: Option<&str>,
        runtime_id: &str,
    ) -> Result<(), Status> {
        self.content
            .model()
            .check_parameter_runtime_id(except, runtime_id)
    }
    pub fn validate_offscreen(&self, offscreen: &Offscreen) -> Status {
        self.content.model().validate_offscreen(offscreen)
    }
    pub fn validate_physics_patch(&self, patch: &PhysicsPatch) -> Status {
        self.content.model().validate_physics_patch(patch)
    }
    pub fn organization_subtree_unlocked(&self, ids: &[String]) -> Result<(), Status> {
        self.content.model().organization_subtree_unlocked(ids)
    }
    pub fn binding_identities(&self) -> Vec<crate::document::BindingIdentity> {
        self.content.model().binding_identities().to_vec()
    }
    pub fn binding_identity(&self, id: &str) -> Option<crate::document::BindingIdentity> {
        self.content.model().binding_identity(id).cloned()
    }
    pub fn reference_identity(&self, id: &str) -> Option<crate::document::ReferenceIdentity> {
        self.content.model().reference_identity(id).cloned()
    }
    pub fn blend_binding_active(&self, binding: &BlendShapeBinding) -> bool {
        self.content.model().blend_binding_active(binding)
    }
    pub fn blend_bindings_for_target<'a>(
        &'a self,
        id: &str,
    ) -> impl Iterator<Item = &'a BlendShapeBinding> {
        self.blend_binding_ids_for_target(id)
            .iter()
            .map(|key| self.blend_binding(key).unwrap())
    }
    pub fn glues_for_mesh<'a>(&'a self, id: &str) -> Vec<&'a Glue> {
        self.glue_order()
            .iter()
            .filter_map(|key| self.glue(key))
            .filter(|glue| glue.mesh_a_id == id || glue.mesh_b_id == id)
            .collect()
    }
}

impl DocumentState {
    pub fn glue_pair(&self, id: &str) -> Option<&crate::GlueVertexPair> {
        self.glue_order()
            .iter()
            .filter_map(|owner| self.glue(owner))
            .flat_map(|g| &g.pairs)
            .find(|pair| pair.id == id)
    }
    pub fn glue_pair_owner(&self, id: &str) -> Option<&str> {
        self.glue_order()
            .iter()
            .filter_map(|owner| self.glue(owner))
            .find(|g| g.pairs.iter().any(|pair| pair.id == id))
            .map(|g| g.id.as_str())
    }
}
