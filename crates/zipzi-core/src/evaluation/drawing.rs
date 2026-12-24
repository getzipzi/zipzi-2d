//! Compiled drawing groups share their numeric priorities and tie order with the editor.
use super::{EvaluationModel, PreparedEvaluation};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub(super) enum DrawItemSource {
    Mesh(usize),
    Part(usize),
}

#[derive(Debug, Clone)]
pub(super) struct DrawItem {
    pub member: usize,
    pub tie: usize,
    pub source: DrawItemSource,
    pub order_slot: usize,
    pub descendants: i32,
    pub offscreen: Option<usize>,
}

#[derive(Debug, Clone)]
pub(super) struct DrawGroup {
    pub members: Vec<DrawingMember>,
    member_positions: Vec<usize>,
    legacy_attachment_positions: HashMap<(usize, usize), usize>,
    pub owner: usize,
    slots: Vec<usize>,
    pub items: Vec<DrawItem>,
}

/// Authoring owner of a position in a drawing group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrawingMember {
    Mesh(usize),
    Slot(usize),
    Group { part: usize, group: usize },
}

impl DrawGroup {
    // An explicit pose may supply priorities outside the authored animation range.
    pub(super) fn order_bounds(
        &self,
        authored: (i32, i32),
        frame: &crate::DrawableFrame,
    ) -> (i32, i32) {
        let bounds = self
            .slots
            .iter()
            .filter_map(|&i| frame.slot_draw_orders.get(i))
            .fold(authored, |(min, max), &order| {
                (min.min(order), max.max(order))
            });
        if frame.mesh_draw_orders.is_empty() {
            return bounds;
        }
        self.members
            .iter()
            .filter_map(|member| match *member {
                DrawingMember::Mesh(i) => frame.mesh_draw_orders.get(i).copied().flatten(),
                _ => None,
            })
            .fold(bounds, |(min, max), order| (min.min(order), max.max(order)))
    }
}

impl DrawingMember {
    pub(super) fn order(self, frame: &crate::DrawableFrame) -> Option<i32> {
        match self {
            Self::Mesh(i) => frame.drawables.get(i).map(|d| d.draw_order),
            Self::Slot(i) => frame.slot_draw_orders.get(i).copied(),
            Self::Group { part, .. } => frame.part_draw_orders.get(part).copied(),
        }
    }
}

impl crate::state::DocumentState {
    /// Setup priorities in back-to-front order, using the renderer's group
    /// membership, integer sampling and stable ties. Attached meshes are
    /// represented by their slot, including when the slot starts hidden.
    pub fn setup_drawing_group(&self, anchor: &str) -> Result<Vec<(&str, i32)>, crate::Status> {
        use crate::draw_order::sampled_order;
        let prepared = self.prepared_evaluation().map_err(Clone::clone)?;
        let id = |member: DrawingMember| match member {
            DrawingMember::Mesh(i) => self.mesh_order()[i].as_str(),
            DrawingMember::Slot(i) => self.rig().unwrap().slots[i].id.as_str(),
            DrawingMember::Group { part, .. } => prepared.drawing_part_id(part),
        };
        let group = prepared
            .layout
            .groups
            .iter()
            .find(|g| g.members.iter().any(|&member| id(member) == anchor))
            .ok_or_else(|| crate::Status::error("INVALID_DRAW_ORDER", anchor))?;
        let mut rows = group
            .members
            .iter()
            .map(|&member| {
                let key = id(member);
                let order = match member {
                    DrawingMember::Mesh(i) => {
                        sampled_order(self.mesh(key).unwrap().draw_order.unwrap_or(i as f32))
                    }
                    DrawingMember::Slot(i) => self.rig().unwrap().slots[i].draw_order,
                    DrawingMember::Group { .. } => {
                        sampled_order(self.part(key).unwrap().draw_order)
                    }
                };
                (key, order)
            })
            .collect::<Vec<_>>();
        rows.sort_by_key(|row| row.1);
        Ok(rows)
    }
}

impl PreparedEvaluation {
    /// Foreground-first neighbors only. A group's own priority belongs to its parent.
    pub fn drawing_members(
        &self,
        group: usize,
        frame: &crate::DrawableFrame,
    ) -> Vec<(DrawingMember, i32)> {
        self.ranked_members(group, frame)
            .into_iter()
            .map(|(member, value, _)| (member, value))
            .collect()
    }

