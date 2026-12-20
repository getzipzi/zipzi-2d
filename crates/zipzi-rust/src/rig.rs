//! Immutable indexed constraints. Tooling resolves IDs and setup skins once.
//! A discrete layout holds one optional shape index per animated path slot.
use crate::{tracks::Channels, wire::invalid, BoneWorld, Status};
use std::collections::BTreeMap;
use zipzi_api_derive::BinaryWire;
use zipzi_contract::skeleton::{
    Bone, BoneLocal, ConstraintChannel, ConstraintKind, ControlKind, ControlShape,
};
use zipzi_eval::{
    constraints::{self, Pose, Values},
    skinning::PreparedSkinning,
    BoneTree,
};

#[derive(BinaryWire)]
pub(crate) struct Plan {
    pub bones: Vec<Bone>,
    steps: Vec<Step>,
    paths: Vec<Path>,
    path_slots: usize,
}

#[derive(BinaryWire)]
struct Step {
    id: String,
    target: usize,
    bones: Vec<usize>,
    setup: BTreeMap<ConstraintChannel, f32>,
    kind: ConstraintKind,
    legacy: bool,
}

#[derive(BinaryWire)]
struct Path {
    slot_bone: usize,
    shape: ControlShape,
}

#[cfg(feature = "authoring")]
mod compile {
    use super::*;
    use std::collections::HashMap;
    use zipzi_core::skeleton::{PreparedRig, RigPoseInput, Skeleton, SlotSelection};
    pub(crate) struct Bindings<'a> {
        source: &'a Skeleton,
        plan: Plan,
        slots: Vec<(usize, usize)>,
        shapes: HashMap<(usize, usize), usize>,
    }
    impl<'a> Bindings<'a> {
        pub fn new(
            source: &'a Skeleton,
            prepared: &PreparedRig,
            indices: &HashMap<&str, usize>,
        ) -> Result<Self, Status> {
            let active = prepared.active_bones(Default::default())?;
            let bone = |id: &str| {
                indices
                    .get(id)
                    .copied()
                    .ok_or_else(|| invalid("Missing constraint bone"))
            };
            let mut steps = Vec::new();
            let mut slots = Vec::new();
            for c in &source.constraints {
                if c.skin_required
                    && !source.setup_skins.iter().any(|s| {
                        source
                            .skin_constraints
                            .get(s)
                            .is_some_and(|cs| cs.contains(&c.id))
                    })
                {
                    continue;
                }
                let target = if matches!(c.kind, ConstraintKind::Path { .. }) {
                    let i = source
                        .slots
                        .iter()
                        .position(|s| s.id == c.target)
                        .ok_or_else(|| invalid("Missing path slot"))?;
                    let b = bone(&source.slots[i].bone_id)?;
                    if !active[b] {
                        continue;
                    }
                    slots
                        .iter()
                        .position(|&(index, _)| index == i)
                        .unwrap_or_else(|| {
                            slots.push((i, b));
                            slots.len() - 1
                        })
                } else {
                    let b = bone(&c.target)?;
                    if !active[b] {
                        continue;
                    }
                    b
                };
                steps.push(Step {
                    id: c.id.clone(),
                    target,
                    bones: c.bones.iter().map(|s| bone(s)).collect::<Result<_, _>>()?,
                    setup: c.setup.clone(),
                    kind: c.kind.clone(),
                    legacy: c.legacy_spine_42,
                });
            }
            Ok(Self {
                source,
                plan: Plan {
                    bones: source.bones.clone(),
                    steps,
                    paths: vec![],
                    path_slots: slots.len(),
                },
                slots,
                shapes: HashMap::new(),
            })
        }
        pub fn select(
            &mut self,
            prepared: &PreparedRig,
            slots: &[SlotSelection<'_>],
        ) -> Result<Vec<Option<usize>>, Status> {
            if self.slots.is_empty() {
                return Ok(Vec::new());
            }
            let selected = prepared.pose_members(RigPoseInput {
                slots,
                ..Default::default()
            })?;
            let mut bindings = Vec::with_capacity(self.slots.len());
            for &(slot, slot_bone) in &self.slots {
                bindings.push(selected[slot].and_then(|member| {
                    let shape = self.source.slots[slot].members[member].control()?;
                    if !matches!(shape.kind, ControlKind::Path { .. }) {
                        return None;
                    }
                    Some(*self.shapes.entry((slot, member)).or_insert_with(|| {
                        self.plan.paths.push(Path {
                            slot_bone,
                            shape: shape.clone(),
                        });
                        self.plan.paths.len() - 1
                    }))
                }));
            }
            Ok(bindings)
        }
        pub fn finish(self) -> Plan {
            self.plan
        }
    }
}
#[cfg(feature = "authoring")]
pub(crate) use compile::Bindings;

pub(crate) struct Rig {
    pub tree: BoneTree,
    lengths: Vec<f32>,
    skinning: Vec<Option<PreparedSkinning>>,
    terminal: Option<usize>,
}

