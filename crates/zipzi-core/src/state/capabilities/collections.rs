use super::*;

impl DocumentState {
    pub fn collection_capabilities(
        &self,
        target: &zipzi_contract::kernel_wire::CollectionTarget,
    ) -> Result<CollectionCapabilities, Status> {
        use zipzi_contract::kernel_wire::CollectionTarget as T;
        use CapabilityState as C;
        let model = self.content.model();
        let specialized = || C::Unsupported {
            code: "USE_SPECIALIZED_EDIT",
        };
        let all = |state: C| CollectionCapabilities {
            create: state.clone(),
            move_into: state.clone(),
            reorder: state,
        };
        Ok(match target {
            T::Organization(collection) => {
                let owner = match collection {
                    OrganizationCollection::Parameters { group_id } => group_id.as_deref(),
                    OrganizationCollection::ParameterGroups { parent_id } => parent_id.as_deref(),
                    OrganizationCollection::PartMembers { part_id } => part_id.as_deref(),
                };
                if let Some(id) = owner {
                    self.require_object(
                        if matches!(collection, OrganizationCollection::PartMembers { .. }) {
                            ObjectKind::Part
                        } else {
                            ObjectKind::CdiParameterGroup
                        },
                        id,
                    )?;
                }
                all(lock_state(
                    owner.is_some_and(|id| model.organization_unlocked(id).is_err()),
                ))
            }
            T::Scene(collection) => {
                model.validate_scene_collection(collection)?;
                let owner = match collection {
                    SceneCollection::Organization { part_id } => part_id.as_deref(),
                    SceneCollection::Deformation { parent_id } => parent_id.as_deref(),
                    SceneCollection::Drawing { owner } => Some(owner.as_str()),
                    _ => None,
                };
                let mut cap = all(lock_state(
                    owner.is_some_and(|id| model.organization_unlocked(id).is_err()),
                ));
                if matches!(collection, SceneCollection::DrawingGroups) {
                    cap.reorder = C::Unsupported {
                        code: "DRAWING_GROUP_ORDER_DERIVED",
                    };
                }
                cap
            }
            T::References(collection) => {
                model.reference_collection(collection)?;
                all(lock_state(
                    model.reference_collection_unlocked(collection).is_err(),
                ))
            }
            T::Pose(collection) => {
                let (owner, kind) = match collection {
                    PoseCollection::Groups => {
                        (model.pose().map(|p| p.id.as_str()), ObjectKind::Pose)
                    }
                    PoseCollection::Entries { group_id } => {
                        (Some(group_id.as_str()), ObjectKind::PoseGroup)
                    }
                    PoseCollection::Links { entry_id } => {
                        (Some(entry_id.as_str()), ObjectKind::PoseEntry)
                    }
                };
                if let Some(owner) = owner {
                    self.require_object(kind, owner)?;
                    all(lock_state(model.pose_unlocked(owner).is_err()))
                } else {
                    CollectionCapabilities {
                        create: C::Available,
                        move_into: C::Unavailable {
                            code: "MISSING_POSE",
                        },
                        reorder: C::Unavailable {
                            code: "MISSING_POSE",
                        },
                    }
                }
            }
            T::Physics(collection) => {
                let (owner, kind) = match collection {
                    PhysicsCollection::Groups => {
                        (model.physics().map(|p| p.id.as_str()), ObjectKind::Physics)
                    }
                    PhysicsCollection::Inputs { group_id }
                    | PhysicsCollection::Outputs { group_id }
                    | PhysicsCollection::Nodes { group_id } => {
                        (Some(group_id.as_str()), ObjectKind::PhysicsGroup)
                    }
                };
                if let Some(owner) = owner {
                    self.require_object(kind, owner)?;
                    let cap = self.physics_capabilities(owner)?;
                    CollectionCapabilities {
                        create: cap.create_child,
                        move_into: if matches!(
                            collection,
                            PhysicsCollection::Inputs { .. } | PhysicsCollection::Outputs { .. }
                        ) {
                            cap.patch.clone()
                        } else {
                            specialized()
                        },
                        reorder: if matches!(collection, PhysicsCollection::Nodes { .. }) {
                            specialized()
                        } else {
                            cap.patch
                        },
                    }
                } else {
                    CollectionCapabilities {
                        create: C::Available,
                        move_into: specialized(),
                        reorder: C::Available,
                    }
                }
            }
            T::ExpressionEntries { expression_id } => {
                self.require_object(ObjectKind::Expression, expression_id)?;
                let cap = self.expression_capabilities(expression_id)?;
                CollectionCapabilities {
                    create: cap.create_entry,
                    move_into: cap.patch.clone(),
                    reorder: cap.patch,
                }
            }
            T::Motion(MotionContainer::Group(id)) => {
                self.require_object(ObjectKind::MotionGroup, id)?;
                let cap = self.motion_capabilities(id)?;
                CollectionCapabilities {
                    create: cap.create_child,
                    move_into: cap.patch,
                    reorder: cap.reorder,
                }
            }
            T::Motion(MotionContainer::Root) => all(C::Available),
            T::MotionGroups | T::Expressions | T::Resources | T::Attachments => {
                CollectionCapabilities {
                    create: C::Available,
                    move_into: specialized(),
                    reorder: C::Available,
                }
            }
            T::Clips => CollectionCapabilities {
                create: C::Available,
                move_into: specialized(),
                reorder: specialized(),
            },
        })
    }
}
