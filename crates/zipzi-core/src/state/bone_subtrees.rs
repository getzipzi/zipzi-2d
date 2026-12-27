//! Structural edits on a bone and its descendants.
use super::*;
use crate::document::{
    DeletionKind, DeletionObject, DeletionRequest, DeletionTarget, HierarchyProjection,
    SceneCollection, SceneEdit,
};
use crate::skeleton::BoneRecord;
use std::collections::HashSet;

impl DocumentBuilder {
    fn bone_subtree(&self, root: &str) -> Result<Vec<BoneRecord>, Status> {
        let root = self
            .content
            .bones
            .get(root)
            .ok_or_else(|| Status::error("MISSING_BONE", root))?;
        let mut children = HashMap::<&str, Vec<&BoneRecord>>::new();
        for record in self.content.bones.ordered() {
            if let Some(parent) = record.bone.parent_bone() {
                children.entry(parent).or_default().push(record);
            }
        }
        let mut result = Vec::new();
        let mut pending = vec![root];
        while let Some(record) = pending.pop() {
            if let Some(children) = children.remove(record.bone.id.as_str()) {
                pending.extend(children.into_iter().rev());
            }
            result.push(record.clone());
        }
        Ok(result)
    }

    /// Copy the bone records under the same parent. Geometry, constraints and motion targets keep their identities.
    pub fn duplicate_bone_subtree(&mut self, id: &str) -> Result<String, Status> {
        let root = uuid::Uuid::new_v4().to_string();
        self.write(|this| {
            let records = this.bone_subtree(id)?;
            this.authoring_unlocked(records[0].part())?;
            if let Some(parent) = &records[0].bone.parent_id {
                this.authoring_unlocked(parent.as_str())?;
            }
            let mut copies = HashMap::new();
            for mut record in records {
                let original = record.bone.id.clone();
                this.authoring_unlocked(&original)?;
                let copy = if original == id {
                    root.clone()
                } else {
                    uuid::Uuid::new_v4().to_string()
                };
                this.check_new_id(&copy)?;
                if let Some(crate::SpaceParentId::Bone(parent)) = record.bone.parent_id.as_mut() {
                    if let Some(replacement) = copies.get(parent) {
                        *parent = String::clone(replacement);
                    }
                }
                if original == id {
                    record.bone.name = format!("{} copy", record.bone.name);
                }
                record.bone.id = copy.clone();
                if !record.bone.runtime_id.is_empty() {
                    record.bone.runtime_id = copy.clone()
                }
                copies.insert(original, copy);
                this.put_bone_record(record);
            }
            let skins: Vec<_> = this
                .content
                .skins
                .ordered()
                .filter_map(|r| {
                    let mut bones = r.bones.clone()?;
                    let added: Vec<_> = bones
                        .iter()
                        .filter_map(|id| copies.get(id).cloned())
                        .collect();
                    if added.is_empty() {
                        return None;
                    }
                    bones.extend(added);
                    Some((
                        r.skin.id.clone(),
                        bones,
                        r.constraints.clone().unwrap_or_default(),
                    ))
                })
                .collect();
            for (skin, bones, constraints) in skins {
                this.set_skin_activation(&skin, bones, constraints)?;
            }
            for projection in [
                HierarchyProjection::Part,
                HierarchyProjection::Deformer,
                HierarchyProjection::Bone,
            ] {
                let ranks = this.hierarchy_order().ranks(projection);
                if ranks.iter().any(|id| copies.contains_key(id)) {
                    let next = ranks
                        .iter()
                        .flat_map(|id| std::iter::once(id).chain(copies.get(id)))
                        .cloned()
                        .collect();
                    *this.hierarchy_order_mut().ranks_mut(projection) = next;
                }
            }
            Ok(())
        })?;
        Ok(root)
    }

    /// Move a chain, its Slot attachments and its exclusively local geometry.
    pub fn move_bone_subtree(
        &mut self,
        id: &str,
        part: PartId,
        parent: Option<crate::SpaceParentId>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let records = this.bone_subtree(id)?;
            if records[0].part_id.as_ref() == Some(&part) {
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
            let moving: HashMap<_, _> = records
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
                    .chain(mesh.parent_id.iter().filter_map(|p| match p {
                        crate::SpaceParentId::Bone(id) => Some(id.as_str()),
                        _ => None,
                    }))
                    .peekable();
                if mesh.part_id != dest
                    && owners.peek().is_some()
                    && owners.all(|bone| moving.get(bone).copied() == Some(mesh.part_id.as_str()))
                {
                    geometry.push(mesh.id.clone());
                }
            }
            for transform in this
                .content
                .transforms
                .ordered()
                .filter(|t| moving.contains_key(t.parent()) && t.part() != dest)
            {
                geometry.push(transform.id.clone());
            }
            let source = this.preview()?;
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
            if let Some(first) = children.first() {
                let ids: HashSet<_> = children.iter().map(String::as_str).collect();
                for projection in [HierarchyProjection::Bone, HierarchyProjection::Deformer] {
                    let layout = state.hierarchy_layout(projection);
                    let mut siblings = Vec::new();
                    for &row in layout.siblings(id).expect("bone row") {
                        if row == id {
                            siblings.extend(
                                layout
                                    .siblings(first)
                                    .expect("child row")
                                    .iter()
                                    .filter(|child| ids.contains(**child))
                                    .map(|child| child.to_string()),
                            );
                        } else {
                            siblings.push(row.to_owned());
                        }
                    }
                    orders.push((projection, siblings));
                }
            }
            for child in children {
                control.checkpoint()?;
                this.reparent_bone(&child, parent.clone(), Default::default())?;
            }
            this.edit_deletion(
                &DeletionRequest {
                    roots: vec![DeletionTarget::Record(DeletionObject {
                        kind: DeletionKind::Bone,
                        id: id.into(),
                        owner_id: None,
                    })],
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
