//! Visible sibling collections shared by the three hierarchy palettes and their commands.
use super::*;
use crate::document::HierarchyProjection;
use std::collections::HashSet;

#[derive(Clone, Copy, PartialEq, Eq)]
enum RowKind {
    Part,
    Transform,
    Mesh,
    Bone,
    Slot,
    Placeholder,
    Control,
}

/// Synthetic root and unassigned groups cannot collide with native UUIDs.
const ROOT: &str = "";
const UNASSIGNED: &str = "unowned";

struct HierarchyRow<'a> {
    parent: &'a str,
    kind: RowKind,
    rank: usize,
}

/// Visible rows and their ordered siblings in one hierarchy projection.
pub struct HierarchyLayout<'a> {
    groups: HashMap<&'a str, Vec<&'a str>>,
    rows: HashMap<&'a str, HierarchyRow<'a>>,
}

impl DocumentState {
    /// Identity of scene membership and the edges used to inherit editor locks and visibility.
    pub fn scene_lock_layout_id(&self) -> ContentId {
        self.scene_lock_layout_id
    }

    pub fn hierarchy_layout(&self, projection: HierarchyProjection) -> HierarchyLayout<'_> {
        HierarchyLayout::new(&self.content, projection)
    }

    /// Resolve editor hiding for painted meshes and offscreens on a frozen snapshot.
    /// Part ownership and spatial ancestry propagate independently, as in the viewport.
    pub fn editor_hidden_drawables(&self) -> HashSet<&str> {
        let explicit: HashSet<_> = self.editor_state().hidden_objects().collect();
        if explicit.is_empty() {
            return explicit;
        }
        let model = self.content.model();
        // Hiding a composite hides the painted contents of its owning Part.
        let mut parts = explicit.clone();
        for id in self.offscreen_order() {
            if explicit.contains(id.as_str()) {
                parts.extend(model.scene_lock_parents(id).part());
            }
        }
        let mut hidden = HashSet::new();
        let mut pending = Vec::new();
        let mut seen = HashSet::new();
        for id in self.mesh_order().iter().chain(self.offscreen_order()) {
            let parents = model.scene_lock_parents(id);
            let mut part = parents.part();
            while let Some(owner) = part {
                if parts.contains(owner) {
                    hidden.insert(id.as_str());
                    break;
                }
                part = model.scene_lock_parents(owner).part();
            }
            pending.clear();
            seen.clear();
            pending.push(id.as_str());
            while let Some(node) = pending.pop() {
                if explicit.contains(node) {
                    hidden.insert(id.as_str());
                    break;
                }
                if seen.insert(node) {
                    pending.extend(model.scene_lock_parents(node).hierarchy());
                }
            }
        }
        hidden
    }

    /// Visit the lock parents of scene objects while borrowing one model snapshot.
    pub fn visit_scene_lock_parents<'a, 'id>(
        &'a self,
        ids: impl Iterator<Item = &'id str>,
        mut visit: impl FnMut(&'id str, SceneLockParents<'a>),
    ) {
        let model = self.content.model();
        for id in ids {
            visit(id, model.scene_lock_parents(id));
        }
    }
}