    fn ranked_members(
        &self,
        index: usize,
        frame: &crate::DrawableFrame,
    ) -> Vec<(DrawingMember, i32, usize)> {
        let Some(group) = self.layout.groups.get(index) else {
            return vec![];
        };
        let mut rows: Vec<_> = group
            .members
            .iter()
            .enumerate()
            .filter_map(|(i, &member)| {
                let order = member.order(frame)?;
                let tie = match member {
                    DrawingMember::Slot(slot) => frame
                        .slot_members
                        .get(slot)
                        .copied()
                        .flatten()
                        .and_then(|attachment| {
                            group.legacy_attachment_positions.get(&(i, attachment))
                        })
                        .copied(),
                    _ => None,
                }
                .unwrap_or(group.member_positions[i]);
                Some((member, order, tie))
            })
            .collect();
        let (min, max) = group.order_bounds(self.group_bounds[index], frame);
        rows.sort_unstable_by_key(|&(_, order, tie)| {
            std::cmp::Reverse((order.clamp(min, max), tie))
        });
        rows
    }

    /// Numeric priority that moves one member to the target row, preserving every neighbor.
    /// Equal priorities can share a position only when their stable tie order permits it.
    pub fn priority_for_move(
        &self,
        group: usize,
        frame: &crate::DrawableFrame,
        source: DrawingMember,
        target: DrawingMember,
    ) -> Option<i32> {
        let mut rows = self.ranked_members(group, frame);
        let from = rows.iter().position(|r| r.0 == source)?;
        let to = rows.iter().position(|r| r.0 == target)?;
        if from == to {
            return None;
        }
        let target_priority = rows[to].1;
        let (_, _, tie) = rows.remove(from);
        let (group_min, group_max) =
            self.layout.groups[group].order_bounds(self.group_bounds[group], frame);
        let limit = |&(_, order, _): &(DrawingMember, i32, usize)| {
            i64::from(order.clamp(group_min, group_max))
        };
        let min = rows.get(to).map_or(i64::from(i32::MIN), |below| {
            limit(below) + i64::from(tie <= below.2)
        });
        let max = to
            .checked_sub(1)
            .and_then(|i| rows.get(i))
            .map_or(i64::from(i32::MAX), |above| {
                limit(above) - i64::from(tie >= above.2)
            });
        if min > max {
            return None;
        }
        i32::try_from(i64::from(target_priority).clamp(min, max)).ok()
    }

    pub fn drawing_part_id(&self, index: usize) -> &str {
        &self.layout.parts[index]
    }
}

pub(super) fn prepare_groups(
    doc: &impl EvaluationModel,
    groups: &[crate::draw_order::DrawOrderGroup],
    meshes: &HashMap<String, usize>,
    part_slots: &HashMap<String, usize>,
    order_slots: &HashMap<String, usize>,
    offscreen_slots: &HashMap<String, usize>,
) -> Vec<DrawGroup> {
    let totals = crate::draw_order::descendant_counts_with_offscreens(doc, groups);
    let group_indices: HashMap<_, _> = groups
        .iter()
        .enumerate()
        .map(|(i, g)| (g.owner.as_str(), i))
        .collect();
    let mut mesh_slots = HashMap::new();
    let mut owned_slots = vec![Vec::new(); groups.len()];
    if let Some(rig) = doc.rig() {
        for (i, slot) in rig.slots.iter().enumerate() {
            for (member_index, member) in slot.members.iter().enumerate() {
                if let Some(mesh) = member.mesh_id() {
                    mesh_slots.insert(mesh, (i, member_index, slot.legacy_attachment_ties));
                }
            }
            let mut owner = rig.bone_part(&slot.bone_id).unwrap_or("");
            while !group_indices.contains_key(owner) {
                owner = doc.get_part(owner).map_or("", |p| p.parent_id.as_str());
            }
            owned_slots[group_indices[owner]].push(i);
        }
    }
    groups
        .iter()
        .enumerate()
        .map(|(i, group)| {
            let mut members = Vec::new();
            let mut slot_members = HashMap::new();
            let mut member_positions = Vec::new();
            let mut legacy_attachment_positions = HashMap::new();
            let mut items = Vec::with_capacity(group.items.len());
            for (position, id) in group.items.iter().enumerate() {
                let mut tie = position;
                let (source, member) = if let Some(&mesh) = meshes.get(id) {
                    let member = match mesh_slots.get(id.as_str()) {
                        Some(&(slot, attachment, legacy)) => {
                            let member = *slot_members.entry(slot).or_insert_with(|| {
                                members.push(DrawingMember::Slot(slot));
                                member_positions.push(position);
                                members.len() - 1
                            });
                            if legacy {
                                legacy_attachment_positions.insert((member, attachment), position);
                            } else {
                                tie = member_positions[member];
                            }
                            member
                        }
                        None => {
                            members.push(DrawingMember::Mesh(mesh));
                            member_positions.push(position);
                            members.len() - 1
                        }
                    };
                    (DrawItemSource::Mesh(mesh), member)
                } else {
                    let part = part_slots[id];
                    member_positions.push(position);
                    members.push(DrawingMember::Group {
                        part,
                        group: group_indices[id.as_str()],
                    });
                    (DrawItemSource::Part(part), members.len() - 1)
                };
                items.push(DrawItem {
                    source,
                    member,
                    tie,
                    order_slot: order_slots[id],
                    descendants: totals.get(id.as_str()).copied().unwrap_or(1) as i32,
                    offscreen: doc.offscreen_for_part(id).map(|os| offscreen_slots[&os.id]),
                });
            }
            let num_positioned = members.len();
            members.extend(
                owned_slots[i]
                    .iter()
                    .filter(|slot| !slot_members.contains_key(slot))
                    .map(|&slot| DrawingMember::Slot(slot)),
            );
            member_positions.extend((group.items.len()..).take(members.len() - num_positioned));
            DrawGroup {
                slots: std::mem::take(&mut owned_slots[i]),
                member_positions,
                legacy_attachment_positions,
                owner: order_slots[&group.owner],
                members,
                items,
            }
        })
        .collect()
}

