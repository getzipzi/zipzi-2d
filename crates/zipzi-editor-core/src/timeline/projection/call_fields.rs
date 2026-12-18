//! A driven property without a direct track is a readout of its call.
//! A concrete track stays editable using its own authored values.
use super::*;
use std::sync::Mutex;
use zipzi_core::{
    function::{Target, TimelineTarget},
    state::{ContentId, DocumentState},
};

#[derive(Debug, Default)]
pub(super) struct CallFields {
    sources: HashMap<TimelineChannelId, String>,
    sample: Mutex<Option<FieldSample>>,
}

#[derive(Debug)]
struct FieldSample {
    content: ContentId,
    time: f32,
    values: HashMap<TimelineChannelId, f32>,
}

fn field(target: &Target) -> Option<TimelineChannelId> {
    match target {
        Target::Control { input_id, .. } => Some(TimelineChannelId::Parameter(input_id.clone())),
        Target::Motion { channel } => Some(TimelineChannelId::from_target(channel)),
        Target::Timeline {
            channel: TimelineTarget::Scalar { target, channel },
        } => match channel {
            Channel::Bone(channel) => Some(TimelineChannelId::Bone {
                bone_id: target.clone(),
                channel: *channel,
            }),
            Channel::Constraint(channel) => Some(TimelineChannelId::Constraint {
                id: target.clone(),
                channel: *channel,
            }),
            other => zipzi_core::skeleton::SlotColorChannel::from_channel(*other).map(|channel| {
                TimelineChannelId::SlotColor {
                    slot: target.clone(),
                    channel,
                }
            }),
        },
        _ => None,
    }
}

impl TimelineProjection {
    pub(super) fn bind_call_fields(&mut self, model: &DocumentState) {
        let Some(program) = model.function_program() else {
            return;
        };
        let mut fields = CallFields::default();
        for app in model.function_applications(&self.clip_id) {
            let Some(id) = field(&app.target) else {
                continue;
            };
            let Some(&index) = self.channel_indices.get(&id) else {
                continue;
            };
            if !self.channels[index].tracks.is_empty() {
                continue;
            }
            let path = program
                .output_path(&self.context.definition, &app.output_id)
                .expect("validated function output");
            Arc::make_mut(&mut self.channels).update(index, |channel| channel.editable = false);
            fields.sources.insert(id, path.join(" › "));
        }
        if !fields.sources.is_empty() {
            self.call_fields = Some(Arc::new(fields));
        }
    }

    /// Resolve an application by its typed target, never by a displayed path.
    pub fn call_output_channel(&self, target: &Target) -> Option<&TimelineChannel> {
        self.channel(&field(target)?)
    }

    pub fn call_field_source(&self, id: &TimelineChannelId) -> Option<&str> {
        self.call_fields
            .as_ref()?
            .sources
            .get(id)
            .map(String::as_str)
    }

    // Use the current document even when an edit in a child motion leaves
    // the caller's row layout unchanged. Sample once for all visible fields.
    pub(crate) fn call_field_value(
        &self,
        model: &DocumentState,
        id: &TimelineChannelId,
        time: f32,
    ) -> Option<f32> {
        let mut cached = self.call_fields.as_ref()?.sample.lock().ok()?;
        let content = model.content_id();
        if cached
            .as_ref()
            .is_none_or(|s| s.content != content || s.time != time)
        {
            let mut values = HashMap::new();
            for (app, sample) in model.sample_motion_calls(&self.clip_id, time).ok()? {
                if let (Some(id), Some(value)) = (field(&app.target), sample.scalar()) {
                    values.insert(id, value);
                }
            }
            *cached = Some(FieldSample {
                content,
                time,
                values,
            });
        }
        let value = *cached.as_ref()?.values.get(id)?;
        Some(match id {
            TimelineChannelId::Bone { channel, .. } => {
                channel.compose(self.bone_base(self.channel(id)?, time).ok()?, value)
            }
            _ => value,
        })
    }
}

/// One application in evaluation order. A caller can contribute more than one
/// output to an object, so a display label is never used as a navigation ID.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionContribution {
    pub call: String,
    pub source: String,
    pub target: String,
    pub input: Option<String>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub weight: Option<f32>,
    pub downstream: bool,
    pub route: Option<crate::SourceRoute>,
}

