//! A slider samples an already bound motion in constraint order. It never
//! advances a player, dispatches events or runs another rig solve.
use super::*;
use crate::function::{
    Arguments, FunctionDef, FunctionProgram, SampleValue, Target, Timeline, TimelineTarget,
};
use std::sync::Arc;

#[derive(Clone, Debug)]
enum Write {
    Bone(usize, BoneChannel),
    Control(String, ConstraintChannel, f32),
    Color(usize, String, usize),
    Sequence(String, usize, Vec<usize>),
}
#[derive(Clone, Debug)]
pub(super) struct Slider {
    program: Arc<FunctionProgram>,
    root: String,
    duration: f64,
    writes: Vec<(String, String, Write)>,
    pub(super) appearance: bool,
}
impl Slider {
    pub(super) fn bind(
        data: &mut RigConstraint,
        rig: &Skeleton,
        ids: &HashMap<&str, usize>,
        slots: &HashMap<String, usize>,
        program: Arc<FunctionProgram>,
        duration: f32,
        doc: &impl crate::evaluation::EvaluationModel,
    ) -> Result<Self, Status> {
        let motion = program
            .instances()
            .get(&data.target)
            .ok_or_else(|| Status::error("MISSING_SLIDER_MOTION", &data.target))?;
        let id = crate::function::slider_instance(&data.id);
        let inst = program
            .instances()
            .get(&id)
            .ok_or_else(|| Status::error("MISSING_SLIDER_INSTANCE", &id))?;
        let mut writes = Vec::new();
        let mut nested = Vec::new();
        let mut appearance = false;
        for app in &inst.applications {
            let invalid = || {
                Status::error(
                    "UNSUPPORTED_SLIDER_TARGET",
                    format!(
                        "{} / {} / {} / {:?}",
                        data.name, data.target, app.id, app.target
                    ),
                )
            };
            let write = match &app.target {
                Target::Timeline {
                    channel: TimelineTarget::Events,
                } => continue,
                t if let Some((target, channel)) = t.skeletal_channel() => match &channel {
                    Channel::Bone(ch) => {
                        let i = *ids.get(target.as_str()).ok_or_else(invalid)?;
                        if !data.bones.contains(target) {
                            data.bones.push(target.clone());
                        }
                        Write::Bone(i, *ch)
                    }
                    Channel::Constraint(
                        ch @ (ConstraintChannel::Time | ConstraintChannel::Mix),
                    ) => {
                        let dest = rig
                            .constraints
                            .iter()
                            .find(|c| {
                                c.id == *target
                                    && c.id != data.id
                                    && matches!(c.kind, ConstraintKind::Slider { .. })
                            })
                            .ok_or_else(invalid)?;
                        appearance = true;
                        Write::Control(
                            target.clone(),
                            *ch,
                            dest.setup.get(ch).copied().unwrap_or_default(),
                        )
                    }
                    Channel::Constraint(_) => return Err(invalid()),
                    ch => {
                        let i = *slots.get(target).ok_or_else(invalid)?;
                        let k = match ch {
                            Channel::SlotRed => 0,
                            Channel::SlotGreen => 1,
                            Channel::SlotBlue => 2,
                            Channel::SlotAlpha => 3,
                            Channel::SlotDarkRed => 4,
                            Channel::SlotDarkGreen => 5,
                            Channel::SlotDarkBlue => 6,
                            _ => unreachable!(),
                        };
                        appearance = true;
                        Write::Color(i, target.clone(), k)
                    }
                },
                Target::Property {
                    key:
                        crate::function::PropertyKey::Selection {
                            member: crate::function::StepTarget::Sequence { mesh: attachment },
                        },
                    ..
                } => {
                    rig.slot_member(attachment).ok_or_else(invalid)?;
                    let n = doc
                        .get_mesh(attachment)
                        .and_then(|m| m.sequence.as_ref())
                        .ok_or_else(invalid)?
                        .frames
                        .len();
                    let matching = rig
                        .slot_members()
                        .filter(|(_, m)| m.timeline_source().unwrap_or(m.target_id()) == attachment)
                        .map(|(slot, _)| slots[&slot.id])
                        .collect();
                    appearance = true;
                    Write::Sequence(attachment.clone(), n, matching)
                }
                _ => return Err(invalid()),
            };
            let group = if program.is_nested_output(&motion.function_id, &app.output_id)? {
                &mut nested
            } else {
                &mut writes
            };
            group.push((app.output_id.clone(), app.id.clone(), write));
        }
        writes.extend(nested);
        Ok(Self {
            root: inst.function_id.clone(),
            program,
            duration: duration.into(),
            writes,
            appearance,
        })
    }

