//! Borrowed document identities used by skeletal hierarchy and reference queries.
use super::{
    AttachmentTrack, Channel, ConstraintKind, DrawOrderKey, MeshSkinning, SkeletalKeyTrack,
    Skeleton,
};
use crate::document::{HierarchyOrder, MotionTrackView};
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum SkeletalNode<'a> {
    Bone(&'a str),
    Slot(&'a str),
    Placeholder(&'a str),
    Mesh(&'a str),
    Texture(&'a str),
    Control(&'a str),
    Skin(&'a str),
    Constraint(&'a str),
    Motion(&'a str),
}

impl<'a> SkeletalNode<'a> {
    pub fn id(self) -> &'a str {
        use SkeletalNode::*;
        match self {
            Bone(id) | Slot(id) | Placeholder(id) | Mesh(id) | Texture(id) | Control(id)
            | Skin(id) | Constraint(id) | Motion(id) => id,
        }
    }

    fn member(id: &'a str, is_mesh: &impl Fn(&str) -> bool) -> Self {
        if is_mesh(id) {
            Self::Mesh(id)
        } else {
            Self::Control(id)
        }
    }
}

impl Skeleton {
    /// The organizational edges in the bone tree. Space parents are tracked separately.
    pub fn visit_rig_parents<'a>(
        &'a self,
        order: &'a HierarchyOrder,
        mut visit: impl FnMut(SkeletalNode<'a>, SkeletalNode<'a>),
    ) {
        use SkeletalNode::*;
        for bone in &self.bones {
            if let Some(parent) = &bone.parent_id {
                visit(Bone(&bone.id), Bone(parent));
            }
        }
        for slot in &self.slots {
            visit(Slot(&slot.id), Bone(&slot.bone_id));
            for placeholder in &slot.placeholders {
                visit(Placeholder(&placeholder.id), Slot(&slot.id));
            }
            for member in &slot.members {
                let node = match member.mesh_id() {
                    Some(id) => Mesh(id),
                    None => Control(member.target_id()),
                };
                visit(node, Slot(&slot.id));
            }
        }
        for (mesh, bone) in &order.mesh_bone_owners {
            visit(Mesh(mesh), Bone(bone));
        }
    }

    /// Non-hierarchy links for Slot selection, Skin mappings, sequences and constraints.
    pub fn visit_skeletal_references<'a>(
        &'a self,
        is_mesh: impl Fn(&str) -> bool,
        mut visit: impl FnMut(SkeletalNode<'a>, SkeletalNode<'a>, &'a str),
    ) {
        use SkeletalNode::*;
        for slot in &self.slots {
            if let Some(id) = &slot.setup_placeholder_id {
                visit(Slot(&slot.id), Placeholder(id), "setup placeholder");
            }
            for member in &slot.members {
                if let Some(sequence) = member.sequence() {
                    let mut assets = HashSet::new();
                    for frame in &sequence.frames {
                        if assets.insert(&frame.asset) {
                            visit(
                                Mesh(member.target_id()),
                                Texture(&frame.asset),
                                "sequence frame",
                            );
                        }
                    }
                }
                if let Some(source) = member.timeline_source() {
                    visit(
                        Mesh(member.target_id()),
                        SkeletalNode::member(source, &is_mesh),
                        "deform source",
                    );
                }
            }
        }
        for skin in &self.skins {
            let source = Skin(&skin.id);
            let mut slots = HashSet::new();
            for entry in &skin.entries {
                if slots.insert(&entry.slot_id) {
                    visit(source, Slot(&entry.slot_id), "");
                }
                visit(source, Placeholder(&entry.placeholder_id), "");
                visit(
                    source,
                    SkeletalNode::member(&entry.target_id, &is_mesh),
                    &entry.placeholder_id,
                );
            }
            for id in self.skin_bones.get(&skin.id).into_iter().flatten() {
                visit(source, Bone(id), "activates");
            }
            for id in self.skin_constraints.get(&skin.id).into_iter().flatten() {
                visit(source, Constraint(id), "activates");
            }
        }
        for constraint in &self.constraints {
            let source = Constraint(&constraint.id);
            if let ConstraintKind::Function { inputs, after, .. } = &constraint.kind {
                for arg in inputs.values() {
                    if let super::SolverSource::LocalRotation { bone } = arg {
                        visit(source, Bone(bone), "driver");
                    }
                }
                if let Some(id) = after {
                    visit(source, Constraint(id), "after");
                }
            } else if !constraint.target.is_empty() {
                let target = if let ConstraintKind::Slider { source: input, .. } = &constraint.kind
                {
                    if let super::SliderSource::Bone { bone, .. } = input {
                        visit(source, Bone(bone), "driver");
                    }
                    Motion(&constraint.target)
                } else if matches!(constraint.kind, ConstraintKind::Path { .. }) {
                    Slot(&constraint.target)
                } else {
                    Bone(&constraint.target)
                };
                visit(source, target, "");
            }
            for id in &constraint.bones {
                visit(source, Bone(id), "");
            }
        }
    }
}

impl AttachmentTrack {
    pub fn selected_placeholders(&self) -> impl Iterator<Item = &str> {
        let mut seen = HashSet::new();
        self.keys
            .iter()
            .filter_map(|key| key.placeholder_id.as_deref())
            .filter(move |id| seen.insert(*id))
    }
}

impl MeshSkinning {
    /// A zero-weight entry still references its bone, but does not deform geometry.
    pub fn referenced_bones(&self) -> BTreeMap<&str, bool> {
        let mut active = BTreeMap::new();
        for bind in self
            .vertices
            .iter()
            .flat_map(|v| &v.influences)
            .map(|i| &i.bind)
        {
            *active.entry(bind.bone_id.as_str()).or_default() |= bind.weight > 0.;
        }
        active
    }

    pub fn references_bone(&self, bone: &str) -> bool {
        self.vertices
            .iter()
            .flat_map(|v| &v.influences)
            .any(|i| i.bind.bone_id == bone)
    }
}

impl SkeletalKeyTrack<DrawOrderKey> {
    pub fn draw_order_targets(&self) -> impl Iterator<Item = SkeletalNode<'_>> {
        let mut seen = HashSet::new();
        self.keys
            .iter()
            .flat_map(|key| {
                key.values
                    .keys()
                    .map(|id| SkeletalNode::Slot(id))
                    .chain(key.mesh_values.keys().map(|id| SkeletalNode::Mesh(id)))
            })
            .filter(move |target| seen.insert(*target))
    }
}

impl<'a> MotionTrackView<'a> {
    /// Resolved objects written by a skeletal track. A draw-order track can drive many objects.
    pub fn visit_skeletal_targets(
        self,
        is_mesh: impl Fn(&str) -> bool,
        mut visit: impl FnMut(SkeletalNode<'a>),
    ) {
        use SkeletalNode::*;
        match self {
            Self::Curve(_) => {}
            Self::Scalar(track) => visit(match track.channel {
                Channel::Bone(_) => Bone(&track.target),
                Channel::Constraint(_) => Constraint(&track.target),
                Channel::SlotRed
                | Channel::SlotGreen
                | Channel::SlotBlue
                | Channel::SlotAlpha
                | Channel::SlotDarkRed
                | Channel::SlotDarkGreen
                | Channel::SlotDarkBlue => Slot(&track.target),
            }),
            Self::Attachment(track) => visit(Slot(&track.slot)),
            Self::DrawOrder(track) => track.draw_order_targets().for_each(visit),
            Self::PhysicsReset(id, _) => visit(Constraint(id)),
            Self::Sequence(id, _) | Self::SourceDeform(id, _) => {
                visit(SkeletalNode::member(id, &is_mesh))
            }
            Self::MeshDeform(id, _) => visit(Mesh(id)),
        }
    }
}
