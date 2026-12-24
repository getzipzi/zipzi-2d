use super::*;

impl DocumentState {
    pub fn expression_capabilities(&self, id: &str) -> Result<ExpressionCapabilities, Status> {
        let flags = self.editor_state();
        let (entry, locked, children_locked) = if let Some(expression) = self.expression(id) {
            (
                false,
                flags.get(id).locked,
                expression.entries.iter().any(|e| flags.get(&e.id).locked),
            )
        } else if let Some((owner, _)) = self.expression_entry(id) {
            (
                true,
                flags.get(id).locked || flags.get(&owner.id).locked,
                false,
            )
        } else {
            return Err(Status::error("MISSING_OBJECT", id));
        };
        let state = lock_state(locked);
        let subtree_state = lock_state(locked || children_locked);
        Ok(ExpressionCapabilities {
            inspect: CapabilityState::Available,
            create_entry: if !entry {
                state.clone()
            } else {
                CapabilityState::Unsupported {
                    code: "ENTRY_CANNOT_OWN_ENTRIES",
                }
            },
            patch: state.clone(),
            move_entry: if entry {
                state.clone()
            } else {
                CapabilityState::Unsupported {
                    code: "EXPRESSION_HAS_NO_OWNER",
                }
            },
            duplicate: subtree_state.clone(),
            delete: subtree_state,
            repair: if entry {
                state.clone()
            } else {
                CapabilityState::Unsupported {
                    code: "NO_REFERENCE_SLOT",
                }
            },
            preview: if entry {
                CapabilityState::Unsupported {
                    code: "PREVIEW_OWNER_EXPRESSION",
                }
            } else {
                CapabilityState::Available
            },
        })
    }
    pub fn pose_capabilities(&self, id: &str) -> Result<PoseCapabilities, Status> {
        let doc = self.content.model();
        let kind = if doc.pose().is_some_and(|a| a.id == id) {
            ObjectKind::Pose
        } else if doc.get_pose_group(id).is_some() {
            ObjectKind::PoseGroup
        } else if doc.get_pose_entry(id).is_some() {
            ObjectKind::PoseEntry
        } else if doc.get_pose_link(id).is_some() {
            ObjectKind::PoseLink
        } else {
            return Err(Status::error("MISSING_OBJECT", id));
        };

        let unsupported = |code| CapabilityState::Unsupported { code };
        let state = lock_state(doc.pose_unlocked(id).is_err());
        let subtree = lock_state(doc.pose_subtree_unlocked(id).is_err());
        Ok(PoseCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            create_child: if matches!(
                kind,
                ObjectKind::Pose | ObjectKind::PoseGroup | ObjectKind::PoseEntry
            ) {
                state.clone()
            } else {
                unsupported("NO_CHILD_COLLECTION")
            },
            duplicate: if kind == ObjectKind::Pose {
                unsupported("POSE_SINGLETON")
            } else {
                subtree.clone()
            },
            delete: subtree.clone(),
            move_object: if kind == ObjectKind::Pose {
                unsupported("POSE_SINGLETON")
            } else {
                subtree.clone()
            },
            reorder: if kind == ObjectKind::Pose {
                unsupported("POSE_SINGLETON")
            } else {
                subtree.clone()
            },
            repair: if matches!(kind, ObjectKind::PoseEntry | ObjectKind::PoseLink) {
                state
            } else {
                unsupported("NO_REFERENCE_SLOT")
            },
            dissolve: if kind == ObjectKind::PoseGroup
                && doc.pose().is_some_and(|p| p.groups.len() < 2)
            {
                CapabilityState::Unavailable {
                    code: "POSE_RECEIVING_GROUP_REQUIRED",
                }
            } else if kind == ObjectKind::PoseGroup {
                subtree
            } else {
                unsupported("REQUIRES_POSE_GROUP")
            },
            preview: if kind == ObjectKind::Pose {
                CapabilityState::Available
            } else {
                unsupported("PREVIEW_POSE_OWNER")
            },
        })
    }
    pub fn physics_capabilities(&self, id: &str) -> Result<PhysicsCapabilities, Status> {
        let doc = self.content.model();
        let kind = if doc.physics().is_some_and(|a| a.id == id) {
            ObjectKind::Physics
        } else if doc.get_physics_group(id).is_some() {
            ObjectKind::PhysicsGroup
        } else if doc.get_physics_input(id).is_some() {
            ObjectKind::PhysicsInput
        } else if doc.get_physics_output(id).is_some() {
            ObjectKind::PhysicsOutput
        } else if doc.get_physics_node(id).is_some() {
            ObjectKind::PhysicsNode
        } else {
            return Err(Status::error("MISSING_OBJECT", id));
        };

        let unsupported = |code| CapabilityState::Unsupported { code };
        let locked = doc.physics_unlocked(id).is_err();
        let state = lock_state(locked);
        let descendants_locked = doc.physics().is_some_and(|a| {
            a.data
                .settings
                .iter()
                .filter(|g| kind == ObjectKind::Physics || g.id == id)
                .flat_map(|g| g.entity_ids())
                .any(|id| doc.editor_state().get(id).locked)
        });
        let subtree = lock_state(locked || descendants_locked);
        let node = kind == ObjectKind::PhysicsNode;
        let channel = matches!(kind, ObjectKind::PhysicsInput | ObjectKind::PhysicsOutput);
        let root_node = node
            && doc
                .get_physics_node(id)
                .is_some_and(|(g, _)| g.vertices[0].id == id);
        Ok(PhysicsCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            create_child: if matches!(kind, ObjectKind::Physics | ObjectKind::PhysicsGroup) {
                state.clone()
            } else {
                unsupported("NO_CHILD_COLLECTION")
            },
            duplicate: if kind == ObjectKind::Physics {
                unsupported("USE_CHAIN_OR_GROUP_COPY")
            } else {
                subtree.clone()
            },
            delete: subtree.clone(),
            move_object: if channel {
                state.clone()
            } else {
                unsupported("USE_SEMANTIC_CHAIN_OR_EXECUTION_ORDER")
            },
            reorder: if root_node {
                unsupported("PHYSICS_ROOT_NODE")
            } else if kind == ObjectKind::PhysicsGroup {
                subtree
            } else if channel || node {
                state.clone()
            } else {
                unsupported("USE_CHAIN_OPERATION")
            },
            repair: if channel {
                state.clone()
            } else {
                unsupported("NO_REFERENCE_SLOT")
            },
            preview: if kind == ObjectKind::Physics || kind == ObjectKind::PhysicsGroup {
                CapabilityState::Available
            } else {
                unsupported("PREVIEW_PHYSICS_OWNER")
            },
        })
    }
    pub fn motion_capabilities(&self, id: &str) -> Result<MotionCapabilities, Status> {
        let doc = self.content.model();
        let kind = if doc.get_motion(id).is_some() {
            ObjectKind::Motion
        } else if doc.get_motion_group(id).is_some() {
            ObjectKind::MotionGroup
        } else if doc.get_motion_registration(id).is_some() {
            ObjectKind::MotionRegistration
        } else if doc.get_motion_track(id).is_some() {
            ObjectKind::MotionTrack
        } else if doc.get_motion_key(id).is_some() {
            ObjectKind::MotionKey
        } else if doc.get_motion_event(id).is_some() {
            ObjectKind::MotionEvent
        } else if let Some((clip, track)) = self
            .motion_track(id)
            .or_else(|| self.motion_key(id).map(|(clip, track, _)| (clip, track)))
        {
            // Skeletal rows use the typed timeline operations. The generic MotionEdit
            // patch, transfer and deletion commands accept ordinary curve children only.
            let specialized = || CapabilityState::Unsupported {
                code: "USE_SPECIALIZED_EDIT",
            };
            let flags = self.editor_state();
            let content = if matches!(track, crate::document::MotionTrackView::Sequence(..)) {
                CapabilityState::Unsupported {
                    code: "READ_ONLY_SEQUENCE",
                }
            } else if [id, track.id(), &clip.id]
                .iter()
                .any(|id| flags.get(id).locked)
            {
                CapabilityState::Unavailable {
                    code: "OBJECT_LOCKED",
                }
            } else {
                CapabilityState::Available
            };
            return Ok(MotionCapabilities {
                inspect: CapabilityState::Available,
                patch: specialized(),
                duplicate: specialized(),
                delete: specialized(),
                move_object: specialized(),
                preview: CapabilityState::Unsupported {
                    code: "PREVIEW_CLIP_OR_REGISTRATION",
                },
                create_child: CapabilityState::Unsupported {
                    code: "NO_CHILD_COLLECTION",
                },
                reorder: specialized(),
                repair: CapabilityState::Unsupported {
                    code: "NO_REFERENCE_SLOT",
                },
                edit_content: content,
            });
        } else {
            return Err(Status::error("MISSING_OBJECT", id));
        };

        let locked = doc.motion_unlocked(id).is_err();
        let state = lock_state(locked);
        let preview = if matches!(kind, ObjectKind::Motion | ObjectKind::MotionRegistration) {
            CapabilityState::Available
        } else {
            CapabilityState::Unsupported {
                code: "PREVIEW_CLIP_OR_REGISTRATION",
            }
        };
        let movement = if matches!(
            kind,
            ObjectKind::MotionRegistration
                | ObjectKind::MotionTrack
                | ObjectKind::MotionKey
                | ObjectKind::MotionEvent
        ) {
            state.clone()
        } else {
            CapabilityState::Unsupported {
                code: "USE_DOMAIN_ORDER",
            }
        };

        let flags = doc.editor_state();
        let mut locked_ids = flags.objects.iter().filter(|(_, state)| state.locked);
        let descendant_locked = match kind {
            ObjectKind::Motion => {
                locked_ids.next().is_some()
                    && crate::state::motions::clip_ids(doc.get_motion(id).unwrap())
                        .any(|child| flags.get(child).locked)
            }
            ObjectKind::MotionTrack => locked_ids.any(|(child, _)| {
                doc.get_motion_key(child)
                    .is_some_and(|(_, t, _)| t.id == id)
            }),
            ObjectKind::MotionGroup => {
                locked_ids.next().is_some()
                    && doc.get_motion_group(id).is_some_and(|group| {
                        group
                            .entries
                            .iter()
                            .any(|entry| flags.get(&entry.id).locked)
                    })
            }
            _ => false,
        };
        let subtree = lock_state(locked || descendant_locked);
        let child = if matches!(kind, ObjectKind::Motion | ObjectKind::MotionGroup) {
            state.clone()
        } else {
            CapabilityState::Unsupported {
                code: "NO_CHILD_COLLECTION",
            }
        };
        let repair = if matches!(
            kind,
            ObjectKind::MotionRegistration | ObjectKind::MotionTrack
        ) {
            state.clone()
        } else {
            CapabilityState::Unsupported {
                code: "NO_REFERENCE_SLOT",
            }
        };
        // A track lookup can index every key in the library. Only a track's
        // own target configuration can prevent editing its content.
        let content = if kind == ObjectKind::MotionTrack
            && doc
                .get_motion_track(id)
                .is_some_and(|(_, t)| doc.motion_track_disabled_reason(&t.target).is_some())
        {
            CapabilityState::Unavailable {
                code: "CONFIGURE_TRACK_TARGET",
            }
        } else {
            state.clone()
        };
        Ok(MotionCapabilities {
            inspect: CapabilityState::Available,
            patch: state.clone(),
            duplicate: subtree.clone(),
            delete: subtree,
            move_object: movement,
            preview,
            create_child: child,
            reorder: if matches!(
                kind,
                ObjectKind::MotionGroup | ObjectKind::MotionTrack | ObjectKind::MotionRegistration
            ) {
                state.clone()
            } else {
                CapabilityState::Unsupported {
                    code: "USE_SEMANTIC_TIME_OPERATION",
                }
            },
            repair,
            edit_content: content,
        })
    }
}