    pub(super) fn writes_controls(&self) -> bool {
        self.writes
            .iter()
            .any(|(_, _, w)| matches!(w, Write::Control(..)))
    }
    pub(super) fn mark_effects(&self, active: &[bool], effects: &mut [BoneConstraintEffect]) {
        use TransformProperty as P;
        for (_, _, w) in &self.writes {
            if let Write::Bone(i, ch) = *w {
                if !active[i] {
                    continue;
                }
                effects[i].active = true;
                effects[i].drive(match ch {
                    BoneChannel::X => P::X,
                    BoneChannel::Y => P::Y,
                    BoneChannel::Rotation | BoneChannel::ShearX => P::Rotate,
                    BoneChannel::ScaleX => P::ScaleX,
                    BoneChannel::ScaleY => P::ScaleY,
                    BoneChannel::ShearY => P::ShearY,
                });
            }
        }
    }

    pub(super) fn time(
        &self,
        s: &Pose<'_>,
        driver: usize,
        source: &SliderSource,
        values: &Values<'_>,
        looping: bool,
    ) -> (f64, f64) {
        match source {
            SliderSource::Manual => {
                let t = values.get(ConstraintChannel::Time, 0.);
                (t, t)
            }
            SliderSource::Bone {
                property,
                local,
                from,
                to,
                scale,
                ..
            } => {
                let input = s.kinematics.property(driver, *property, *local, &[0.; 6]);
                let t = to + (input - from) * scale;
                (
                    input,
                    if looping && self.duration > 0. {
                        self.duration + t % self.duration
                    } else {
                        t.max(0.)
                    },
                )
            }
        }
    }