impl Plan {
    pub fn validate_layout(&self, slots: &[Option<usize>]) -> Result<(), Status> {
        if slots.len() != self.path_slots || slots.iter().flatten().any(|&i| i >= self.paths.len())
        {
            return Err(invalid("Invalid path binding"));
        }
        Ok(())
    }
    pub fn prepare(&self) -> Result<Rig, Status> {
        let tree = BoneTree::prepare(&self.bones)?;
        let n = self.bones.len();
        for step in &self.steps {
            if step.bones.is_empty() || step.bones.iter().any(|&i| i >= n) {
                return Err(invalid("Invalid driven bone"));
            }
            let valid = match &step.kind {
                ConstraintKind::Ik { .. } => {
                    step.target < n
                        && (step.bones.len() == 1
                            || step.bones.len() == 2
                                && tree.parent(step.bones[1]) == Some(step.bones[0]))
                }
                ConstraintKind::Transform { .. } => step.target < n,
                ConstraintKind::Path { .. } => step.target < self.path_slots,
                _ => false,
            };
            if !valid {
                return Err(invalid("Invalid constraint"));
            }
        }
        let mut skinning = Vec::with_capacity(self.paths.len());
        if !self.paths.is_empty() {
            let indices = self
                .bones
                .iter()
                .enumerate()
                .map(|(i, b)| (b.id.as_str(), i))
                .collect();
            for path in &self.paths {
                let shape = &path.shape;
                if path.slot_bone >= n
                    || !matches!(shape.kind, ControlKind::Path { .. })
                    || (shape.skinning.is_some() && shape.vertex_ids.len() != shape.vertices.len())
                {
                    return Err(invalid("Invalid path geometry"));
                }
                skinning.push(
                    shape
                        .skinning
                        .as_ref()
                        .map(|skin| {
                            PreparedSkinning::new("path", &shape.vertex_ids, skin, &indices)
                        })
                        .transpose()?,
                );
            }
        }
        let terminal =
            constraints::terminal_path(&self.steps, &tree, |s| (&s.kind, s.target, &s.bones));
        Ok(Rig {
            tree,
            terminal,
            skinning,
            lengths: self.bones.iter().map(|b| b.length).collect(),
        })
    }
}
impl Rig {
    pub fn evaluate_into(
        &self,
        plan: &Plan,
        slots: &[Option<usize>],
        locals: &[BoneLocal],
        channels: &Channels,
        worlds: &mut Vec<BoneWorld>,
        scratch: &mut Vec<BoneLocal>,
    ) -> Result<(), Status> {
        self.tree.evaluate_into(locals, worlds)?;
        if plan.steps.is_empty() {
            return Ok(());
        }
        scratch.clear();
        scratch.extend_from_slice(locals);
        let mut pose = Pose {
            tree: &self.tree,
            locals: scratch,
            worlds,
            lengths: &self.lengths,
            authored_locals: locals,
            terminal_path: false,
        };
        for (i, step) in plan.steps.iter().enumerate() {
            let values = Values {
                setup: &step.setup,
                animated: channels.get(&step.id),
                driven: None,
            };
            match &step.kind {
                ConstraintKind::Ik { scale_y } => {
                    if let Some(mix) = constraints::ik_mix(&step.bones, &self.tree, &values) {
                        constraints::apply_ik(
                            &mut pose,
                            &step.bones,
                            step.target,
                            mix,
                            &values,
                            *scale_y,
                        );
                    }
                }
                ConstraintKind::Transform { .. } => {
                    constraints::apply_transform(
                        &mut pose,
                        &step.bones,
                        step.target,
                        &step.kind,
                        step.legacy,
                        &values,
                    );
                }
                ConstraintKind::Path {
                    position_percent,
                    spacing,
                    rotation,
                    offset,
                } => {
                    let Some(p) = slots[step.target] else {
                        continue;
                    };
                    let path = &plan.paths[p];
                    let slot = pose.worlds[path.slot_bone];
                    let shape = &path.shape;
                    let ControlKind::Path {
                        closed,
                        constant_speed,
                        lengths,
                    } = &shape.kind
                    else {
                        return Err(invalid("Missing path"));
                    };
                    let points: Vec<_> = if let Some(skin) = &self.skinning[p] {
                        let mut v = shape.vertices.clone();
                        skin.apply_bind_points(pose.worlds, &mut v);
                        v.iter().map(|p| [p.x as f64, p.y as f64]).collect()
                    } else {
                        shape
                            .vertices
                            .iter()
                            .map(|p| slot.point([p.x as f64, p.y as f64]))
                            .collect()
                    };
                    pose.terminal_path = self.terminal == Some(i);
                    constraints::path::apply(
                        &mut pose,
                        &step.bones,
                        &points,
                        *closed,
                        *constant_speed,
                        lengths,
                        *position_percent,
                        *spacing,
                        *rotation,
                        *offset,
                        slot,
                        &values,
                    );
                }
                _ => return Err(invalid("Unsupported constraint")),
            }
        }
        if worlds.iter().any(|w| {
            w.origin
                .iter()
                .chain(&w.x_axis)
                .chain(&w.y_axis)
                .any(|v| !v.is_finite())
        }) {
            return Err(invalid("Non-finite world transform"));
        }
        Ok(())
    }
}
