//! Object fields and authored Motion channels share a write address at the edit head.
use crate::{property, *};
use anyhow::{Result, anyhow, ensure};
use property::PropertyMotionChannel as Channel;
use zipzi_core::function::PropertyKey as StateProperty;

enum MotionFieldEdit {
    Write(f32),
    InsertKey,
    ToggleKey,
}

impl TimelineChannelId {
    pub fn property_key(&self) -> Option<PropertyKey> {
        Some(match self {
            Self::Property(StateProperty::Bone { channel, .. }) => {
                property::bone::FIELDS
                    .iter()
                    .find(|spec| spec.motion == Some(Channel::Bone(*channel)))?
                    .key
            }
            Self::Property(StateProperty::Constraint { channel, .. }) => {
                property::constraint::channel_spec(*channel).key
            }
            Self::Property(StateProperty::PartOpacity { .. }) => property::part::MOTION_OPACITY.key,
            Self::Property(StateProperty::Parameter { .. }) => {
                property::parameter::MOTION_VALUE.key
            }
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
        if object.kind != key.object_kind() {
            return None;
        }
        let spec = if key == property::parameter::MOTION_VALUE.key {
            property::parameter::MOTION_VALUE
        } else if key == property::part::MOTION_OPACITY.key {
            property::part::MOTION_OPACITY
        } else {
            property::property_spec(key)?
        };
        let channel = match spec.motion? {
            Channel::Bone(channel) => TimelineChannelId::Property(StateProperty::Bone {
                bone: object.id.clone(),
                channel,
            }),
            Channel::Parameter => TimelineChannelId::Property(StateProperty::Parameter {
                parameter: object.id.clone(),
            }),
            Channel::PartOpacity => TimelineChannelId::Property(StateProperty::PartOpacity {
                part: object.id.clone(),
            }),
            Channel::Constraint(channel) => {
                let model = self.document()?.model();
                if !model
                    .skeletal_constraint(&object.id)?
                    .setup_channels()
                    .iter()
                    .any(|(supported, _)| *supported == channel)
                {
                    return None;
                }
                TimelineChannelId::Property(StateProperty::Constraint {
                    constraint: object.id.clone(),
                    channel,
                })
            }
        };
        self.timeline_projection()?.channel(&channel)?;
        Some(channel)
    }

    pub fn motion_head_editable(&self) -> bool {
        self.motion_target_writable() && self.paused_motion()
    }

    pub fn paused_motion(&self) -> bool {
        self.edit_target() == crate::EditTarget::Motion
            && self.editing_context() == Some(EditingContext::Animation)
            && self.animation().is_some_and(|a| {
                a.motion.is_some() && !a.playing && !a.is_scrubbing() && !a.physics_preview.manual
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
        Some(
            channel
                .tracks
                .iter()
                .filter(|id| source.is_none_or(|s| s == *id))
                .any(|id| {
                    !projection.tracks[id]
                        .visible_keys(playhead, playhead)
                        .is_empty()
                }),
        )
    }

    /// Read the frame already sent to the viewport, including Slider overrides.
    pub fn presented_sequence_frame(&self, mesh: &str) -> Option<usize> {
        let frame = self.viewport_presentation(self.primary_viewport_id()?)?;
        let geometry = &frame.animation_geometry.as_ref()?.0;
        let model = &geometry.model;
        if let Some((slot, _)) = model.slot_member(mesh) {
            let i = model.rig()?.slots.iter().position(|s| s.id == slot.id)?;
            if slot
                .members
                .get(geometry.slot_members.get(i).copied()??)?
                .target_id()
                != mesh
            {
                return None;
            }
        }
        let (source, _) = model.sequence_binding(mesh)?;
        model
            .mesh(mesh)?
            .sequence_index(geometry.sequences.get(source).copied())
    }

    pub fn motion_field_value(&self, id: &TimelineChannelId) -> Option<f32> {
        let a = self.animation()?;
        if !self.motion_head_editable() {
            let (_, frame) = self.presented_motion_sample()?;
            match id {
                TimelineChannelId::Property(StateProperty::Parameter { parameter: id }) => {
                    return frame.parameters.get(id).copied();
                }
                TimelineChannelId::Property(StateProperty::MeshAppearance {
                    mesh: mesh_id,
                    channel,
                }) => {
                    return frame
                        .mesh_offsets
                        .get(mesh_id)
                        .map(|v| v[*channel as usize]);
                }
                TimelineChannelId::Property(StateProperty::PartOpacity { part: id }) => {
                    return frame.part_opacities.get(id).copied();
                }
                TimelineChannelId::Property(StateProperty::Constraint {
                    constraint: id,
                    channel,
                }) => {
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
                TimelineChannelId::Property(StateProperty::Bone {
                    bone: bone_id,
                    channel,
                }) => {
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
        if projection.call_field_source(id).is_some()
            && let Some(value) =
                projection.call_field_value(&self.document()?.model(), id, a.edit_time)
        {
            return Some(value);
        }
        let track = self.field_track(projection.channel(id)?).ok()?;
        projection
            .raw_value(id, track.as_deref(), f64::from(a.edit_time))
            .ok()
    }

    pub fn motion_slot_color(&self, slot_id: &str) -> Option<[f32; 4]> {
        let model = self.document()?.skeletal_document();
        let slot = model.slot(slot_id)?;
        let mut color = slot.color;
        let Some((clip, time)) = self.active_slot_motion_sample(&model) else {
            return Some(color);
        };
        if let Some(skeletal) = &clip.skeletal {
            for track in &skeletal.channels.scalars {
                if track.target != slot_id || time < track.curve.initial.time {
                    continue;
                }
                let index = match track.channel {
                    zipzi_core::skeleton::Channel::SlotRed => 0,
                    zipzi_core::skeleton::Channel::SlotGreen => 1,
                    zipzi_core::skeleton::Channel::SlotBlue => 2,
                    zipzi_core::skeleton::Channel::SlotAlpha => 3,
                    _ => continue,
                };
                color[index] = zipzi_animation::skeletal::sample_scalar_curve(
                    &track.curve,
                    time,
                    track.curve.initial.value,
                )
                .clamp(0., 1.);
            }
        }
        Some(color)
    }

    pub fn motion_slot_dark_color(&self, slot_id: &str) -> Option<[f32; 3]> {
        let model = self.document()?.skeletal_document();
        let slot = model.slot(slot_id)?;
        let mut dark = slot.dark_color.unwrap_or([0.; 3]);
        let Some((clip, time)) = self.active_slot_motion_sample(&model) else {
            return Some(dark);
        };
        if let Some(skeletal) = &clip.skeletal {
            for track in &skeletal.channels.scalars {
                if track.target != slot_id || time < track.curve.initial.time {
                    continue;
                }
                let index = match track.channel {
                    zipzi_core::skeleton::Channel::SlotDarkRed => 0,
                    zipzi_core::skeleton::Channel::SlotDarkGreen => 1,
                    zipzi_core::skeleton::Channel::SlotDarkBlue => 2,
                    _ => continue,
                };
                dark[index] = zipzi_animation::skeletal::sample_scalar_curve(
                    &track.curve,
                    time,
                    track.curve.initial.value,
                )
                .clamp(0., 1.);
            }
        }
        Some(dark)
    }

    pub fn motion_slot_placeholder(&self, slot_id: &str) -> Option<Option<String>> {
        if let Some((geometry, _)) = self
            .primary_viewport_id()
            .and_then(|id| self.viewport_presentation(id))
            .and_then(|frame| frame.animation_geometry.as_ref())
            && let Some(i) = geometry
                .model
                .rig()?
                .slots
                .iter()
                .position(|slot| slot.id == slot_id)
            && let Some(value) = geometry.slot_placeholders.get(i)
        {
            return Some(value.clone());
        }
        let model = self.document()?.skeletal_document();
        let slot = model.slot(slot_id)?;
        let Some((clip, time)) = self.active_slot_motion_sample(&model) else {
            return Some(slot.setup_placeholder_id.clone());
        };
        if let Some(skeletal) = &clip.skeletal {
            for track in &skeletal.channels.attachments {
                if track.slot == slot_id
                    && self
                        .animation()?
                        .clip_filter()
                        .is_none_or(|filter| filter.includes_track(&track.id))
                {
                    if let Some(key) = track.key_at(time) {
                        return Some(key.placeholder_id.clone());
                    }
                }
            }
        }
        Some(slot.setup_placeholder_id.clone())
    }

    fn active_slot_motion_sample<'a>(
        &'a self,
        model: &'a zipzi_core::state::DocumentState,
    ) -> Option<(&'a zipzi_core::document::MotionClip, f32)> {
        let a = self.animation()?;
        let clip_id = a.motion.as_ref()?.clip_id.as_str();
        let clip = self
            .timeline_edit()
            .filter(|e| e.candidate.id == clip_id)
            .map(|e| &e.candidate)
            .or_else(|| model.motion(clip_id))?;
        let time = if !self.motion_head_editable() {
            self.presented_motion_sample()
                .map(|(_, frame)| {
                    frame
                        .motion_positions
                        .iter()
                        .find(|position| position.motion_id == clip_id)
                        .map_or(frame.time, |position| position.local_time)
                })
                .unwrap_or(a.edit_time)
        } else {
            a.edit_time
        };
        Some((clip, time))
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
            self.motion_head_editable(),
            "Select a motion and pause playback or interactive preview before editing"
        );
        let projection = self
            .timeline_baseline_projection()
            .ok_or_else(|| anyhow!("Select a motion"))?;
        let channel = projection
            .channel(id)
            .ok_or_else(|| anyhow!("Missing channel"))?;
        if let Some(path) = projection.call_field_source(id) {
            anyhow::bail!("Driven by {path}. Edit the source or change the call in the Timeline.");
        }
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
        let time = f64::from(timeline_time(playhead, projection.fps, false)?);
        let mut selected_key = None;
        if let Some(track) = &track_id {
            let track = &projection.tracks[track];
            let keys = track.visible_keys(time, time);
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
        if let TimelineChannelId::Property(StateProperty::MeshGeometry { mesh }) = id {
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