    pub(super) fn apply(
        &self,
        s: &mut Pose<'_>,
        rig: &PreparedRig,
        selected: &[Option<usize>],
        active: &[bool],
        mut appearance: Option<&mut RigPoseChannels>,
        mut functions: Option<&mut RigFunctionTrace>,
        input: f64,
        time: f64,
        mix: f32,
        additive: bool,
        looping: bool,
    ) -> Result<(), Status> {
        if !time.is_finite() {
            return Err(Status::error("INVALID_SLIDER_TIME", &self.root));
        }
        // Round only after both signed remainders. A time just below the loop
        // boundary must still select the last discrete key, not the first.
        let mapped_time = time;
        let time = if self.duration == 0. {
            0.
        } else if looping {
            time % self.duration
        } else {
            time.min(self.duration)
        };
        if let Some(t) = functions.as_deref_mut() {
            t.slider(SliderStep {
                instance: self.root.clone(),
                input,
                mapped_time,
                sample_time: time,
                mix,
                additive,
            })?;
        }
        if time < 0. {
            return Ok(());
        }
        let outputs = self
            .writes
            .iter()
            .map(|(id, _, _)| id.as_str())
            .collect::<Vec<_>>();
        let samples = self.program.sample_outputs(
            &self.root,
            &Arguments::from([("time".into(), time as f32)]),
            &outputs,
        )?;
        let mut touched = Vec::new();
        for (id, app, write) in &self.writes {
            let mut observe = |before, value, after| -> Result<(), Status> {
                if let Some(t) = functions.as_deref_mut() {
                    let target = match write {
                        Write::Control(id, channel, _) => Some((id.clone(), *channel)),
                        _ => None,
                    };
                    t.write(app, target, before, value, after)?;
                }
                Ok(())
            };
            let sample = &samples[id];
            match (write, sample.value) {
                (_, SampleValue::Inactive) => continue,
                (Write::Bone(i, ch), SampleValue::Scalar { value, .. }) => {
                    let i = *i;
                    if !active[i] {
                        continue;
                    }
                    let setup = ch.value(s.kinematics.tree.setup()[i]);
                    let current = ch.value(s.kinematics.locals[i]);
                    let target = ch.compose(setup, value);
                    let v = if additive {
                        current + (target - setup) * mix
                    } else if mix == 1. {
                        target
                    } else {
                        let base = if matches!(ch, BoneChannel::ScaleX | BoneChannel::ScaleY) {
                            if target == 0. {
                                0.
                            } else {
                                current.abs() * target.signum()
                            }
                        } else {
                            current
                        };
                        base + (target - base) * mix
                    };
                    observe(Some(current), value, v)?;
                    ch.set(&mut s.kinematics.locals[i], v);
                    if !touched.contains(&i) {
                        touched.push(i);
                    }
                }
                (Write::Control(target, ch, setup), SampleValue::Scalar { value, .. }) => {
                    let channels = s.pending.entry(target.clone()).or_insert_with(|| {
                        s.incoming
                            .and_then(|c| c.constraints.get(target))
                            .cloned()
                            .unwrap_or_default()
                    });
                    let current = channels
                        .get(ch)
                        .or_else(|| s.driven?.channels.get(target)?.get(ch))
                        .unwrap_or(setup);
                    let result = if additive {
                        current + mix * value
                    } else if mix == 1. {
                        value
                    } else {
                        current + mix * (value - current)
                    };
                    if !result.is_finite() {
                        return Err(Status::error("INVALID_SLIDER_OUTPUT", id));
                    }
                    observe(Some(*current), value, result)?;
                    channels.insert(*ch, result);
                }
                (Write::Color(slot, id, k), SampleValue::Scalar { value, .. }) => {
                    let Some(out) = appearance.as_deref_mut() else {
                        continue;
                    };
                    if !active[rig.slot_bone(*slot)] {
                        continue;
                    }
                    let (light, dark) = rig.slot_colors(*slot);
                    let component = if *k < 4 {
                        &mut out.colors.entry(id.clone()).or_insert(light)[*k]
                    } else {
                        &mut out.dark_colors.entry(id.clone()).or_insert(dark)[*k - 4]
                    };
                    let before = *component;
                    *component = (before + (value - before) * mix).clamp(0., 1.);
                    observe(Some(before), value, *component)?;
                }
                (Write::Sequence(id, n, slots), SampleValue::Timeline { seconds }) => {
                    let Some(out) = appearance.as_deref_mut() else {
                        continue;
                    };
                    if !slots.iter().any(|&slot| {
                        active[rig.slot_bone(slot)]
                            && selected[slot].is_some_and(|m| rig.member_timeline(slot, m) == id)
                    }) {
                        continue;
                    }
                    let FunctionDef::Timeline(Timeline::Sequence(keys)) = self
                        .program
                        .definition(&sample.definition)
                        .expect("bound sequence")
                    else {
                        return Err(Status::error("INVALID_SLIDER_SEQUENCE", id));
                    };
                    if let Some(index) = crate::curve::sequence_frame(*n, keys, seconds) {
                        let before = out.sequences.insert(id.clone(), index);
                        observe(before.map(|v| v as f32), index as f32, index as f32)?;
                        if let Some(t) = functions.as_deref_mut() {
                            t.slider_frames.insert(
                                t.writes.len() - 1,
                                crate::skeleton::DiscreteWrite::sequence(
                                    app, id, seconds, keys, index,
                                ),
                            );
                        }
                    }
                }
                _ => return Err(Status::error("INVALID_SLIDER_OUTPUT", id)),
            }
        }
        for i in touched {
            s.kinematics.update(i);
            s.kinematics.descendants(i);
        }
        Ok(())
    }
}
