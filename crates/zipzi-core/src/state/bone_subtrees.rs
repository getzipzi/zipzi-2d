//! Structural edits on a bone and its descendants.
use super::*;
use crate::document::{
    DeletionRequest, DeletionTarget, HierarchyProjection, SceneCollection, SceneEdit,
};
use std::collections::HashSet;

impl DocumentState {
    /// A bone chain includes the Warp paths connecting its bones. Attachments,
    /// artwork and Warp branches without bones remain separate objects.
    pub fn bone_chain_descendants(&self, roots: &HashSet<&str>) -> Vec<String> {
        let descendants = self
            .hierarchy_layout(HierarchyProjection::Bone)
            .descendants(roots);
        self.bone_order()
            .iter()
            .chain(self.transform_order())
            .filter(|id| descendants.contains(id.as_str()))
            .cloned()
            .collect()
    }
}

impl DocumentBuilder {
    /// Use the same membership, locks, sample tables, skin activation and
    /// reference remapping as the editor's duplicate-chain command.
    pub fn duplicate_bone_subtree(&mut self, id: &str) -> Result<String, Status> {
        self.write(|this| {
            if this.bone(id).is_none() {
                return Err(Status::error("MISSING_BONE", id));
            }
            let source = this.preview()?;
            let mut ids = vec![id.to_owned()];
            ids.extend(source.bone_chain_descendants(&HashSet::from([id])));
            let clipboard = source.capture_objects(&ids)?;
            let copied = this.paste_objects(
                &clipboard,
                &PasteDestination::Original,
                &BTreeMap::new(),
                "copy",
            )?;
            Ok(copied.copied_ids[id].clone())
        })
    }

