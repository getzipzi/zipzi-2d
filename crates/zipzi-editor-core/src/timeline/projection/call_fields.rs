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
            _ => None,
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
