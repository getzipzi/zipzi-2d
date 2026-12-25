//! Bind constraint inputs independently of motion programs and host state.
use super::*;
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct Binding {
    /// Bone index, or slot index for Path.
    pub target: usize,
    pub source: usize,
    pub bones: Arc<[usize]>,
    skins: Arc<[usize]>,
}

impl Binding {
    pub(crate) fn prepare(
        rig: &Skeleton,
        c: &RigConstraint,
        tree: &BoneTree,
        slots: &HashMap<String, usize>,
    ) -> Result<Self, Status> {
        let ids = tree.indices();
        let bone = |id: &str| {
            ids.get(id)
                .copied()
                .ok_or_else(|| Status::error("INVALID_CONSTRAINT", id))
        };
        let (target, bones) = match &c.kind {
            ConstraintKind::Function { .. } => {
                validate_rotation_step(c, rig)?;
                (
                    0,
                    c.bones
                        .iter()
                        .map(|id| bone(id))
                        .collect::<Result<_, _>>()?,
                )
            }
            ConstraintKind::Slider { source, .. } => {
                if !c.bones.is_empty()
                    || c.setup.iter().any(|(ch, v)| {
                        !matches!(ch, ConstraintChannel::Mix | ConstraintChannel::Time)
                            || !v.is_finite()
                    })
                {
                    return Err(Status::error("INVALID_SLIDER", &c.name));
                }
                let driver = match source {
                    SliderSource::Manual => 0,
                    SliderSource::Bone {
                        bone: id,
                        from,
                        to,
                        scale,
                        max,
                        ..
                    } => {
                        if ![from, to, scale].iter().all(|v| v.is_finite())
                            || max.is_some_and(|v| !v.is_finite())
                        {
                            return Err(Status::error("INVALID_SLIDER_MAPPING", &c.name));
                        }
                        bone(id)?
                    }
                };
                // Driven indices are filled after binding the motion.
                (driver, Vec::new())
            }
            _ => bind_constraint(c, tree, ids, slots)?,
        };
        let source = if matches!(c.kind, ConstraintKind::Path { .. }) {
            bone(&rig.slots[target].bone_id)?
        } else {
            target
        };
        let skins = rig
            .skins
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                rig.skin_constraints
                    .get(&s.id)
                    .is_some_and(|v| v.contains(&c.id))
                    .then_some(i)
            })
            .collect();
        Ok(Self {
            target,
            source,
            bones: bones.into(),
            skins,
        })
    }
    #[inline]
    pub fn enabled(&self, c: &RigConstraint, active_bones: &[bool], layers: &[usize]) -> bool {
        active(c, self.source, active_bones, || {
            self.skins.iter().any(|s| layers.contains(s))
        })
    }
}

pub trait Simulation {
    fn springs(&mut self) -> &mut SkeletalPhysics;
}

/// All hosts evaluate the parent chain once, then visit constraints in source
/// order. The host supplies channel storage, trace sinks and motion programs.
/// A skipped step still gets a visit to suspend simulation and record the skip.
#[inline]
pub fn solve<'a, S: Simulation>(
    tree: &BoneTree,
    lengths: &[f32],
    base: &[BoneLocal],
    locals: &mut Vec<BoneLocal>,
    worlds: &mut Vec<BoneWorld>,
    steps: impl ExactSizeIterator<Item = (&'a RigConstraint, &'a Binding)>,
    active: &[bool],
    layers: &[usize],
    terminal: Option<usize>,
    mut state: Option<&mut S>,
    mut visit: impl FnMut(usize, Option<Pose<'_>>, Option<&mut S>) -> Result<(), Status>,
) -> Result<(), Status> {
    tree.evaluate_into(base, worlds)?;
    if steps.len() == 0 {
        return Ok(());
    }
    locals.clear();
    locals.extend_from_slice(base);
    for (i, (c, step)) in steps.enumerate() {
        let enabled = step.enabled(c, active, layers);
        if !enabled && matches!(c.kind, ConstraintKind::Physics(_)) {
            if let Some(s) = state.as_deref_mut() {
                s.springs().skip_constraint(&c.id);
            }
        }
        visit(
            i,
            enabled.then_some(Pose {
                terminal_path: terminal == Some(i),
                tree,
                lengths,
                authored_locals: base,
                locals,
                worlds,
            }),
            state.as_deref_mut(),
        )?;
    }
    if worlds.iter().any(|w| {
        w.origin
            .iter()
            .chain(&w.x_axis)
            .chain(&w.y_axis)
            .any(|v| !v.is_finite())
    }) {
        return Err(Status::error(
            "INVALID_BONE_POSE",
            "Non-finite constrained transform",
        ));
    }
    Ok(())
}

use crate::physics::{BonePhysicsOffset, SkeletalPhysics};
pub enum PhysicsInput<'a> {
    Advance(&'a mut SkeletalPhysics, f64),
    Display(Option<BonePhysicsOffset>),
}

impl Binding {
    pub fn spatial(&self, c: &RigConstraint, pose: &mut Pose<'_>, values: &Values<'_>) -> bool {
        match &c.kind {
            ConstraintKind::Ik { scale_y } => {
                let Some(mix) = ik_mix(&self.bones, pose.tree, values) else {
                    return false;
                };
                apply_ik(pose, &self.bones, self.target, mix, values, *scale_y);
                true
            }
            ConstraintKind::Transform { .. } => apply_transform(
                pose,
                &self.bones,
                self.target,
                &c.kind,
                c.legacy_spine_42,
                values,
            ),
            _ => unreachable!(),
        }
    }

    pub fn path(
        &self,
        c: &RigConstraint,
        pose: &mut Pose<'_>,
        values: &Values<'_>,
        kind: &ControlKind,
        points: &[V],
        scratch: &mut path::Workspace,
    ) -> bool {
        let ConstraintKind::Path {
            position_percent,
            spacing,
            rotation,
            offset,
        } = &c.kind
        else {
            unreachable!()
        };
        let ControlKind::Path {
            closed,
            constant_speed,
            lengths,
        } = kind
        else {
            return false;
        };
        let slot = pose.worlds[self.source];
        path::apply(
            scratch,
            pose,
            &self.bones,
            points,
            *closed,
            *constant_speed,
            lengths,
            *position_percent,
            *spacing,
            *rotation,
            *offset,
            slot,
            values,
        )
    }

    pub fn physics(
        &self,
        c: &RigConstraint,
        pose: &mut Pose<'_>,
        values: &Values<'_>,
        input: PhysicsInput<'_>,
        observe: impl FnOnce(f64, u32),
    ) -> Result<Option<BonePhysicsOffset>, Status> {
        let ConstraintKind::Physics(config) = &c.kind else {
            unreachable!()
        };
        let mix = values.get(ConstraintChannel::Mix, 1.);
        if mix == 0. {
            if let PhysicsInput::Advance(state, _) = input {
                state.skip_constraint(&c.id);
            }
            return Ok(None);
        }
        let i = self.target;
        let before = pose.worlds[i];
        let offset = match input {
            PhysicsInput::Advance(state, time) => state.spring(&c.id).advance(
                &mut pose.worlds[i],
                pose.lengths[i].into(),
                config,
                values,
                time,
                observe,
            )?,
            PhysicsInput::Display(Some(offset)) => {
                offset.apply(&mut pose.worlds[i], config, mix);
                offset
            }
            PhysicsInput::Display(None) => return Ok(None),
        };
        if before != pose.worlds[i] {
            pose.recover_local(i);
            pose.descendants(i);
        }
        Ok(Some(offset))
    }
}
