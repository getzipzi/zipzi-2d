//! Object fields and authored Motion channels share a write address at the edit head.
use crate::{property, *};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::skeleton::BoneChannel;

impl TimelineChannelId {
    pub fn property_key(&self) -> Option<PropertyKey> {
        Some(match self {
            Self::Bone { channel, .. } => match channel {
                BoneChannel::X => property::bone::X.key,
                BoneChannel::Y => property::bone::Y.key,
                BoneChannel::Rotation => property::bone::ROTATION.key,
                BoneChannel::ScaleX => property::bone::SCALE_X.key,
                BoneChannel::ScaleY => property::bone::SCALE_Y.key,
                BoneChannel::ShearX => property::bone::SHEAR_X.key,
                BoneChannel::ShearY => property::bone::SHEAR_Y.key,
            },
            Self::Constraint { channel, .. } => property::constraint::channel_spec(*channel).key,
            Self::Parameter(_) => property::parameter::MOTION_VALUE.key,
            _ => return None,
        })
    }
}

impl Editor {
    pub fn motion_field_channel(
        &self,
        object: &ObjectRef,
        key: PropertyKey,
    ) -> Option<TimelineChannelId> {
        let channel = match object.kind {
            ObjectKind::Bone => BoneChannel::ALL
                .into_iter()
                .map(|channel| TimelineChannelId::Bone {
                    bone_id: object.id.clone(),
                    channel,
                })
                .find(|id| id.property_key() == Some(key))?,
            ObjectKind::Parameter if key == property::parameter::MOTION_VALUE.key => {
                TimelineChannelId::Parameter(object.id.clone())
            }
            ObjectKind::RigConstraint => self
                .document()?
                .model()
                .skeletal_constraint(&object.id)?
                .setup_channels()
                .into_iter()
                .map(|(channel, _)| TimelineChannelId::Constraint {
                    id: object.id.clone(),
                    channel,
                })
                .find(|id| id.property_key() == Some(key))?,
            _ => return None,
        };
        self.timeline_projection()?.channel(&channel)?;
        Some(channel)
    }

    pub fn motion_head_editable(&self) -> bool {
        self.editing_context() == Some(EditingContext::Animation)
            && self.animation().is_some_and(|a| {
                a.motion.is_some()
                    && !a.playing
                    && !a.is_scrubbing()
                    && !a.physics_preview.manual
                    && a.preview_mode == AnimationPreviewMode::Editing
            })
    }

    fn field_track(&self, channel: &TimelineChannel) -> Result<Option<String>> {
        if channel.tracks.len() <= 1 {
            return Ok(channel.tracks.first().cloned());
        }
        let mut matches = self
            .timeline_view()
            .into_iter()
            .flat_map(|view| &view.channels)
            .filter_map(|row| match row {
                TimelineRowId::Track(track) if channel.tracks.contains(track) => {
                    Some(track.clone())
                }
                _ => None,
            });
        let track = matches.next();
        ensure!(
            track.is_some() && matches.next().is_none(),
            "Choose one source track in the Timeline"
        );
        Ok(track)
    }

    pub fn motion_field_value(&self, id: &TimelineChannelId) -> Option<f32> {
        let a = self.animation()?;
        if !self.motion_head_editable() {
            let frame = a.presented.as_ref()?;
            match id {
                TimelineChannelId::Parameter(id) => return frame.parameters.get(id).copied(),
                TimelineChannelId::PartOpacity(id) => return frame.part_opacities.get(id).copied(),
                TimelineChannelId::Bone { bone_id, channel } => {
                    let geometry = &self
                        .viewport_presentation(self.primary_viewport_id()?)?
                        .animation_geometry
                        .as_ref()?
                        .0;
                    return geometry
                        .skeleton
                        .bones
                        .iter()
                        .find(|b| &b.object.id == bone_id)
                        .map(|b| channel.value(b.local));
                }
                _ => {}
            }
        }
        let projection = self.timeline_projection()?;
        let track = self.field_track(projection.channel(id)?).ok()?;
        projection
            .raw_value(id, track.as_deref(), f64::from(a.edit_time))
            .ok()
    }

    pub fn motion_field_command(
        &self,
        id: &TimelineChannelId,
        value: Option<f32>,
    ) -> Result<TimelineCommand> {
        ensure!(
            self.motion_head_editable(),
            "Pause in Motion only preview to edit"
        );
        let projection = self
            .timeline_projection()
            .ok_or_else(|| anyhow!("Select a motion"))?;
        let channel = projection
            .channel(id)
            .ok_or_else(|| anyhow!("Missing channel"))?;
        ensure!(channel.editable, "This channel is read only");
        if let Some(object) = id.object() {
            self.document().unwrap().ensure_editable(&[object])?;
        }
        let track_id = self.field_track(channel)?;
        let time = f64::from(timeline_time(
            f64::from(self.animation().unwrap().edit_time),
            projection.fps,
            self.timeline_view().unwrap().snap,
        )?);
        if let Some(track) = &track_id {
            let track = &projection.tracks[track];
            let keys = track.visible_keys(time, time);
            ensure!(
                track.editable && keys.iter().all(|key| key.time_editable),
                "This track or key is locked"
            );
            ensure!(keys.len() <= 1, "Choose a specific key in the Timeline");
        }
        Ok(match value {
            Some(value) => TimelineCommand::WriteValue {
                channel: id.clone(),
                track_id,
                selected_key: None,
                value,
            },
            None => TimelineCommand::InsertKey {
                channel: id.clone(),
                track_id,
                selected_key: None,
            },
        })
    }
}