    /// Move a chain, its Slot attachments and its exclusively local geometry.
    pub fn move_bone_subtree(
        &mut self,
        id: &str,
        part: PartId,
        parent: Option<crate::SpaceParentId>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let root = this
                .content
                .bones
                .get(id)
                .ok_or_else(|| Status::error("MISSING_BONE", id))?;
            if root.part_id.as_ref() == Some(&part) {
                return this.reparent_bone(id, parent, Default::default());
            }
            let dest = part.as_str();
            if this.part(dest).is_none() {
                return Err(Status::error("MISSING_PART", dest));
            }
            this.authoring_unlocked(dest)?;
            if let Some(parent) = &parent {
                this.content
                    .model()
                    .validate_space_parent(Some(parent))
                    .into_result()?;
                this.authoring_unlocked(parent.as_str())?;
            }
            let source = this.preview()?;
            let mut records = vec![root.clone()];
            records.extend(
                source
                    .bone_chain_descendants(&HashSet::from([id]))
                    .iter()
                    .filter_map(|id| source.bone_record(id).cloned()),
            );
            let mut moving: HashMap<_, _> = records
                .iter()
                .map(|r| (r.bone.id.as_str(), r.part()))
                .collect();
            for record in &records {
                this.authoring_unlocked(&record.bone.id)?;
            }
            let slots: HashMap<_, _> = this
                .content
                .slots
                .ordered()
                .flat_map(|s| {
                    s.members
                        .iter()
                        .filter_map(|m| Some((m.mesh_id()?, s.bone_id.as_str())))
                })
                .collect();
            let mut geometry = Vec::new();
            let mut drawings = Vec::new();
            // Test the geometric parent and every skinning influence in
            // dependency order, including paths through several Warps.
            let graph = source
                .prepared_rig()
                .map_err(Clone::clone)?
                .expect("bone rig")
                .bone_tree()
                .geometry();
            for &node in graph.order() {
                let zipzi_eval::GeometryNode::Warp(i) = node else {
                    continue;
                };
                let t = source
                    .transform(&source.transform_order()[i])
                    .expect("ordered Warp");
                let mut owners = t
                    .parent_id
                    .iter()
                    .map(crate::SpaceParentId::as_str)
                    .chain(
                        t.warp_skinning
                            .iter()
                            .flat_map(|skin| &skin.binding.vertices)
                            .flat_map(|v| &v.influences)
                            .map(|entry| entry.bind.bone_id.as_str()),
                    )
                    .peekable();
                if owners.peek().is_some()
                    && owners.all(|key| moving.get(key).copied() == Some(t.part()))
                {
                    moving.insert(&t.id, t.part());
                    if t.part() != dest {
                        geometry.push(t.id.clone());
                    }
                }
            }
            for mesh in this.content.meshes.ordered() {
                // Drawing membership follows the Slot, regardless of influences.
                if let Some(bone) = slots.get(mesh.id.as_str()) {
                    if moving.contains_key(bone) && mesh.part_id != dest {
                        geometry.push(mesh.id.clone());
                        drawings.push(mesh.id.clone());
                    }
                    continue;
                }
                // Do not pull in artwork from other Parts or move shared meshes
                // when only some of their influencing bones change Part.
                let mut owners = mesh
                    .skinning
                    .iter()
                    .flat_map(|s| &s.vertices)
                    .flat_map(|v| &v.influences)
                    .map(|i| i.bind.bone_id.as_str())
                    .chain(
                        this.hierarchy_order()
                            .mesh_bone_owners
                            .get(&mesh.id)
                            .map(String::as_str),
                    )
                    .chain(mesh.parent_id.iter().map(crate::SpaceParentId::as_str))
                    .peekable();
                if mesh.part_id != dest
                    && owners.peek().is_some()
                    && owners.all(|bone| moving.get(bone).copied() == Some(mesh.part_id.as_str()))
                {
                    geometry.push(mesh.id.clone());
                }
            }
            for mut record in records {
                record.part_id = Some(part.clone());
                this.put_bone_record(record);
            }
            if !geometry.is_empty() {
                this.edit_organization(crate::document::OrganizationEdit::Move {
                    ids: geometry,
                    destination: crate::document::OrganizationCollection::PartMembers {
                        part_id: Some(dest.to_owned()),
                    },
                    before: None,
                })?;
            }
            if this.draw_order_groups().is_some() && !drawings.is_empty() {
                let limits = ConversionLimits::default();
                let control = ConversionControl::default();
                if !this
                    .content
                    .model()
                    .resolved_drawing_groups()
                    .iter()
                    .any(|g| g.owner == dest)
                {
                    this.edit_scene(
                        SceneEdit::EnsureDrawingGroup {
                            owner: dest.into(),
                            parent: String::new(),
                            before: None,
                        },
                        limits,
                        &control,
                    )?;
                }
                this.edit_scene(
                    SceneEdit::Move {
                        ids: drawings,
                        destination: SceneCollection::Drawing { owner: dest.into() },
                        before: None,
                    },
                    limits,
                    &control,
                )?;
            }
            let root = this.content.bones.get(id).expect("migrated bone").clone();
            if root.bone.parent_id != parent {
                this.reparent_from_pose(&source, root, parent, Default::default())
            } else {
                this.preview().map(|_| ())
            }
        })
    }

    /// Promote direct children while preserving setup geometry, then apply normal Bone deletion dependency checks.
    pub fn dissolve_bone(
        &mut self,
        id: &str,
        limits: ConversionLimits,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        self.write(|this| {
            let parent = this
                .bone(id)
                .ok_or_else(|| Status::error("MISSING_BONE", id))?
                .parent_id
                .clone();
            let children: Vec<_> = this
                .content
                .bones
                .ordered()
                .filter(|r| r.bone.parent_bone() == Some(id))
                .map(|r| r.bone.id.clone())
                .collect();
            this.authoring_unlocked(id)?;
            // Splice the promoted rows at the deleted row, including when its siblings are mixed.
            let state = this.preview()?;
            let mut orders = Vec::new();
            for projection in [HierarchyProjection::Bone, HierarchyProjection::Deformer] {
                let layout = state.hierarchy_layout(projection);
                let promoted = layout
                    .children(id)
                    .iter()
                    .copied()
                    .filter(|child| state.scene_deformer_parent(child) == Some(id))
                    .collect::<Vec<_>>();
                if promoted.is_empty() {
                    continue;
                }
                let mut siblings = Vec::new();
                for &row in layout.siblings(id).expect("bone row") {
                    if row == id {
                        siblings.extend(promoted.iter().map(|id| id.to_string()));
                    } else {
                        siblings.push(row.to_owned());
                    }
                }
                orders.push((projection, siblings));
            }
            // Native bone children require the bind-pose checks in
            // reparent_bone. The deletion planner converts Warp and Mesh
            // children and still rejects outstanding constraints or weights.
            for child in children {
                control.checkpoint()?;
                this.reparent_bone(&child, parent.clone(), Default::default())?;
            }
            this.edit_deletion(
                &DeletionRequest {
                    roots: vec![DeletionTarget::RemoveBone(id.into())],
                    ..Default::default()
                },
                limits,
                control,
            )?;
            for (projection, siblings) in orders {
                this.replace_sibling_ranks(projection, siblings);
            }
            Ok(())
        })
    }
}
