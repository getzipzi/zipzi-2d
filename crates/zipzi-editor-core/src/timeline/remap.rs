//! A control ruler can display a motion through an explicit time argument.
//! Only affine, unclipped, one-to-one arguments admit an editable projection.
//! Other mappings retain their sampled value and source navigation.
use super::ParameterTimeline;
use uuid::Uuid;
use zipzi_core::{
    document::{MotionCurve, MotionPoint},
    function::{
        Argument, CHARACTER_INSTANCE, Domain, FunctionArgument, FunctionDef, FunctionEdit,
        FunctionValue, Target, Timeline, TimelineTarget, Unit,
    },
    skeleton::{BoneChannel, Channel, ScalarCurve},
    state::DocumentState,
};

#[derive(Clone, Debug, PartialEq)]
pub struct MotionMapping {
    pub clip: String,
    pub function: String,
    pub name: String,
    pub duration: f32,
    pub outputs: Vec<String>,
    pub presets: Vec<String>,
    pub targets: Vec<String>,
    pub control: Option<String>,
    pub discrete: Vec<DiscretePreset>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiscretePreset {
    pub preset: String,
    pub target: String,
    pub sequence: bool,
    pub available: bool,
    pub existing: Option<String>,
    pub caller: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MappedMotion {
    pub source: MotionMapping,
    pub call: String,
    pub seconds: f32,
    pub driver: String,
    pub tracks: Vec<MappedBoneTrack>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MappedBoneTrack {
    pub track: String,
    pub bone: String,
    pub name: String,
    pub channel: BoneChannel,
    pub value: f32,
    pub projection: Option<ProjectedCurve>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedCurve {
    /// Points and segments are ordered left to right on the control axis.
    pub keys: Vec<MotionPoint>,
    pub segments: Vec<ProjectedInterval>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedInterval {
    pub hold: Option<Hold>,
    pub handles: Option<[MotionPoint; 2]>,
    pub samples: Vec<MotionPoint>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hold {
    Left,
    Right,
}

#[derive(Clone, Copy)]
struct Map {
    x0: f32,
    x1: f32,
    s0: f32,
    s1: f32,
}
impl Map {
    fn point(self, p: MotionPoint) -> MotionPoint {
        MotionPoint {
            time: self.x0 + (p.time - self.s0) / (self.s1 - self.s0) * (self.x1 - self.x0),
            ..p
        }
    }
    fn project(self, c: &ScalarCurve) -> ProjectedCurve {
        let reverse = self.s0 > self.s1;
        let mut keys = vec![self.point(c.initial)];
        let mut segments = vec![];
        let mut start = c.initial;
        for s in c.segments.iter() {
            let mut samples = s.samples(start).map(|p| self.point(p)).collect::<Vec<_>>();
            let mut handles = s.spine_bezier.map(|v| v.map(|p| self.point(p)));
            if reverse {
                samples.reverse();
                if let Some(h) = &mut handles {
                    h.reverse()
                }
            }
            segments.push(ProjectedInterval {
                samples,
                handles,
                hold: s
                    .stepped
                    .then_some(if reverse { Hold::Right } else { Hold::Left }),
            });
            keys.push(self.point(s.end));
            start = s.end;
        }
        if reverse {
            keys.reverse();
            segments.reverse();
        }
        ProjectedCurve { keys, segments }
    }
}

fn choices(model: &DocumentState, id: &str) -> Option<Vec<MotionMapping>> {
    let source = model.motion_source(id)?;
    let mut result = MotionMapping {
        clip: id.into(),
        function: source.function_id.clone(),
        name: source.name.clone(),
        duration: source.duration(),
        outputs: vec![],
        presets: vec![],
        targets: vec![],
        control: None,
        discrete: vec![],
    };
    let mut controls = vec![];
    let native = source
        .skeletal
        .iter()
        .flat_map(|s| s.timelines.iter().map(|t| &t.application));
    for a in native
        .chain(source.curves.iter().map(|c| &c.application))
        .chain(model.function_applications(id))
    {
        let discrete = match &a.target {
            Target::Timeline {
                channel: TimelineTarget::Sequence { attachment },
            } => Some((
                attachment,
                true,
                model
                    .mesh(attachment)
                    .map(|m| m.name.as_str())
                    .unwrap_or(attachment),
                matches!(model.sequence_source(attachment), Ok((src,_)) if src==attachment),
            )),
            Target::Timeline {
                channel: TimelineTarget::Attachment { slot },
            } => Some((
                slot,
                false,
                model.slot(slot).map(|s| s.name.as_str()).unwrap_or(slot),
                model.slot(slot).is_some(),
            )),
            _ => None,
        };
        if let Some((target, sequence, name, available)) = discrete {
            let existing = model
                .function_applications(CHARACTER_INSTANCE)
                .find(|app| app.target == a.target);
            let caller = existing.and_then(|app| {
                model
                    .function_program()?
                    .output_path(CHARACTER_INSTANCE, &app.output_id)
                    .ok()?
                    .first()
                    .cloned()
            });
            result.outputs.push(a.output_id.clone());
            result.presets.push(a.id.clone());
            result.targets.push(name.to_owned());
            result.discrete.push(DiscretePreset {
                preset: a.id.clone(),
                target: target.clone(),
                sequence,
                available,
                existing: existing.map(|app| app.id.clone()),
                caller,
            });
        }
        if let Target::Control { input_id, .. } = &a.target {
            let name = model.parameter(input_id)?.name.clone();
            controls.push(MotionMapping {
                control: Some(input_id.clone()),
                discrete: vec![],
                name: format!("{} → {}", source.name, name),
                outputs: vec![a.output_id.clone()],
                presets: vec![a.id.clone()],
                targets: vec![name],
                clip: id.into(),
                function: source.function_id.clone(),
                duration: source.duration(),
            });
        }
        if let Target::Timeline {
            channel:
                TimelineTarget::Scalar {
                    target,
                    channel: Channel::Bone(channel),
                },
        } = &a.target
        {
            result.outputs.push(a.output_id.clone());
            result.presets.push(a.id.clone());
            result
                .targets
                .push(format!("{} · {channel:?}", model.bone(target)?.name));
        }
    }
    if !result.outputs.is_empty() {
        controls.insert(0, result);
    }
    Some(controls)
}

impl MotionMapping {
    /// Property inspector entry. Avoid constructing parameter grid projections
    /// until the author actually chooses an axis.
    pub fn for_property(model: &DocumentState, target: &str) -> Vec<Self> {
        model
            .motion_order()
            .iter()
            .filter_map(|id| choices(model, id))
            .flatten()
            .filter(|m| m.discrete.iter().any(|d| d.target == target && d.available))
            .collect()
    }
}

impl ParameterTimeline {
    pub fn mapping_choices(&self, model: &DocumentState) -> Vec<MotionMapping> {
        model
            .motion_order()
            .iter()
            .filter_map(|id| choices(model, id))
            .flatten()
            .filter(|m| m.control.as_ref() != Some(&self.context.axis.id))
            .collect()
    }

    pub fn mapping_edits(&self, source: &MotionMapping, reverse: bool) -> Vec<FunctionEdit> {
        let Domain::Control(d) = self.context.axis.domain else {
            unreachable!()
        };
        let id = Uuid::new_v4().to_string();
        let curve = Uuid::new_v4().to_string();
        let mut edits = vec![
            FunctionEdit::AddCall {
                owner: CHARACTER_INSTANCE.into(),
                id: id.clone(),
                function: source.function.clone(),
                arguments: vec![FunctionArgument {
                    port: "time".into(),
                    value: FunctionValue::Constant {
                        unit: Unit::Seconds,
                        value: 0.,
                    },
                }],
            },
            FunctionEdit::ApplyPreset {
                owner: CHARACTER_INSTANCE.into(),
                call: id.clone(),
                source_instance: Some(source.clip.clone()),
                presets: Some(source.presets.clone()),
            },
        ];
        for (coordinate, create) in [(d.minimum, true), (d.maximum, false)] {
            edits.push(FunctionEdit::ArgumentKey {
                owner: CHARACTER_INSTANCE.into(),
                call: id.clone(),
                port: "time".into(),
                curve: curve.clone(),
                axis: self.context.axis.id.clone(),
                coordinate,
                create,
                value: if create == reverse {
                    source.duration
                } else {
                    0.
                },
            });
        }
        edits
    }

    pub fn mapped_motions(&self, model: &DocumentState) -> Vec<MappedMotion> {
        let Some(program) = model.function_program() else {
            return vec![];
        };
        let graph = program.graph();
        let Some(FunctionDef::Composite(root)) = graph.functions.get(CHARACTER_INSTANCE) else {
            return vec![];
        };
        let axis = &self.context.axis;
        let Domain::Control(d) = axis.domain else {
            return vec![];
        };
        let mut args = self.context.fixed.clone();
        args.insert(axis.id.clone(), self.cursor);
        model
            .function_calls(CHARACTER_INSTANCE)
            .filter_map(|edge| {
                let Argument::Output { call_id, output_id } = edge.arguments.get("time")? else {
                    return None;
                };
                let call = root.calls.iter().find(|a| &a.id == call_id)?;
                let FunctionDef::Curve(body) = &graph.functions[&call.function_id] else {
                    return None;
                };
                if output_id != &body.output_id
                    || call.arguments[&body.input_id].input() != Some(&axis.id)
                {
                    return None;
                }
                let id = model.motion_order().iter().find(|id| {
                    model
                        .motion_source(id)
                        .is_some_and(|s| s.function_id == edge.function_id)
                })?;
                let available = choices(model, id)?;
                let source = available
                    .iter()
                    .find(|m| {
                        root.outputs
                            .iter()
                            .any(|out| out.call_id == edge.id && m.outputs.contains(&out.output_id))
                    })
                    .or_else(|| available.iter().find(|m| !m.discrete.is_empty()))?
                    .clone();
                let seconds = program
                    .arguments_at(CHARACTER_INSTANCE, &args, std::slice::from_ref(&edge.id))
                    .ok()?["time"];
                let inverse = match body.segments.as_slice() {
                    [s] if matches!(s.curve, MotionCurve::Linear {})
                        && s.frame_step == Default::default()
                        && !d.repeat
                        && body.initial.time == d.minimum
                        && s.end.time == d.maximum
                        && (0.0..=source.duration).contains(&body.initial.value)
                        && (0.0..=source.duration).contains(&s.end.value)
                        && s.end.value != body.initial.value =>
                    {
                        Some(Map {
                            x0: d.minimum,
                            x1: d.maximum,
                            s0: body.initial.value,
                            s1: s.end.value,
                        })
                    }
                    _ => None,
                };
                let mut tracks = vec![];
                let usage = model
                    .motion_source(id)?
                    .skeletal
                    .iter()
                    .flat_map(|s| s.timelines.iter());
                for u in usage {
                    let Target::Timeline {
                        channel:
                            TimelineTarget::Scalar {
                                target,
                                channel: Channel::Bone(channel),
                            },
                    } = &u.application.target
                    else {
                        continue;
                    };
                    if !root
                        .outputs
                        .iter()
                        .any(|e| e.call_id == edge.id && e.output_id == u.application.output_id)
                    {
                        continue;
                    }
                    let Timeline::Scalar { curve, .. } = u.definition.as_ref() else {
                        continue;
                    };
                    tracks.push(MappedBoneTrack {
                        track: u.call.id.clone(),
                        bone: target.clone(),
                        name: model.bone(target)?.name.clone(),
                        channel: *channel,
                        value: zipzi_core::curve::sample_scalar_curve(
                            curve,
                            seconds,
                            channel.neutral(),
                        ),
                        projection: inverse.map(|m| m.project(curve)),
                    });
                }
                Some(MappedMotion {
                    source,
                    call: edge.id.clone(),
                    seconds,
                    driver: call.function_id.clone(),
                    tracks,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_core::skeleton::ScalarSegment;
    #[test]
    fn reverse_keeps_controls_on_their_original_interval_and_reverses_holds() {
        let point = |time, value| MotionPoint { time, value };
        let curve = ScalarCurve {
            initial: point(0., -2.),
            segments: std::sync::Arc::new(vec![
                ScalarSegment {
                    key_id: "a".into(),
                    end: point(1., 2.),
                    stepped: true,
                    interior: vec![],
                    spine_bezier: None,
                },
                ScalarSegment {
                    key_id: "b".into(),
                    end: point(2., 8.),
                    stepped: false,
                    interior: vec![],
                    spine_bezier: Some([point(1.25, 3.), point(1.75, 7.)]),
                },
            ]),
        };
        let map = Map {
            x0: -30.,
            x1: 30.,
            s0: 2.,
            s1: 0.,
        };
        let p = map.project(&curve);
        assert_eq!(
            p.keys,
            vec![point(-30., 8.), point(0., 2.), point(30., -2.)]
        );
        assert_eq!(
            p.segments[0].handles,
            Some([point(-22.5, 7.), point(-7.5, 3.)])
        );
        assert_eq!(p.segments[1].hold, Some(Hold::Right));
        assert!(p.segments[0].samples[0].time < p.segments[0].samples[8].time);
    }
}
