//! Object fields and authored Motion channels share a write address at the edit head.
use crate::{property, *};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::skeleton::BoneChannel;

enum MotionFieldEdit {
    Write(f32),
    InsertKey,
    ToggleKey,
}

fn keys_at_playhead(track: &TimelineTrack, playhead: f64, snapped: f64) -> &[TimelineKey] {
    let exact = track.visible_keys(playhead, playhead);
    if exact.is_empty() {
        track.visible_keys(snapped, snapped)
    } else {
        exact
    }
}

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
            Self::PartOpacity(_) => property::part::MOTION_OPACITY.key,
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
            ObjectKind::Part if key == property::part::MOTION_OPACITY.key => {
                TimelineChannelId::PartOpacity(object.id.clone())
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

    pub fn motion_key_head_editable(&self) -> bool {
        self.editing_context() == Some(EditingContext::Animation)
            && self.animation().is_some_and(|a| {
                a.motion.is_some() && !a.playing && !a.is_scrubbing() && !a.physics_preview.manual
            })
    }

    pub fn motion_head_editable(&self) -> bool {
        self.motion_key_head_editable()
            && self.animation().unwrap().preview_mode == AnimationPreviewMode::Editing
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

    /// None denotes an unauthored channel. An authored channel may have no key at the edit head.
    pub fn motion_field_key_at_head(&self, id: &TimelineChannelId) -> Option<bool> {
        self.motion_field_key_at_head_for_track(id, None)
    }

    pub fn motion_field_key_at_head_for_track(
        &self,
        id: &TimelineChannelId,
        source: Option<&str>,
    ) -> Option<bool> {
        let projection = self.timeline_projection()?;
        let channel = projection.channel(id)?;
        if channel.tracks.is_empty() {
            return None;
        }
        let selected = if source.is_none() {
            self.field_track(channel).ok().flatten()
        } else {
            None
        };
        let source = source.or(selected.as_deref());
        let playhead = f64::from(self.animation()?.edit_time);
        let snapped =
            f64::from(timeline_time(playhead, projection.fps, self.timeline_view()?.snap).ok()?);
        Some(
            channel
                .tracks
                .iter()
                .filter(|id| source.is_none_or(|s| s == *id))
                .any(|id| !keys_at_playhead(&projection.tracks[id], playhead, snapped).is_empty()),
        )
    }

    pub fn motion_field_value(&self, id: &TimelineChannelId) -> Option<f32> {
        let a = self.animation()?;
        if !self.motion_head_editable() {
            let (_, frame) = self.presented_motion_sample()?;
            match id {
                TimelineChannelId::Parameter(id) => return frame.parameters.get(id).copied(),
                TimelineChannelId::PartOpacity(id) => return frame.part_opacities.get(id).copied(),
                TimelineChannelId::Constraint { id, channel } => {
                    let geometry = &self
                        .viewport_presentation(self.primary_viewport_id()?)?
                        .animation_geometry
                        .as_ref()?
                        .0;
                    return geometry
                        .constraint_values
                        .get(id)
                        .and_then(|values| values.get(channel))
                        .copied()
                        .or_else(|| {
                            geometry
                                .model
                                .skeletal_constraint(id)?
                                .setup_channels()
                                .into_iter()
                                .find(|(c, _)| c == channel)
                                .map(|(_, value)| value)
                        });
                }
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
                        .map(|b| b.local)
                        .or_else(|| geometry.skeleton.hidden_locals.get(bone_id).copied())
                        .map(|local| channel.value(local));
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

    pub fn selection_field_command(
        &self,
        id: &TimelineChannelId,
        value: Option<f32>,
    ) -> Result<TimelineCommand> {
        let Some(channels) = self.selected_motion_fields(id)? else {
            return self.motion_field_command(id, value);
        };
        let writes = channels
            .iter()
            .map(|channel| self.motion_field_command(channel, value))
            .collect::<Result<Vec<_>>>()?;
        Ok(TimelineCommand::WriteSelection(writes))
    }

    fn selected_motion_fields(
        &self,
        id: &TimelineChannelId,
    ) -> Result<Option<Vec<TimelineChannelId>>> {
        let selection = self.workspace_selection();
        if selection.len() <= 1
            || id
                .object()
                .is_none_or(|object| !selection.contains(&object))
        {
            return Ok(None);
        }
        let key = id
            .property_key()
            .ok_or_else(|| anyhow!("Select objects with a shared motion field"))?;
        selection
            .iter()
            .map(|object| {
                self.motion_field_channel(object, key)
                    .ok_or_else(|| anyhow!("This field is unavailable on part of the selection"))
            })
            .collect::<Result<_>>()
            .map(Some)
    }

    pub fn selection_motion_key_at_head(&self, id: &TimelineChannelId) -> Option<bool> {
        let Ok(Some(channels)) = self.selected_motion_fields(id) else {
            return self.motion_field_key_at_head(id);
        };
        let mut any_track = false;
        let mut all_keyed = true;
        for channel in &channels {
            let key = self.motion_field_key_at_head(channel);
            any_track |= key.is_some();
            all_keyed &= key == Some(true);
        }
        any_track.then_some(all_keyed)
    }

    /// Fill gaps in a mixed selection. Remove keys once every selected field is keyed.
    pub fn toggle_selection_motion_key(&self, id: &TimelineChannelId) -> Result<TimelineCommand> {
        let Some(channels) = self.selected_motion_fields(id)? else {
            return self.toggle_motion_key(id, None);
        };
        let mut insertions = Vec::new();
        let mut deletions = Vec::new();
        for channel in &channels {
            match self.toggle_motion_key(channel, None)? {
                TimelineCommand::Delete { keys, .. } => deletions.extend(keys),
                insert => insertions.push(insert),
            }
        }
        Ok(if insertions.is_empty() {
            TimelineCommand::Delete {
                keys: deletions,
                events: vec![],
            }
        } else {
            TimelineCommand::WriteSelection(insertions)
        })
    }

    pub fn toggle_motion_key(
        &self,
        id: &TimelineChannelId,
        source: Option<&str>,
    ) -> Result<TimelineCommand> {
        self.motion_field_edit(id, source, MotionFieldEdit::ToggleKey)
    }

    pub fn motion_field_command(
        &self,
        id: &TimelineChannelId,
        value: Option<f32>,
    ) -> Result<TimelineCommand> {
        self.motion_field_command_for_track(id, None, value)
    }

    pub fn motion_field_command_for_track(
        &self,
        id: &TimelineChannelId,
        source: Option<&str>,
        value: Option<f32>,
    ) -> Result<TimelineCommand> {
        let edit = value.map_or(MotionFieldEdit::InsertKey, MotionFieldEdit::Write);
        self.motion_field_edit(id, source, edit)
    }

    fn motion_field_edit(
        &self,
        id: &TimelineChannelId,
        source: Option<&str>,
        edit: MotionFieldEdit,
    ) -> Result<TimelineCommand> {
        // Timeline edits address the authored channel in either preview mode.
        ensure!(
            self.motion_key_head_editable(),
            "Select a motion and pause playback or interactive preview before editing"
        );
        let projection = self
            .timeline_baseline_projection()
            .ok_or_else(|| anyhow!("Select a motion"))?;
        let channel = projection
            .channel(id)
            .ok_or_else(|| anyhow!("Missing channel"))?;
        ensure!(
            channel.editable
                && !self
                    .document()
                    .unwrap()
                    .model()
                    .editor_state()
                    .get(&projection.clip_id)
                    .locked,
            "This channel is read only"
        );
        if let Some(object) = id.object() {
            self.document().unwrap().ensure_editable(&[object])?;
        }
        let track_id = if let Some(source) = source {
            ensure!(
                channel.tracks.iter().any(|track| track == source),
                "Source track changed"
            );
            Some(source.to_owned())
        } else {
            self.field_track(channel)?
        };
        let playhead = f64::from(self.animation().unwrap().edit_time);
        let snap = self.timeline_view().unwrap().snap;
        let time = f64::from(timeline_time(playhead, projection.fps, snap)?);
        let mut selected_key = None;
        if let Some(track) = &track_id {
            let track = &projection.tracks[track];
            let keys = if matches!(edit, MotionFieldEdit::ToggleKey) {
                keys_at_playhead(track, playhead, time)
            } else {
                track.visible_keys(time, time)
            };
            if keys.len() > 1 {
                let mut selected = keys
                    .iter()
                    .filter(|key| self.timeline_view().unwrap().keys.contains(&key.reference));
                selected_key = selected.next().map(|key| key.reference.clone());
                ensure!(
                    selected_key.is_some() && selected.next().is_none(),
                    "Choose a specific key in the Timeline"
                );
            }
            ensure!(
                track.editable
                    && keys
                        .iter()
                        .filter(|k| selected_key.as_ref().is_none_or(|r| r == &k.reference))
                        .all(|key| key.time_editable),
                "This track or key is locked"
            );
            if matches!(edit, MotionFieldEdit::ToggleKey)
                && let Some(key) = selected_key
                    .as_ref()
                    .or_else(|| keys.first().map(|key| &key.reference))
            {
                return Ok(TimelineCommand::Delete {
                    keys: vec![key.clone()],
                    events: vec![],
                });
            }
        }
        ensure!(
            (0. ..=projection.duration).contains(&time),
            "Move the playhead within the motion to edit"
        );
        if let TimelineChannelId::MeshDeform(mesh) = id {
            ensure!(
                !matches!(edit, MotionFieldEdit::Write(_)),
                "Choose a mesh coordinate to edit"
            );
            let (vertex, influence) = self
                .mesh_deform_target(mesh, selected_key.as_ref())
                .ok_or_else(|| anyhow!("Select a mesh vertex"))?;
            return self.mesh_deform_field_command(
                mesh,
                vertex,
                influence,
                selected_key.as_ref(),
                None,
                None,
            );
        }
        Ok(match edit {
            MotionFieldEdit::Write(value) => TimelineCommand::WriteValue {
                channel: id.clone(),
                track_id,
                selected_key,
                value,
            },
            MotionFieldEdit::InsertKey | MotionFieldEdit::ToggleKey => TimelineCommand::InsertKey {
                channel: id.clone(),
                track_id,
                selected_key,
            },
        })
    }
}
