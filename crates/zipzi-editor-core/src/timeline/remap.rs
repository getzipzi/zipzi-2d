//! A control ruler can display a motion through an explicit time argument.
//! Only affine, unclipped, one-to-one arguments admit an editable projection.
//! Other mappings retain their sampled value and source navigation.
use super::ParameterTimeline;
use uuid::Uuid;
use zipzi_core::{
    document::{MotionCurve, MotionPoint},
    function::{
        Argument, CHARACTER_INSTANCE, Domain, FunctionArgument, FunctionDef, FunctionEdit,
        FunctionValue, Unit,
    },
    skeleton::{BoneChannel, NumericCurve},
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
    fn project(
        self,
        c: &NumericCurve,
        compiled: &zipzi_core::curve::CompiledCurve,
        restricted: bool,
    ) -> ProjectedCurve {
        let reverse = self.s0 > self.s1;
        let mut keys = vec![self.point(c.initial)];
        let mut segments = vec![];
        let mut start = c.initial;
        for (index, s) in c.segments.iter().enumerate() {
            let mut samples = if s.continuous() {
                (1..64)
                    .filter_map(|i| {
                        let time = start.time + (s.end.time - start.time) * (i as f32 / 64.);
                        if time <= start.time || time >= s.end.time {
                            return None;
                        }
                        Some(self.point(MotionPoint {
                            time,
                            value: compiled.sample(time, restricted)?,
                        }))
                    })
                    .collect::<Vec<_>>()
            } else {
                compiled
                    .polyline(index)
                    .unwrap_or_default()
                    .iter()
                    .map(|&p| self.point(p))
                    .collect()
            };
            let mut handles = s.handles().map(|v| v.map(|p| self.point(p)));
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
                    .stepped()
                    .then_some(if reverse { Hold::Right } else { Hold::Left }),
            });
            keys.push(self.point(s.end.point()));
            start = s.end.point();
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
    for a in source
        .tracks
        .iter()
        .map(|u| &u.application)
        .chain(model.function_applications(id))
    {
        if let Some(zipzi_core::function::StepTarget::Attachment { slot: target }) =
            a.target.selection()
        {
            let slot = model.slot(target);
            let name = slot.map(|s| s.name.as_str()).unwrap_or(target);
            let available = slot.is_some();
            let existing = model
                .function_applications(CHARACTER_INSTANCE)
                .find(|app| app.target == a.target);
            let caller = existing.and_then(|app| {
                let (call, _) = model
                    .function_program()?
                    .output_call(CHARACTER_INSTANCE, &app.output_id)
                    .ok()?;
                Some(call.id.clone())
            });
            result.outputs.push(a.output_id.clone());
            result.presets.push(a.id.clone());
            result.targets.push(name.to_owned());
            result.discrete.push(DiscretePreset {
                preset: a.id.clone(),
                target: target.clone(),
                available,
                existing: existing.map(|app| app.id.clone()),
                caller,
            });
        }
        if let Some(input_id) = a.target.control_id() {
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
        if let Some((target, channel)) = a.bone_channel() {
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
                let usage = model.motion_source(id)?.tracks.iter();
                for u in usage {
                    let Some((target, channel)) = u.application.bone_channel() else {
                        continue;
                    };
                    if !root
                        .outputs
                        .iter()
                        .any(|e| e.call_id == edge.id && e.output_id == u.application.output_id)
                    {
                        continue;
                    }
                    let FunctionDef::Curve(definition) = u.definition.as_ref() else {
                        continue;
                    };
                    let curve = &definition.channel_curve().ok()?;
                    let restricted = model.motion(id)?.restricted_beziers;
                    let compiled = zipzi_core::curve::CompiledCurve::compile(
                        curve.initial,
                        &curve.segments,
                        1.,
                    )
                    .with_before_first(definition.before_first);
                    tracks.push(MappedBoneTrack {
                        track: u.call.id.clone(),
                        bone: target.to_owned(),
                        name: model.bone(target)?.name.clone(),
                        channel,
                        value: compiled
                            .sample(seconds, restricted)
                            .unwrap_or_else(|| channel.neutral()),
                        projection: inverse.map(|m| m.project(curve, &compiled, restricted)),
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
    use zipzi_core::skeleton::LegacyInterval;
    #[test]
    fn reverse_keeps_controls_on_their_original_interval_and_reverses_holds() {
        let point = |time, value| MotionPoint { time, value };
        let curve = NumericCurve {
            initial: point(0., -2.),
            segments: std::sync::Arc::new(vec![
                LegacyInterval {
                    key_id: "a".into(),
                    end: point(1., 2.),
                    stepped: true,
                    interior: vec![],
                    continuous: false,
                    spine_bezier: None,
                }
                .try_into()
                .unwrap(),
                LegacyInterval {
                    key_id: "b".into(),
                    end: point(2., 8.),
                    stepped: false,
                    interior: vec![],
                    continuous: false,
                    spine_bezier: Some([point(1.25, 3.), point(1.75, 7.)]),
                }
                .try_into()
                .unwrap(),
            ]),
        };
        let map = Map {
            x0: -30.,
            x1: 30.,
            s0: 2.,
            s1: 0.,
        };
        let p = map.project(
            &curve,
            &zipzi_core::curve::CompiledCurve::compile(curve.initial, &curve.segments, 1.),
            false,
        );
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
