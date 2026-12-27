//! Immutable capability queries use stable IDs in this captured content. They
//! retain no handles, epochs or mutable Session authority. Commands revalidate
//! domain rules inside the Draft that actually publishes.
use super::*;
use zipzi_contract::authoring::*;
mod animation;
mod collections;

fn lock_state(locked: bool) -> CapabilityState {
    if locked {
        CapabilityState::Unavailable {
            code: "OBJECT_LOCKED",
        }
    } else {
        CapabilityState::Available
    }
}

impl DocumentState {
    /// Check a typed stable selector in this captured state; no runtime handle
    /// allocation or Session lifetime is involved.
    pub fn contains_object(&self, kind: ObjectKind, id: &str) -> bool {
        let doc = self.content.model();
        match kind {
            ObjectKind::Asset => self.asset(id).is_some(),
            ObjectKind::Mesh => doc.get_mesh(id).is_some(),
            ObjectKind::Parameter => doc.get_parameter(id).is_some(),
            ObjectKind::MeshBinding => doc.get_binding(id).is_some(),
            ObjectKind::Part => doc.get_part(id).is_some(),
            ObjectKind::Transform => doc.get_transform(id).is_some(),
            ObjectKind::Bone => self.bone(id).is_some(),
            ObjectKind::Slot => self.slot(id).is_some(),
            ObjectKind::Skin => self.skin(id).is_some(),
            ObjectKind::ControlShape => self.control_shape(id).is_some(),
            ObjectKind::SkeletalConstraint => self.skeletal_constraint(id).is_some(),
            ObjectKind::SceneBinding => doc.get_scene_binding(id).is_some(),
            ObjectKind::BlendKeyTable => doc.get_blend_key_table(id).is_some(),
            ObjectKind::BlendConstraint => doc.get_blend_constraint(id).is_some(),
            ObjectKind::BlendBinding => doc.get_blend_binding(id).is_some(),
            ObjectKind::Glue => doc.get_glue(id).is_some(),
            ObjectKind::Offscreen => doc.get_offscreen(id).is_some(),
            ObjectKind::Expression => doc.get_expression(id).is_some(),
            ObjectKind::Motion => doc.get_motion(id).is_some(),

            ObjectKind::BindingAxis => doc
                .binding_identity(id)
                .is_some_and(|i| i.kind == crate::document::BindingIdentityKind::Axis),
            ObjectKind::BindingSample => doc
                .binding_identity(id)
                .is_some_and(|i| i.kind == crate::document::BindingIdentityKind::Sample),
            ObjectKind::GlueVertexPair => doc.get_glue_pair(id).is_some(),
            ObjectKind::DrawOrderGroup => doc.drawing_group_owners().iter().any(|owner| {
                if owner.is_empty() {
                    doc.id() == id
                } else {
                    owner == id
                }
            }),
            ObjectKind::CdiParameterGroup => doc
                .display_info()
                .parameter_groups
                .as_ref()
                .is_some_and(|groups| groups.iter().any(|group| group.id == id)),
            ObjectKind::ModelParameterGroup
            | ObjectKind::ModelParameterMember
            | ObjectKind::ModelHitArea
            | ObjectKind::CdiCombinedMember => doc
                .reference_identity(id)
                .is_some_and(|identity| reference_kind(&identity.kind) == kind),
            ObjectKind::CdiCombinedSet => doc
                .display_info()
                .combined_parameters
                .as_ref()
                .is_some_and(|sets| sets.iter().any(|set| set.id == id)),
            ObjectKind::ExpressionEntry => doc.get_expression_entry(id).is_some(),
            ObjectKind::MotionGroup => doc.get_motion_group(id).is_some(),
            ObjectKind::MotionRegistration => doc.get_motion_registration(id).is_some(),
            ObjectKind::MotionTrack => self.motion_track(id).is_some(),
            ObjectKind::MotionKey => self.motion_key(id).is_some(),
            ObjectKind::MotionEvent => doc.get_motion_event(id).is_some(),
            ObjectKind::Attachment => doc.get_attachment(id).is_some(),
            ObjectKind::Pose => doc.pose().is_some_and(|pose| pose.id == id),
            ObjectKind::PoseGroup => doc.get_pose_group(id).is_some(),
            ObjectKind::PoseEntry => doc.get_pose_entry(id).is_some(),
            ObjectKind::PoseLink => doc.get_pose_link(id).is_some(),
            ObjectKind::PhysicsGroup => doc.get_physics_group(id).is_some(),
            ObjectKind::PhysicsInput => doc.get_physics_input(id).is_some(),
            ObjectKind::PhysicsOutput => doc.get_physics_output(id).is_some(),
            ObjectKind::PhysicsNode => doc.get_physics_node(id).is_some(),
            ObjectKind::Physics => doc.physics().is_some_and(|physics| physics.id == id),
        }
    }
    pub fn require_object(&self, kind: ObjectKind, id: &str) -> Result<(), Status> {
        if self.contains_object(kind, id) {
            Ok(())
        } else {
            Err(Status::error("MISSING_OBJECT", id))
        }
    }
    pub fn binding_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<BindingCapabilities, Status> {
        use zipzi_contract::authoring::{CapabilityState as C, ObjectKind as K};
        self.require_object(kind, id)?;
        let d = self.content.model();
        if !matches!(
            kind,
            K::MeshBinding
                | K::SceneBinding
                | K::Glue
                | K::BlendKeyTable
                | K::BlendConstraint
                | K::BlendBinding
                | K::BindingAxis
                | K::BindingSample
        ) {
            return Err(Status::error(
                "WRONG_OBJECT_KIND",
                "Expected a binding, axis, or sample",
            ));
        }
        let editable = lock_state(d.authoring_unlocked(id).is_err());
        let identity = d.binding_identity(id);
        let owner = identity.as_ref().map_or(id, |i| i.owner.as_str());
        let axes = d
            .get_binding(owner)
            .map(|b| b.axes.as_slice())
            .or_else(|| d.get_scene_binding(owner).map(|b| b.axes.as_slice()))
            .or_else(|| {
                d.get_glue(owner)
                    .and_then(|g| g.binding.as_ref())
                    .map(|b| b.axes.as_slice())
            });
        let pending_axis = identity.as_ref().is_some_and(|identity| {
            let axis = identity.axis.as_deref().unwrap_or(&identity.id);
            axes.is_some_and(|axes| {
                axes.iter()
                    .any(|a| a.id == axis && a.parameter_id.is_empty())
            })
        });
        let pending = pending_axis
            || d.get_blend_binding(owner)
                .is_some_and(|b| !d.blend_binding_active(b))
            || axes.is_some_and(|axes| axes.iter().all(|axis| axis.parameter_id.is_empty()))
            || d.get_blend_key_table(owner)
                .is_some_and(|t| t.parameter_id.is_empty())
            || d.get_blend_constraint(owner)
                .is_some_and(|c| c.parameter_id.is_empty());
        let preview = if pending {
            C::Unavailable {
                code: "NEEDS_CONFIGURATION",
            }
        } else {
            C::Available
        };
        Ok(BindingCapabilities {
            inspect: C::Available,
            patch: editable.clone(),
            create_child: if matches!(kind, K::BindingSample | K::BlendBinding) {
                C::Unsupported {
                    code: "SAMPLES_OWNED_BY_GRID_OR_TABLE",
                }
            } else {
                editable.clone()
            },
            reorder: if kind == K::BindingSample {
                C::Unsupported {
                    code: "SEMANTIC_KEY_ORDER",
                }
            } else {
                editable.clone()
            },
            delete: editable.clone(),
            repair: editable,
            preview,
        })
    }
    pub fn scene_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<SceneCapabilities, Status> {
        self.require_object(kind, id)?;
        let d = self.content.model();
        let role = kind == ObjectKind::DrawOrderGroup;
        let supported = role || scene_kind(&d, id) == Some(kind);
        let root = role && id == d.id();
        let state = if !supported {
            CapabilityState::Unsupported {
                code: "WRONG_OBJECT_KIND",
            }
        } else if if role {
            d.drawing_group_unlocked(if root { "" } else { id })
                .is_err()
        } else {
            d.scene_lifecycle_unlocked(&[id.into()], SceneCopyScope::Selected)
                .is_err()
        } {
            CapabilityState::Unavailable {
                code: "OBJECT_LOCKED",
            }
        } else {
            CapabilityState::Available
        };
        let container = matches!(kind, ObjectKind::Mesh | ObjectKind::Transform);
        let delete = if root {
            CapabilityState::Unsupported {
                code: "SYSTEM_DRAWING_ROOT",
            }
        } else if role && d.offscreen_for_part(id).is_some() {
            CapabilityState::Unavailable {
                code: "DRAWING_GROUP_HAS_OFFSCREEN",
            }
        } else {
            state.clone()
        };
        Ok(SceneCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            move_object: state.clone(),
            reparent: if container {
                state.clone()
            } else {
                CapabilityState::Unsupported {
                    code: "NO_DEFORMATION_PARENT",
                }
            },
            reorder: state.clone(),
            duplicate: state.clone(),
            delete: delete.clone(),
            dissolve: if role {
                delete
            } else {
                CapabilityState::Unsupported {
                    code: "NOT_DRAWING_GROUP",
                }
            },
        })
    }
    pub fn organization_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<OrganizationCapabilities, Status> {
        self.require_object(kind, id)?;
        let d = self.content.model();
        let supported = organization_kind(&d, id) == Some(kind);
        let unavailable = |code| CapabilityState::Unavailable { code };
        let unsupported = |code| CapabilityState::Unsupported { code };
        let state = if !supported {
            unsupported("WRONG_OBJECT_KIND")
        } else if d.organization_unlocked(id).is_err() {
            unavailable("OBJECT_LOCKED")
        } else {
            CapabilityState::Available
        };
        let subtree = if supported && d.organization_subtree_unlocked(&[id.into()]).is_err() {
            unavailable("OBJECT_LOCKED")
        } else {
            state.clone()
        };
        let container = matches!(kind, ObjectKind::Part | ObjectKind::CdiParameterGroup);
        let unresolved_group_copy = kind == ObjectKind::CdiParameterGroup && d.organization_subtree(&[id.into()]).is_ok_and(|ids| {
            d.display_info().parameters.iter().flatten().any(|entry| matches!(entry,
                crate::document::CdiParameterEntry::Unresolved { group_id: Some(group), .. } if ids.contains(group)))
        });
        Ok(OrganizationCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            create_child: if container {
                state.clone()
            } else {
                unsupported("NO_CHILD_COLLECTION")
            },
            move_object: subtree.clone(),
            reorder: subtree.clone(),
            duplicate: if unresolved_group_copy {
                unavailable("UNRESOLVED_PARAMETER_COPY_CONFLICT")
            } else {
                subtree.clone()
            },
            delete: subtree.clone(),
            dissolve: if kind == ObjectKind::Part && !d.part_dissolve_state_representable(id) {
                unavailable("PART_DISSOLVE_STATE_UNREPRESENTABLE")
            } else if container {
                subtree
            } else {
                unsupported("DISSOLVE_REQUIRES_CONTAINER")
            },
        })
    }
    pub fn reference_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<ReferenceCapabilities, Status> {
        self.require_object(kind, id)?;
        let d = self.content.model();
        let i = d
            .reference_identity(id)
            .filter(|identity| reference_kind(&identity.kind) == kind)
            .ok_or_else(|| Status::error("WRONG_REFERENCE_OBJECT", id))?;
        let state = lock_state(d.reference_unlocked(id).is_err());
        let root = matches!(
            i.kind,
            ReferenceKind::ModelParameterGroup | ReferenceKind::CdiCombinedSet
        );
        Ok(ReferenceCapabilities {
            inspect: CapabilityState::Available,
            patch: if i.kind == ReferenceKind::CdiCombinedSet {
                CapabilityState::Unsupported {
                    code: "NO_REFERENCE_FIELDS",
                }
            } else {
                state.clone()
            },
            create_child: if root {
                state.clone()
            } else {
                CapabilityState::Unsupported {
                    code: "REFERENCE_HAS_NO_CHILDREN",
                }
            },
            move_object: state.clone(),
            duplicate: state.clone(),
            delete: state.clone(),
            dissolve: if root {
                state
            } else {
                CapabilityState::Unsupported {
                    code: "REFERENCE_CANNOT_DISSOLVE",
                }
            },
        })
    }
    pub fn scene_content_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<SceneContentCapabilities, Status> {
        self.require_object(kind, id)?;
        let d = self.content.model();
        let supported = matches!(
            kind,
            ObjectKind::Mesh
                | ObjectKind::Glue
                | ObjectKind::GlueVertexPair
                | ObjectKind::Offscreen
        ) || (kind == ObjectKind::Transform && d.get_transform(id).is_some());
        let state = if !supported {
            CapabilityState::Unsupported {
                code: "WRONG_CONTENT_OWNER",
            }
        } else if d
            .scene_lifecycle_unlocked(
                &[d.glue_pair_owner(id).unwrap_or(id).into()],
                crate::document::SceneCopyScope::Selected,
            )
            .is_err()
        {
            CapabilityState::Unavailable {
                code: "OBJECT_LOCKED",
            }
        } else {
            CapabilityState::Available
        };
        Ok(SceneContentCapabilities {
            inspect: if supported {
                CapabilityState::Available
            } else {
                state.clone()
            },
            edit: state.clone(),
            topology: state,
        })
    }
    pub fn resource_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<ResourceCapabilities, Status> {
        self.require_object(kind, id)?;
        if kind != ObjectKind::Asset {
            return Err(Status::error("WRONG_OBJECT_KIND", id));
        }
        let state = lock_state(self.content.model().authoring_unlocked(id).is_err());
        let delete = state.clone();
        Ok(ResourceCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            load_content: state.clone(),
            duplicate: state.clone(),
            reorder: state,
            delete,
        })
    }
    pub fn attachment_capabilities(
        &self,
        kind: ObjectKind,
        id: &str,
    ) -> Result<AttachmentCapabilities, Status> {
        self.require_object(kind, id)?;
        let state = if kind != ObjectKind::Attachment {
            CapabilityState::Unsupported {
                code: "WRONG_OBJECT_KIND",
            }
        } else if self.content.model().editor_state().get(id).locked {
            CapabilityState::Unavailable {
                code: "OBJECT_LOCKED",
            }
        } else {
            CapabilityState::Available
        };
        let delete = state.clone();
        Ok(AttachmentCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            duplicate: state.clone(),
            delete,
            load_content: state,
        })
    }
}
fn scene_kind(d: &crate::model_validation::Model<'_>, id: &str) -> Option<ObjectKind> {
    if d.get_mesh(id).is_some() {
        Some(ObjectKind::Mesh)
    } else if d.get_transform(id).is_some() {
        Some(ObjectKind::Transform)
    } else if d.spatial_bone_ids().any(|i| i == id) {
        Some(ObjectKind::Bone)
    } else if d.get_offscreen(id).is_some() {
        Some(ObjectKind::Offscreen)
    } else if d.get_glue(id).is_some() {
        Some(ObjectKind::Glue)
    } else {
        None
    }
}
fn organization_kind(d: &crate::model_validation::Model<'_>, id: &str) -> Option<ObjectKind> {
    if d.get_parameter(id).is_some() {
        Some(ObjectKind::Parameter)
    } else if d.get_parameter_group(id).is_some() {
        Some(ObjectKind::CdiParameterGroup)
    } else if d.get_part(id).is_some() {
        Some(ObjectKind::Part)
    } else if d.get_mesh(id).is_some() {
        Some(ObjectKind::Mesh)
    } else if d.get_transform(id).is_some() {
        Some(ObjectKind::Transform)
    } else if d.get_offscreen(id).is_some() {
        Some(ObjectKind::Offscreen)
    } else {
        None
    }
}
fn reference_kind(kind: &ReferenceKind) -> ObjectKind {
    match kind {
        ReferenceKind::ModelParameterGroup => ObjectKind::ModelParameterGroup,
        ReferenceKind::ModelParameterMember => ObjectKind::ModelParameterMember,
        ReferenceKind::ModelHitArea => ObjectKind::ModelHitArea,
        ReferenceKind::CdiCombinedSet => ObjectKind::CdiCombinedSet,
        ReferenceKind::CdiCombinedMember => ObjectKind::CdiCombinedMember,
    }
}