impl DocumentBuilder {
    pub(super) fn scene_lock_layout_changed(&self, writes: &WriteSet) -> bool {
        use RecordDomain::*;
        let before = &self.base.content;
        let after = &self.content;
        [Part, Transform, Mesh, Offscreen, Glue, Bone, Slot]
            .into_iter()
            .any(|domain| writes.order_changed(domain))
            || (writes.root_changed(RootDomain::HierarchyOrder)
                && before.hierarchy_order.mesh_bone_owners
                    != after.hierarchy_order.mesh_bone_owners)
            || writes.records().iter().any(|record| {
                let id = &record.id;
                match record.domain {
                    Part => {
                        before.parts.get(id).map(|p| &p.parent_id)
                            != after.parts.get(id).map(|p| &p.parent_id)
                    }
                    Transform => {
                        before.transforms.get(id).map(|t| (t.part(), &t.parent_id))
                            != after.transforms.get(id).map(|t| (t.part(), &t.parent_id))
                    }
                    Mesh => {
                        before.meshes.get(id).map(|m| (&m.part_id, &m.parent_id))
                            != after.meshes.get(id).map(|m| (&m.part_id, &m.parent_id))
                    }
                    Offscreen => {
                        before.offscreens.get(id).map(|o| &o.part_id)
                            != after.offscreens.get(id).map(|o| &o.part_id)
                    }
                    Bone => {
                        before
                            .bones
                            .get(id)
                            .map(|b| (&b.part_id, &b.bone.parent_id))
                            != after.bones.get(id).map(|b| (&b.part_id, &b.bone.parent_id))
                    }
                    Slot => before
                        .slots
                        .get(id)
                        .zip(after.slots.get(id))
                        .is_none_or(|(a, b)| {
                            a.bone_id != b.bone_id
                                || !a
                                    .placeholders
                                    .iter()
                                    .map(|p| &p.id)
                                    .eq(b.placeholders.iter().map(|p| &p.id))
                                || !a
                                    .members
                                    .iter()
                                    .map(|m| (m.target_id(), m.control().is_some()))
                                    .eq(b
                                        .members
                                        .iter()
                                        .map(|m| (m.target_id(), m.control().is_some())))
                        }),
                    Glue => record.change != RecordChange::Replaced,
                    Asset | Parameter | Binding | SceneBinding | BlendKeyTable
                    | BlendConstraint | BlendBinding | Expression | Motion | Skin
                    | SkeletalConstraint | DrawingGroup => false,
                }
            })
    }
}

impl<'a> HierarchyLayout<'a> {
    pub(super) fn new(content: &'a Content, projection: HierarchyProjection) -> Self {
        use HierarchyProjection::*;
        use RowKind as K;
        let mut groups: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut rows = HashMap::new();
        let mut labels = HashMap::new();
        let mut add = |id: &'a str, owner: &'a str, kind, name: &'a str| {
            groups.entry(owner).or_default().push(id);
            rows.insert(
                id,
                HierarchyRow {
                    parent: owner,
                    kind,
                    rank: 0,
                },
            );
            if projection == Bone && matches!(kind, K::Bone | K::Slot | K::Transform) {
                labels.insert(id, if name.is_empty() { id } else { name });
            }
        };
        let mut mesh_slots = HashMap::new();
        let mut warp_paths = HashSet::new();
        for record in content.bones.ordered() {
            let bone = &record.bone;
            let owner = if projection == Part {
                record.part_id.as_ref().map_or(UNASSIGNED, |p| p.as_str())
            } else {
                if projection == Bone {
                    // Keep the exact path to each bone. A shared chain of Warp
                    // parents is collected once. Unrelated Warps have no rig row.
                    let mut parent = bone.parent_id.as_ref();
                    while let Some(crate::SpaceParentId::Warp(id)) = parent {
                        if !warp_paths.insert(id.as_str()) {
                            break;
                        }
                        parent = content
                            .transforms
                            .get(id)
                            .and_then(|t| t.parent_id.as_ref());
                    }
                }
                bone.parent()
            };
            add(&bone.id, owner, K::Bone, &bone.name);
        }
        if projection == Bone {
            // A placeholder used exclusively by the default Skin is represented by its member row.
            let default = content.skin_settings.default_skin_id.as_deref();
            let mut direct: HashSet<_> = default
                .and_then(|id| content.skins.get(id))
                .into_iter()
                .flat_map(|r| &r.skin.entries)
                .map(|entry| entry.placeholder_id.as_str())
                .collect();
            for skin in content
                .skins
                .ordered()
                .filter(|r| Some(r.skin.id.as_str()) != default)
            {
                for entry in &skin.skin.entries {
                    direct.remove(entry.placeholder_id.as_str());
                }
            }
            for slot in content.slots.ordered() {
                add(&slot.id, &slot.bone_id, K::Slot, &slot.name);
                for placeholder in &slot.placeholders {
                    if !direct.contains(placeholder.id.as_str()) {
                        add(&placeholder.id, &slot.id, K::Placeholder, "");
                    }
                }
                for member in &slot.members {
                    if let Some(mesh) = member.mesh_id() {
                        mesh_slots.insert(mesh, slot.id.as_str());
                    } else {
                        add(member.target_id(), &slot.id, K::Control, "");
                    }
                }
            }
        }
        if projection == Part {
            for part in content.parts.ordered() {
                add(&part.id, &part.parent_id, K::Part, "");
            }
        }
        if projection != Bone || !warp_paths.is_empty() {
            for transform in content.transforms.ordered() {
                if projection == Bone && !warp_paths.contains(transform.id.as_str()) {
                    continue;
                }
                let owner = if projection == Part {
                    transform.part()
                } else {
                    transform.parent()
                };
                let owner = if projection == Part && owner.is_empty() {
                    UNASSIGNED
                } else {
                    owner
                };
                add(&transform.id, owner, K::Transform, &transform.name);
            }
        }
        for mesh in content.meshes.ordered() {
            let owner = match projection {
                Part => mesh.part_id.as_str(),
                Deformer => mesh.parent(),
                // Every mesh has one structural row. Weights never choose its owner.
                Bone => mesh_slots
                    .get(mesh.id.as_str())
                    .copied()
                    .or_else(|| {
                        content
                            .hierarchy_order
                            .mesh_bone_owners
                            .get(&mesh.id)
                            .map(String::as_str)
                    })
                    .or_else(|| content.bones.get(mesh.parent()).map(|r| r.bone.id.as_str()))
                    .or_else(|| warp_paths.get(mesh.parent()).copied())
                    .unwrap_or(ROOT),
            };
            add(
                &mesh.id,
                if owner.is_empty() && projection != Bone {
                    UNASSIGNED
                } else {
                    owner
                },
                K::Mesh,
                "",
            );
        }

