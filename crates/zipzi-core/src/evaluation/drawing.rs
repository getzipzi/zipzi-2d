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
    min_order: i32,
    max_order: i32,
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
    pub(super) fn order_bounds(&self, frame: &crate::DrawableFrame) -> (i32, i32) {
        let bounds = self
            .slots
            .iter()
            .filter_map(|&i| frame.slot_draw_orders.get(i))
            .fold((self.min_order, self.max_order), |(min, max), &order| {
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
        group: usize,
        frame: &crate::DrawableFrame,
    ) -> Vec<(DrawingMember, i32, usize)> {
        let Some(group) = self.layout.groups.get(group) else {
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
        let (min, max) = group.order_bounds(frame);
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
        let (group_min, group_max) = self.layout.groups[group].order_bounds(frame);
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
    meshes: &HashMap<String, usize>,
    part_slots: &HashMap<String, usize>,
    order_slots: &HashMap<String, usize>,
    offscreen_slots: &HashMap<String, usize>,
) -> Vec<DrawGroup> {
    let groups = crate::draw_order::resolved_groups(doc);
    let totals = crate::draw_order::descendant_counts_with_offscreens(doc, &groups);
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
                min_order: group.min_order,
                max_order: group.max_order,
                members,
                items,
            }
        })
        .collect()
}