impl crate::Editor {
    pub fn function_contributions(
        &self,
        object: &crate::ObjectRef,
    ) -> Result<Vec<FunctionContribution>> {
        use crate::EditTarget;
        use zipzi_core::function::{Argument, CHARACTER_INSTANCE};
        let mut rows = Vec::new();
        let Some(doc) = self.document() else {
            return Ok(rows);
        };
        let model = doc.skeletal_document();
        use crate::ObjectKind as K;
        if matches!(
            object.kind,
            K::Mesh
                | K::Part
                | K::MeshBinding
                | K::Expression
                | K::ExpressionEntry
                | K::ModelParameterGroup
                | K::ModelParameterMember
                | K::PhysicsGroup
                | K::PhysicsInput
                | K::PhysicsOutput
                | K::PhysicsNode
                | K::PoseEntry
                | K::PoseLink
        ) || (matches!(object.kind, K::Bone | K::RigConstraint)
            && matches!(self.edit_target(), EditTarget::Setup | EditTarget::Result))
            || (object.kind == K::Parameter
                && (self.edit_target() != EditTarget::Character
                    || !model
                        .function_program()
                        .is_some_and(|p| p.drives_controls())))
        {
            return self.upstream_contributions(object);
        }
        let Some(program) = model.function_program() else {
            return Ok(rows);
        };
        match self.edit_target() {
            EditTarget::Motion | EditTarget::Result => {
                let Some(p) = self.timeline_projection() else {
                    return Ok(rows);
                };
                let time = if self.edit_target() == EditTarget::Result {
                    let Some((_, _, snapshot)) = self.presented_recipe() else {
                        return Ok(rows);
                    };
                    let Some(position) = snapshot
                        .motion_positions
                        .iter()
                        .find(|p0| p0.motion_id == p.clip_id)
                    else {
                        return Ok(rows);
                    };
                    position.local_time
                } else {
                    self.animation().unwrap().edit_time
                };
                for (app, sample) in model.sample_motion_calls(&p.clip_id, time)? {
                    let Some(id) = field(&app.target) else {
                        continue;
                    };
                    if id.object().as_ref() != Some(object) {
                        continue;
                    }
                    let Some(call) = sample.path.first() else {
                        continue;
                    };
                    let Some(edge) = model.function_calls(&p.clip_id).find(|e| e.id == *call)
                    else {
                        continue;
                    };
                    let name = model
                        .motion_order()
                        .iter()
                        .filter_map(|m| model.motion_source(m))
                        .find(|s| s.function_id == edge.function_id)
                        .map(|s| s.name.clone())
                        .or_else(|| {
                            model
                                .function_catalog()
                                .get(&edge.function_id)
                                .map(|f| f.name.clone())
                        })
                        .unwrap_or_else(|| call.clone());
                    rows.push(FunctionContribution {
                        route: None,
                        call: call.clone(),
                        source: name,
                        target: p
                            .channel(&id)
                            .map_or_else(|| app.id.clone(), |c| c.name.clone()),
                        input: None,
                        before: None,
                        after: sample.scalar(),
                        weight: None,
                        downstream: false,
                    });
                }
            }
            EditTarget::Character if object.kind == crate::ObjectKind::Parameter => {
                let Some(frame) = doc.parameter_timeline().and_then(|v| v.controls) else {
                    return Ok(rows);
                };
                let Some(zipzi_core::function::FunctionDef::Composite(body)) =
                    program.definition(CHARACTER_INSTANCE)
                else {
                    return Ok(rows);
                };
                for item in &frame.contributions {
                    let Some(call) = item.source.path.first() else {
                        continue;
                    };
                    let mut stack = vec![call.as_str()];
                    let mut seen = std::collections::HashSet::new();
                    let mut inputs = std::collections::BTreeSet::new();
                    while let Some(id) = stack.pop() {
                        if !seen.insert(id) {
                            continue;
                        }
                        let Some(edge) = body.calls.iter().find(|edge| edge.id == id) else {
                            continue;
                        };
                        for arg in edge.arguments.values() {
                            match arg {
                                Argument::Input(input) => {
                                    inputs.insert(input);
                                }
                                Argument::Output { call_id, .. } => stack.push(call_id),
                                Argument::Constant { .. } => {}
                            }
                        }
                    }
                    let downstream = item.parameter != object.id;
                    if downstream && !inputs.contains(&object.id) {
                        continue;
                    }
                    let names: Vec<_> = inputs
                        .iter()
                        .filter_map(|id| model.parameter(id).map(|p| p.name.clone()))
                        .collect();
                    rows.push(FunctionContribution {
                        route: None,
                        call: call.clone(),
                        source: if names.is_empty() {
                            call.clone()
                        } else {
                            names.join(" + ")
                        },
                        target: model
                            .parameter(&item.parameter)
                            .map_or_else(|| item.parameter.clone(), |p| p.name.clone()),
                        input: if downstream {
                            Some(item.parameter.clone())
                        } else if inputs.len() == 1 {
                            inputs.first().map(|s| (*s).clone())
                        } else {
                            None
                        },
                        before: Some(item.before),
                        after: Some(item.after),
                        weight: item.weight,
                        downstream,
                    });
                }
            }
            _ => {}
        }
        Ok(rows)
    }
}