        let ranks: HashMap<_, _> = content
            .hierarchy_order
            .ranks(projection)
            .iter()
            .enumerate()
            .map(|(i, id)| (id.as_str(), i))
            .collect();
        for (&owner, siblings) in &mut groups {
            if projection == Bone
                && (content.bones.get(owner).is_some() || warp_paths.contains(owner))
            {
                siblings.sort_by_cached_key(|id| {
                    let kind = match rows[id].kind {
                        K::Slot => 0,
                        K::Bone | K::Transform => 1,
                        _ => 2,
                    };
                    (kind, labels.get(id).map(|name| natural_name(name)))
                });
            }
            siblings.sort_by_key(|id| ranks.get(id).copied().unwrap_or(usize::MAX));
            for (rank, id) in siblings.iter().enumerate() {
                rows.get_mut(id).unwrap().rank = rank;
            }
        }
        Self { groups, rows }
    }

    /// Document parent of a real row. Both top-level display buckets have no document parent.
    pub fn parent(&self, id: &str) -> Option<&'a str> {
        self.rows
            .get(id)
            .map(|r| r.parent)
            .filter(|owner| !matches!(*owner, ROOT | UNASSIGNED))
    }

    pub fn rank(&self, id: &str) -> Option<usize> {
        self.rows.get(id).map(|r| r.rank)
    }
    pub(super) fn children(&self, id: &str) -> &[&'a str] {
        self.groups.get(id).map_or(&[], Vec::as_slice)
    }

    pub fn siblings(&self, id: &str) -> Option<&[&'a str]> {
        self.groups
            .get(self.rows.get(id)?.parent)
            .map(Vec::as_slice)
    }
    pub fn are_siblings(&self, id: &str, other: &str) -> bool {
        self.rows
            .get(id)
            .zip(self.rows.get(other))
            .is_some_and(|(a, b)| a.parent == b.parent)
    }

    /// Unique descendants of one or more rows, independent of filters and
    /// expansion state. Roots in an overlapping selection are excluded.
    pub fn descendants(&self, roots: &HashSet<&str>) -> HashSet<&'a str> {
        let mut result = HashSet::new();
        let mut pending = roots.iter().copied().collect::<Vec<_>>();
        while let Some(owner) = pending.pop() {
            for &child in self.children(owner) {
                if !roots.contains(child) && result.insert(child) {
                    pending.push(child);
                }
            }
        }
        result
    }

    pub fn has_selected_ancestor(&self, id: &str, selected: &HashSet<&str>) -> bool {
        let mut cursor = id;
        while let Some(row) = self.rows.get(cursor) {
            let owner = row.parent;
            if selected.contains(owner) {
                return true;
            }
            cursor = owner;
        }
        false
    }
    fn reordered(
        &self,
        ids: &[String],
        anchor: &str,
        after: bool,
    ) -> Result<Option<Vec<String>>, Status> {
        let invalid = || {
            Status::error(
                "INVALID_PLACEMENT",
                "Select siblings and an anchor from one hierarchy parent",
            )
        };
        let siblings = self.siblings(anchor).ok_or_else(invalid)?;
        let selected: HashSet<_> = ids.iter().map(String::as_str).collect();
        if ids.is_empty()
            || selected.len() != ids.len()
            || ids.iter().any(|id| !self.are_siblings(id, anchor))
        {
            return Err(invalid());
        }
        if selected.contains(anchor) {
            return Ok(None);
        }
        let kind = self.rows[anchor].kind;
        let same_kind = ids.iter().all(|id| self.rows[id.as_str()].kind == kind);
        let eligible = |id: &str| !same_kind || self.rows[id].kind == kind;
        let mut next: Vec<_> = siblings
            .iter()
            .copied()
            .filter(|id| eligible(id) && !selected.contains(id))
            .collect();
        let at = next.iter().position(|id| *id == anchor).unwrap() + usize::from(after);
        next.splice(
            at..at,
            siblings.iter().copied().filter(|id| selected.contains(id)),
        );
        let mut ordered = next.into_iter();
        let result: Vec<_> = siblings
            .iter()
            .map(|&id| {
                if eligible(id) {
                    ordered.next().unwrap()
                } else {
                    id
                }
            })
            .collect();
        Ok(
            (result.as_slice() != siblings)
                .then(|| result.into_iter().map(str::to_owned).collect()),
        )
    }
}