impl PreparedEvaluation {
    /// Extract drawing relationships without evaluating a frame at each attachment key.
    pub fn playback_group_parts(&self) -> Vec<String> {
        let mut parts = vec![String::new(); self.layout.groups.len()];
        for g in &self.layout.groups {
            for item in &g.members {
                if let DrawingMember::Group { part, group } = *item {
                    parts[group].clone_from(&self.layout.parts[part]);
                }
            }
        }
        parts
    }
    pub fn playback_geometry(
        &self,
        doc: &impl EvaluationModel,
    ) -> (
        Vec<zipzi_eval::model::MeshInput>,
        Vec<Vec<zipzi_eval::model::DrawingItem>>,
    ) {
        use crate::draw_order::sampled_order;
        use zipzi_eval::model::{DrawingItem, Member, MeshInput};
        let mut parts = Vec::new();
        let mut enabled = Vec::new();
        for (i, id) in self.layout.parts.iter().enumerate() {
            let part = doc.get_part(id).expect("prepared part");
            parts.push(sampled_order(part.draw_order));
            enabled.push(
                part.enabled && self.layout.part_parents[i].is_none_or(|parent| enabled[parent]),
            );
        }
        let meshes = doc
            .mesh_order()
            .iter()
            .enumerate()
            .map(|(i, id)| {
                let mut mesh = doc.get_mesh(id).expect("prepared mesh").clone();
                mesh.enabled &= self.layout.mesh_parents[i]
                    .0
                    .is_none_or(|part| enabled[part]);
                let order = sampled_order(mesh.draw_order.unwrap_or(i as f32));
                let indices = self.layout.geometry[i].indices.to_vec();
                MeshInput {
                    mesh,
                    indices,
                    order,
                }
            })
            .collect();
        let groups = self
            .layout
            .groups
            .iter()
            .map(|g| {
                g.members
                    .iter()
                    .enumerate()
                    .map(|(i, m)| {
                        let (member, order) = match *m {
                            DrawingMember::Slot(s) => (Member::Slot(s), 0),
                            DrawingMember::Mesh(k) => (Member::Mesh(k), 0),
                            DrawingMember::Group { part, group } => {
                                (Member::Group(group), parts[part])
                            }
                        };
                        let mut alternatives: Vec<_> = g
                            .legacy_attachment_positions
                            .iter()
                            .filter_map(|(&(j, k), &tie)| (i == j).then_some((k, tie)))
                            .collect();
                        alternatives.sort_unstable();
                        DrawingItem {
                            member,
                            order,
                            tie: g.member_positions[i],
                            alternatives,
                        }
                    })
                    .collect()
            })
            .collect();
        (meshes, groups)
    }
}
