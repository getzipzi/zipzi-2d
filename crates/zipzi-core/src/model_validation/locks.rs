use super::*;

/// Immediate parents that contribute scene locks, grouped by inheritance path.
#[derive(Clone, Copy, Default)]
pub struct SceneLockParents<'a> {
    part: Option<&'a str>,
    slot: Option<&'a str>,
    bone: Option<&'a str>,
    space: Option<&'a str>,
    attachment_part: Option<&'a str>,
}

impl<'a> SceneLockParents<'a> {
    pub fn part(self) -> Option<&'a str> {
        self.part.filter(|part| !part.is_empty())
    }

    pub fn hierarchy(self) -> impl DoubleEndedIterator<Item = &'a str> {
        [self.slot, self.bone, self.space].into_iter().flatten()
    }
}

impl<'a> Model<'a> {
    pub(crate) fn scene_lock_parents(&self, id: &str) -> SceneLockParents<'a> {
        let mut parents = SceneLockParents::default();
        if let Some(bone) = self.content.bones.get(id) {
            parents.part = bone.part_id.as_ref().map(|id| id.as_str());
            parents.bone = bone.bone.parent_bone();
            parents.space = bone.bone.parent_id.as_ref().and_then(|id| id.warp_id());
        } else if let Some(part) = self.content.parts.get(id) {
            parents.part = Some(&part.parent_id);
        } else if let Some(transform) = self.content.transforms.get(id) {
            parents.part = Some(transform.part());
            parents.space = transform.parent_id.as_ref().map(|parent| parent.as_str());
        } else if let Some(offscreen) = self.content.offscreens.get(id) {
            parents.part = Some(&offscreen.part_id);
        } else if let Some(slot) = self.content.slots.get(id) {
            parents.part = self.bone_part(&slot.bone_id);
            parents.bone = Some(&slot.bone_id);
        } else {
            let slot = self.attachment_slot(id);
            parents.slot = slot.map(|slot| slot.id.as_str());
            let slot_part = slot.and_then(|slot| self.bone_part(&slot.bone_id));
            if let Some(mesh) = self.content.meshes.get(id) {
                parents.part = Some(&mesh.part_id);
                parents.bone = self
                    .content
                    .hierarchy_order
                    .mesh_bone_owners
                    .get(id)
                    .map(String::as_str);
                parents.space = mesh.parent_id.as_ref().map(|parent| parent.as_str());
                // A builder can be between the two writes of an attachment move.
                parents.attachment_part = slot_part.filter(|part| *part != mesh.part_id);
            } else {
                parents.part = slot_part;
            }
        }
        parents
    }

    fn attachment_slot(&self, id: &str) -> Option<&'a crate::skeleton::Slot> {
        if self.content.slots.len() == 0 {
            return None;
        }
        let owners = self.content.slot_owner_ids.get_or_init(|| {
            self.content
                .slots
                .values()
                .flat_map(|slot| {
                    slot.placeholders
                        .iter()
                        .map(|p| p.id.as_str())
                        .chain(
                            slot.members
                                .iter()
                                .map(crate::skeleton::SlotMember::target_id),
                        )
                        .map(move |child| (child.to_owned(), slot.id.clone()))
                })
                .collect()
        });
        self.content.slots.get(owners.get(id)?)
    }

    /// Locks inherit through organizational owners and from explicitly locked deformers, bones, and slots.
    pub(crate) fn authoring_unlocked(&self, id: &str) -> Result<(), Status> {
        if !self
            .editor_state()
            .objects
            .values()
            .any(|flags| flags.locked)
        {
            return Ok(());
        }
        let mut pending = vec![id];
        let mut seen = std::collections::HashSet::new();
        while let Some(id) = pending.pop() {
            if id.is_empty() || !seen.insert(id) {
                continue;
            }
            if self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
            let scene = self.scene_lock_parents(id);
            self.scene_hierarchy_unlocked(scene)?;
            pending.extend(scene.attachment_part);
            pending.extend(scene.part());
            if let Some(owner) = self.reference_identity(id).and_then(|i| i.owner.as_deref()) {
                pending.push(owner);
            }
            if let Some(owner) = self.glue_pair_owner(id) {
                pending.push(owner);
            }
            if let Some(glue) = self.get_glue(id) {
                for pair in &glue.pairs {
                    if self.editor_state().get(&pair.id).locked {
                        return Err(Status::error("OBJECT_LOCKED", &pair.id));
                    }
                }
            }
            // Whole-owner replacements and shared conversions must honor locks
            // on their owned axes and samples as well as the resource itself.
            let axes = self
                .get_binding(id)
                .map(|b| b.axes.as_slice())
                .or_else(|| self.get_scene_binding(id).map(|b| b.axes.as_slice()))
                .or_else(|| {
                    self.get_glue(id)
                        .and_then(|g| g.binding.as_ref())
                        .map(|b| b.axes.as_slice())
                });
            if let Some(axes) = axes {
                for axis in axes {
                    for child in std::iter::once(axis.id.as_str())
                        .chain(axis.samples.iter().map(|s| s.id.as_str()))
                    {
                        if self.editor_state().get(child).locked {
                            return Err(Status::error("OBJECT_LOCKED", child));
                        }
                    }
                }
            }
            let samples = self
                .get_blend_key_table(id)
                .map(|t| t.samples.iter().map(|s| s.id.as_str()).collect::<Vec<_>>())
                .or_else(|| {
                    self.get_blend_constraint(id)
                        .map(|c| c.samples.iter().map(|s| s.id.as_str()).collect())
                });
            for child in samples.into_iter().flatten() {
                if self.editor_state().get(child).locked {
                    return Err(Status::error("OBJECT_LOCKED", child));
                }
            }
            if let Some(child) = self.binding_identity(id) {
                return self.authoring_unlocked(&child.owner);
            } else if self.get_parameter(id).is_some() {
                if let Some(group) = self.parameter_group_for(id) {
                    pending.push(group);
                }
            } else if let Some(group) = self.get_parameter_group(id) {
                if let Some(parent) = group.parent_id.as_deref() {
                    pending.push(parent);
                }
            } else if let Some(b) = self.get_binding(id) {
                pending.push(&b.mesh_id);
            } else if let Some(b) = self.get_scene_binding(id) {
                pending.push(b.target_id());
            } else if let Some(b) = self.get_blend_binding(id) {
                pending.push(&b.target_id);
            } else if self.get_blend_key_table(id).is_some() {
                pending.extend(
                    self.content
                        .blend_bindings
                        .values()
                        .filter(|b| b.key_table_id == id)
                        .map(|b| b.id.as_str()),
                );
            } else if self.get_blend_constraint(id).is_some() {
                pending.extend(
                    self.content
                        .blend_bindings
                        .values()
                        .filter(|b| b.constraint_ids.iter().any(|c| c == id))
                        .map(|b| b.id.as_str()),
                );
            }
        }
        Ok(())
    }

    fn scene_hierarchy_unlocked(&self, parents: SceneLockParents<'a>) -> Result<(), Status> {
        let mut pending: Vec<_> = parents.hierarchy().rev().collect();
        let mut seen = HashSet::new();
        while let Some(id) = pending.pop() {
            if !seen.insert(id) {
                continue;
            }
            if self.editor_state().get(id).locked {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
            // A hierarchy parent transmits its explicit lock independently of Part ownership.
            pending.extend(self.scene_lock_parents(id).hierarchy().rev());
        }
        Ok(())
    }
}