fn natural_name(name: &str) -> Vec<(bool, usize, Vec<u8>)> {
    name.to_lowercase()
        .as_bytes()
        .chunk_by(|a, b| a.is_ascii_digit() == b.is_ascii_digit())
        .map(|run| {
            let digits = run[0].is_ascii_digit();
            (digits, if digits { run.len() } else { 0 }, run.to_vec())
        })
        .collect()
}

impl DocumentBuilder {
    pub(super) fn replace_sibling_ranks(
        &mut self,
        projection: HierarchyProjection,
        next: Vec<String>,
    ) {
        let group: HashSet<_> = next.iter().map(String::as_str).collect();
        let ranks = self.hierarchy_order_mut().ranks_mut(projection);
        ranks.retain(|id| !group.contains(id.as_str()));
        ranks.extend(next);
    }

    pub fn reorder_siblings(
        &mut self,
        projection: HierarchyProjection,
        ids: &[String],
        anchor: &str,
        after: bool,
    ) -> Result<(), Status> {
        self.write(|this| {
            for id in ids
                .iter()
                .map(String::as_str)
                .chain(std::iter::once(anchor))
            {
                this.authoring_unlocked(id)?;
            }
            if projection == HierarchyProjection::Part
                && this.editor_state().objects.values().any(|o| o.locked)
            {
                let regular: Vec<_> = ids
                    .iter()
                    .filter(|id| this.content.bones.get(id).is_none())
                    .cloned()
                    .collect();
                if !regular.is_empty() {
                    this.content
                        .model()
                        .organization_subtree_unlocked(&regular)?;
                }
            }
            let layout = HierarchyLayout::new(&this.content, projection);
            if projection == HierarchyProjection::Deformer {
                if let Some(parent) = layout.parent(anchor) {
                    this.authoring_unlocked(parent)?;
                }
            }
            let Some(next) = layout.reordered(ids, anchor, after)? else {
                return Ok(());
            };
            this.replace_sibling_ranks(projection, next);
            Ok(())
        })
    }
}
