use super::*;
use crate::{AnimationSource, DocumentId, DocumentSession, Editor, MotionSelection};
use anyhow::{Result, ensure};
use zipzi_core::document::{MotionEvent, MotionKey, MotionPoint, MotionTrack};
use zipzi_sdk::{MotionBezierHandle, MotionCurveEdit, MotionInterpolation, MotionKeyMove, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimelineCandidateIdentity {
    pub edit: u64,
    pub revision: u64,
}

#[derive(Debug, Clone)]
pub enum TimelineCommand {
    /// Absolute field values and vertex positions evaluated against one gesture baseline.
    WriteSelection(Vec<TimelineCommand>),
    WriteValue {
        channel: TimelineChannelId,
        track_id: Option<String>,
        selected_key: Option<TimelineKeyRef>,
        value: f32,
    },
    WriteBoneTranslation {
        bone: String,
        selected_keys: [Option<TimelineKeyRef>; 2],
        values: [Option<f32>; 2],
    },
    InsertKey {
        channel: TimelineChannelId,
        track_id: Option<String>,
        selected_key: Option<TimelineKeyRef>,
    },
    WriteMeshDeform {
        mesh: String,
        vertex: zipzi_core::VertexId,
        influence: Option<u32>,
        selected_key: Option<TimelineKeyRef>,
        x: Option<f32>,
        y: Option<f32>,
    },
    MoveKeys {
        keys: Vec<TimelineKeyRef>,
        anchor: TimelineKeyRef,
        time_delta: f64,
        value_delta: f64,
    },
    SetKey {
        key: TimelineKeyRef,
        time: f64,
        value: f32,
    },
    Delete {
        keys: Vec<TimelineKeyRef>,
        events: Vec<String>,
    },
    Interpolation {
        keys: Vec<TimelineKeyRef>,
        kind: MotionInterpolation,
    },
    EasingPreset {
        keys: Vec<TimelineKeyRef>,
        preset: zipzi_core::document::MotionEasingPreset,
    },
    FrameStep {
        keys: Vec<TimelineKeyRef>,
        frame_step: zipzi_core::document::MotionFrameStep,
    },
    TidyHandles {
        keys: Vec<TimelineKeyRef>,
    },
    AlignedHandle {
        end: TimelineKeyRef,
        handle: MotionBezierHandle,
        time: f64,
        value: f32,
    },
    Handle {
        end: TimelineKeyRef,
        handle: MotionBezierHandle,
        time: f64,
        value: f32,
    },
    Event {
        id: Option<String>,
        time: f64,
        value: String,
    },
    ScaleTime(f64),
    RetimeSelection {
        keys: Vec<TimelineKeyRef>,
        events: Vec<String>,
        fixed_end: MotionRetimeFixedEnd,
        moving_time: f64,
    },
    Timing {
        duration: f32,
        fps: f32,
        looping: bool,
        fade_in: Option<f32>,
        fade_out: Option<f32>,
    },
}
impl TimelineCommand {
    fn target(&self) -> String {
        match self {
            Self::WriteSelection(writes) => format!(
                "selection:{:?}",
                writes.iter().map(Self::target).collect::<Vec<_>>()
            ),
            Self::WriteValue {
                channel,
                track_id,
                selected_key,
                ..
            }
            | Self::InsertKey {
                channel,
                track_id,
                selected_key,
            } => format!("write:{channel:?}:{track_id:?}:{selected_key:?}"),
            Self::WriteBoneTranslation {
                bone,
                selected_keys,
                ..
            } => {
                format!("bone-translation:{bone}:{selected_keys:?}")
            }
            Self::WriteMeshDeform {
                mesh,
                vertex,
                influence,
                selected_key,
                ..
            } => {
                format!("mesh-deform:{mesh}:{vertex}:{influence:?}:{selected_key:?}")
            }
            Self::MoveKeys { keys, anchor, .. } => format!("move:{keys:?}:{anchor:?}"),
            Self::SetKey { key, .. } => format!("key:{key:?}"),
            Self::Delete { keys, events } => format!("delete:{keys:?}:{events:?}"),
            Self::Interpolation { keys, .. } => format!("interpolation:{keys:?}"),
            Self::EasingPreset { keys, .. } => format!("preset:{keys:?}"),
            Self::FrameStep { keys, .. } => format!("frame-step:{keys:?}"),
            Self::TidyHandles { keys } => format!("tidy:{keys:?}"),
            Self::AlignedHandle { end, handle, .. } => format!("aligned:{end:?}:{handle:?}"),
            Self::Handle { end, handle, .. } => format!("handle:{end:?}:{handle:?}"),
            Self::Event { id, .. } => format!("event:{id:?}"),
            Self::ScaleTime(_) => "scale".into(),
            Self::RetimeSelection {
                keys,
                events,
                fixed_end,
                ..
            } => format!("retime:{keys:?}:{events:?}:{fixed_end:?}"),
            Self::Timing { .. } => "timing".into(),
        }
    }
}

pub struct TimelineEdit {
    pub(crate) draft: crate::runtime_host::HostedDraft,
    pub owner: Option<crate::TimelineBinding>,
    pub identity: TimelineCandidateIdentity,
    pub base_version: Version,
    pub local_time: f64,
    pub candidate: zipzi_core::document::MotionClip,
    original_candidate: zipzi_core::document::MotionClip,
    original_projection: Arc<TimelineProjection>,
    source: Arc<AnimationSource>,
    target: Option<String>,
    track_id: String,
    key_id: String,
    secondary_bone_ids: [String; 2],
    selection_ids: Vec<[String; 2]>,
    event_id: String,
}
impl TimelineEdit {
    fn prepare(
        &mut self,
        command: &TimelineCommand,
        snap: bool,
    ) -> Result<(zipzi_core::document::MotionClip, Vec<MotionCurveEdit>)> {
        let mut clip = self.original_candidate.clone();
        let mut curves = Vec::new();
        if let TimelineCommand::WriteSelection(writes) = command {
            ensure!(!writes.is_empty(), "Select at least one field or vertex");
            self.selection_ids.resize_with(writes.len(), || {
                std::array::from_fn(|_| uuid::Uuid::new_v4().to_string())
            });
            let mut mesh_ids = std::collections::HashMap::new();
            for (i, write) in writes.iter().enumerate() {
                let index = match write {
                    TimelineCommand::WriteMeshDeform { mesh, .. } => {
                        *mesh_ids.entry(mesh.as_str()).or_insert(i)
                    }
                    TimelineCommand::WriteValue { .. } | TimelineCommand::InsertKey { .. } => i,
                    _ => anyhow::bail!("Invalid selection edit"),
                };
                let [track, key] = &self.selection_ids[index];
                self.prepare_command(write, snap, (track, key), &mut clip, &mut curves)?;
            }
        } else {
            self.prepare_command(
                command,
                snap,
                (&self.track_id, &self.key_id),
                &mut clip,
                &mut curves,
            )?;
        }
        Ok((clip, curves))
    }

    fn prepare_command(
        &self,
        command: &TimelineCommand,
        snap: bool,
        ids: (&str, &str),
        clip: &mut zipzi_core::document::MotionClip,
        curves: &mut Vec<MotionCurveEdit>,
    ) -> Result<()> {
        let projection = &self.original_projection;
        let validate_key = |key: &TimelineKeyRef| -> Result<()> {
            ensure!(
                projection.key(key).is_some(),
                "Key no longer exists in this clip"
            );
            Ok(())
        };
        let intervals = |keys: &Vec<TimelineKeyRef>| -> Result<Vec<zipzi_sdk::MotionKeyRef>> {
            let settings = projection.curve_settings(keys, false);
            ensure!(
                settings.enabled(),
                "Curve settings unavailable: {:?}",
                settings.disabled
            );
            Ok(settings.keys.iter().map(TimelineKeyRef::sdk).collect())
        };
        match command {
            TimelineCommand::WriteSelection(_) => {
                unreachable!("selection is expanded before preparation")
            }
            TimelineCommand::WriteBoneTranslation {
                bone,
                selected_keys,
                values,
            } => {
                use zipzi_core::skeleton::BoneChannel;
                for ((channel, selected), value) in [BoneChannel::X, BoneChannel::Y]
                    .into_iter()
                    .zip(selected_keys)
                    .zip(values)
                {
                    if let Some(value) = value {
                        self.write(
                            ids,
                            projection,
                            clip,
                            curves,
                            &TimelineChannelId::Bone {
                                bone_id: bone.clone(),
                                channel,
                            },
                            None,
                            selected.as_ref(),
                            Some(*value),
                            false,
                        )?;
                    }
                }
            }
            TimelineCommand::WriteMeshDeform {
                mesh,
                vertex,
                influence,
                selected_key,
                x,
                y,
            } => {
                let channel = projection
                    .channel(&TimelineChannelId::MeshDeform(mesh.clone()))
                    .ok_or_else(|| anyhow::anyhow!("Mesh deform channel no longer exists"))?;
                ensure!(channel.editable, "Mesh deform track is read only");
                let time = if let Some(reference) = selected_key {
                    let key = projection
                        .key(reference)
                        .filter(|_| channel.tracks.contains(&reference.track_id))
                        .ok_or_else(|| anyhow::anyhow!("Mesh deform key no longer exists"))?;
                    ensure!(key.time_editable, "Mesh deform key is read only");
                    key.time as f32
                } else {
                    timeline_time(self.local_time, projection.fps, snap)?
                };
                if selected_key.is_none()
                    && let Some(track) = channel.tracks.first()
                    && let Some(key) = projection.tracks[track]
                        .keys
                        .iter()
                        .find(|key| key.time == f64::from(time))
                {
                    ensure!(key.time_editable, "Mesh deform key is read only");
                }
                let sample = super::mesh_deform::sample_mesh_deform(
                    self.source.document(),
                    &self.original_candidate,
                    mesh,
                    *vertex,
                    *influence,
                    time,
                )?;
                let offset = zipzi_core::Vec2::new(
                    x.map_or(sample.offset.x, |x| x - sample.base.x),
                    y.map_or(sample.offset.y, |y| y - sample.base.y),
                );
                if let Some(influence_id) = influence {
                    curves.push(MotionCurveEdit::WriteMeshInfluenceDeformKey {
                        mesh: mesh.clone(),
                        vertex_id: *vertex,
                        influence_id: *influence_id,
                        track_id: ids.0.to_owned(),
                        key_id: ids.1.to_owned(),
                        time,
                        offset,
                    });
                } else {
                    curves.push(MotionCurveEdit::WriteMeshDeformKey {
                        mesh: mesh.clone(),
                        vertex_id: *vertex,
                        track_id: ids.0.to_owned(),
                        key_id: ids.1.to_owned(),
                        time,
                        offset,
                    });
                }
            }
            TimelineCommand::WriteValue {
                channel,
                track_id,
                selected_key,
                value,
            } => self.write(
                ids,
                &projection,
                clip,
                curves,
                channel,
                track_id.as_deref(),
                selected_key.as_ref(),
                Some(*value),
                snap,
            )?,
            TimelineCommand::InsertKey {
                channel,
                track_id,
                selected_key,
            } => self.write(
                ids,
                &projection,
                clip,
                curves,
                channel,
                track_id.as_deref(),
                selected_key.as_ref(),
                None,
                snap,
            )?,
            TimelineCommand::MoveKeys {
                keys,
                anchor,
                time_delta,
                value_delta,
            } => {
                ensure!(
                    time_delta.is_finite() && value_delta.is_finite() && keys.contains(anchor),
                    "Invalid key movement"
                );
                for key in keys {
                    validate_key(key)?;
                    let track = &projection.tracks[&key.track_id];
                    ensure!(
                        track.editable
                            || (*value_delta == 0. && projection.key(key).unwrap().time_editable),
                        "Key movement is unavailable"
                    );
                }
                if *time_delta == 0. && *value_delta == 0. {
                    return Ok(());
                }
                ensure!(
                    *value_delta == 0. || keys.iter().all(|key| key.track_id == anchor.track_id),
                    "Value movement requires a single concrete track"
                );
                let anchor_time = projection.key(anchor).unwrap().time;
                let mut delta = if *time_delta == 0. {
                    0.
                } else {
                    f64::from(timeline_time(
                        anchor_time + time_delta,
                        projection.fps,
                        snap,
                    )?) - anchor_time
                };
                let lower = keys
                    .iter()
                    .map(|key| -projection.key(key).unwrap().time)
                    .fold(f64::NEG_INFINITY, f64::max);
                let upper = keys
                    .iter()
                    .map(|key| projection.duration - projection.key(key).unwrap().time)
                    .fold(f64::INFINITY, f64::min);
                ensure!(lower <= upper, "Selected key span exceeds motion duration");
                if *time_delta != 0. {
                    delta = delta.clamp(lower, upper);
                }
                let moves = keys
                    .iter()
                    .map(|key| {
                        let point = projection.key(key).unwrap();
                        let value = if *value_delta == 0. {
                            point.value
                        } else {
                            let range = projection
                                .channel(&projection.tracks[&key.track_id].channel)
                                .unwrap()
                                .input_range()
                                .unwrap_or((-f32::MAX, f32::MAX));
                            (f64::from(point.value) + value_delta)
                                .clamp(f64::from(range.0), f64::from(range.1))
                                as f32
                        };
                        MotionKeyMove {
                            key: key.sdk(),
                            point: MotionPoint {
                                time: (point.time + delta) as f32,
                                value,
                            },
                        }
                    })
                    .collect::<Vec<_>>();
                curves.push(MotionCurveEdit::MoveKeys(moves));
            }
            TimelineCommand::SetKey { key, time, value } => {
                validate_key(key)?;
                let original_time = projection.key(key).unwrap().time;
                // A value-only inspector edit must not quantize an imported key.
                let time = if *time == original_time {
                    original_time as f32
                } else {
                    timeline_time(*time, projection.fps, snap)?
                };
                curves.push(MotionCurveEdit::MoveKeys(vec![MotionKeyMove {
                    key: key.sdk(),
                    point: MotionPoint {
                        time,
                        value: *value,
                    },
                }]));
            }
            TimelineCommand::Delete { keys, events } => {
                for key in keys {
                    validate_key(key)?;
                }
                curves.push(MotionCurveEdit::DeleteKeys(
                    keys.iter().map(TimelineKeyRef::sdk).collect(),
                ));
                for id in events {
                    ensure!(
                        clip.events.iter().any(|event| &event.id == id),
                        "Event no longer exists"
                    );
                }
                clip.events.retain(|event| !events.contains(&event.id));
            }
            TimelineCommand::Interpolation { keys, kind } => {
                curves.push(MotionCurveEdit::Interpolation {
                    keys: intervals(keys)?,
                    kind: *kind,
                });
            }
            TimelineCommand::EasingPreset { keys, preset } => {
                curves.push(MotionCurveEdit::EasingPreset {
                    keys: intervals(keys)?,
                    preset: *preset,
                })
            }
            TimelineCommand::FrameStep { keys, frame_step } => {
                curves.push(MotionCurveEdit::FrameStep {
                    keys: intervals(keys)?,
                    frame_step: *frame_step,
                })
            }
            TimelineCommand::TidyHandles { keys } => curves.push(MotionCurveEdit::TidyHandles {
                keys: intervals(keys)?,
            }),
            TimelineCommand::Handle {
                end,
                handle,
                time,
                value,
            }
            | TimelineCommand::AlignedHandle {
                end,
                handle,
                time,
                value,
            } => {
                validate_key(end)?;
                ensure!(
                    projection
                        .display_handles(end)
                        .is_some_and(|handles| handles.value_editable),
                    "Bezier handles are read-only for this segment"
                );
                ensure!(time.is_finite(), "Invalid handle time");
                let point = MotionPoint {
                    time: *time as f32,
                    value: *value,
                };
                curves.push(
                    if matches!(command, TimelineCommand::AlignedHandle { .. }) {
                        MotionCurveEdit::BezierHandleAligned {
                            end: end.sdk(),
                            handle: *handle,
                            point,
                        }
                    } else {
                        MotionCurveEdit::BezierHandle {
                            end: end.sdk(),
                            handle: *handle,
                            point,
                        }
                    },
                );
            }
            TimelineCommand::Event { id, time, value } => {
                if let Some(id) = id {
                    let event = clip
                        .events
                        .iter_mut()
                        .find(|event| &event.id == id)
                        .ok_or_else(|| anyhow::anyhow!("Event no longer exists"))?;
                    if *time != f64::from(event.time) {
                        event.time = timeline_time(*time, projection.fps, snap)?;
                    }
                    event.value = value.clone();
                } else {
                    clip.events.push(MotionEvent {
                        id: self.event_id.clone(),
                        time: timeline_time(*time, projection.fps, snap)?,
                        value: value.clone(),
                        extensions: Default::default(),
                        skeletal: None,
                    });
                }
            }
            TimelineCommand::ScaleTime(duration) => {
                ensure!(duration.is_finite(), "Invalid duration");
                curves.push(MotionCurveEdit::ScaleTime {
                    duration: *duration as f32,
                });
            }
            TimelineCommand::RetimeSelection { .. } => {
                unreachable!("retiming uses the Draft baseline")
            }
            TimelineCommand::Timing {
                duration,
                fps,
                looping,
                fade_in,
                fade_out,
            } => {
                clip.duration = *duration;
                clip.fps = *fps;
                clip.looping = *looping;
                clip.fade_in = *fade_in;
                clip.fade_out = *fade_out;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        ids: (&str, &str),
        projection: &TimelineProjection,
        clip: &mut zipzi_core::document::MotionClip,
        curves: &mut Vec<MotionCurveEdit>,
        channel_id: &TimelineChannelId,
        track_id: Option<&str>,
        selected: Option<&TimelineKeyRef>,
        value: Option<f32>,
        snap: bool,
    ) -> Result<()> {
        let channel = projection
            .channel(channel_id)
            .ok_or_else(|| anyhow::anyhow!("Missing channel"))?;
        ensure!(channel.editable, "Channel is read-only");
        if let Some(value) = value {
            ensure!(
                value.is_finite()
                    && channel
                        .input_range()
                        .is_none_or(|(min, max)| (min..=max).contains(&value)),
                "Value outside channel range"
            );
        }
        let track_id = match track_id {
            Some(id) => {
                ensure!(
                    channel.tracks.iter().any(|track| track == id),
                    "Track belongs to another channel"
                );
                Some(id)
            }
            None => {
                ensure!(
                    channel.tracks.len() <= 1,
                    "Choose a concrete track for this duplicate target"
                );
                channel.tracks.first().map(String::as_str)
            }
        };
        let selected = if let Some(key) = selected {
            ensure!(
                key.clip_id == projection.clip_id && Some(key.track_id.as_str()) == track_id,
                "Selected key belongs to another track"
            );
            projection
                .key(key)
                .filter(|key| key.time == self.local_time)
        } else {
            None
        };
        let time = selected.map_or_else(
            || timeline_time(self.local_time, projection.fps, snap),
            |key| Ok(key.time as f32),
        )?;
        match channel_id {
            TimelineChannelId::Constraint { id, channel } => {
                curves.push(MotionCurveEdit::WriteConstraintKey {
                    constraint: id.clone(),
                    channel: *channel,
                    track_id: ids.0.to_owned(),
                    key_id: ids.1.to_owned(),
                    time,
                    value,
                });
                return Ok(());
            }
            TimelineChannelId::PhysicsReset(id) => {
                ensure!(value.is_none(), "A physics reset has no scalar value");
                curves.push(MotionCurveEdit::InsertPhysicsReset {
                    constraint: id.clone(),
                    track_id: ids.0.to_owned(),
                    key_id: ids.1.to_owned(),
                    time,
                });
                return Ok(());
            }
            _ => {}
        }
        if let TimelineChannelId::Bone {
            bone_id,
            channel: component,
        } = channel_id
        {
            let value = value
                .map(|value| projection.bone_contribution(channel, time, value))
                .transpose()?;
            if let Some(key) = selected {
                if let Some(value) = value {
                    curves.push(MotionCurveEdit::MoveKeys(vec![MotionKeyMove {
                        key: key.reference.sdk(),
                        point: MotionPoint { time, value },
                    }]));
                }
            } else {
                let (track_id, key_id) = if *component == zipzi_core::skeleton::BoneChannel::Y
                    && ids.0 == self.track_id
                {
                    (
                        self.secondary_bone_ids[0].as_str(),
                        self.secondary_bone_ids[1].as_str(),
                    )
                } else {
                    ids
                };
                curves.push(MotionCurveEdit::WriteBoneKey {
                    bone: bone_id.clone(),
                    channel: *component,
                    track_id: track_id.to_owned(),
                    key_id: key_id.to_owned(),
                    time,
                    value,
                });
            }
            return Ok(());
        }
        if let Some(track_id) = track_id {
            let track = &projection.tracks[track_id];
            if let Some(key) =
                selected.or_else(|| track.keys.iter().find(|key| key.time as f32 == time))
            {
                if let Some(value) = value {
                    curves.push(MotionCurveEdit::MoveKeys(vec![MotionKeyMove {
                        key: key.reference.sdk(),
                        point: MotionPoint { time, value },
                    }]));
                }
            } else {
                curves.push(MotionCurveEdit::InsertKey {
                    track: track_id.into(),
                    id: ids.1.to_owned(),
                    time,
                    value,
                });
            }
        } else {
            clip.push_curve_track(MotionTrack {
                id: ids.0.to_owned(),
                target: channel_id
                    .target()
                    .ok_or_else(|| anyhow::anyhow!("Channel has no scalar target"))?,
                initial: MotionKey {
                    id: ids.1.to_owned(),
                    time,
                    value: value.unwrap_or(channel.default_value),
                },
                segments: Arc::new(vec![]),
                fade_in: None,
                fade_out: None,
                extensions: Default::default(),
            });
            ensure!(
                time >= 0. && time <= clip.duration,
                "New key is outside motion duration"
            );
        }
        Ok(())
    }
}

impl DocumentSession {
    pub(crate) fn cancel_timeline_edit(&mut self) {
        if self.animation.timeline.edit.take().is_some() {
            if let Some(state) = self.animation.timeline.current_mut() {
                state.generation = 0;
            }
            self.animation.playback.set_candidate(None);
            self.reconcile_animation();
        }
    }
    pub(crate) fn finish_timeline_edit(&mut self) -> Result<()> {
        if let Some(mut edit) = self.animation.timeline.edit.take() {
            let result = self.document.commit_timeline_draft(&mut edit.draft);
            if result.is_err() && edit.draft.is_active() {
                self.animation.timeline.edit = Some(edit);
                return result;
            }
            self.animation.playback.set_candidate(None);
            if let Some(state) = self.animation.timeline.current_mut() {
                state.generation = 0;
            }
            self.reconcile_animation();
            result?;
        }
        Ok(())
    }
}

impl Editor {
    pub fn timeline_projection(&self) -> Option<Arc<TimelineProjection>> {
        self.active_session()?
            .animation
            .timeline
            .current()
            .map(|state| state.projection.clone())
    }
    pub fn timeline_view(&self) -> Option<&TimelineViewState> {
        Some(&self.active_session()?.animation.timeline.current()?.view)
    }
    /// Share the cached visible layout with UI render closures without cloning keys.
    pub fn timeline_visible_rows(&self) -> Option<Arc<[TimelineRow]>> {
        Some(
            self.active_session()?
                .animation
                .timeline
                .current()?
                .visible
                .clone(),
        )
    }
    pub fn timeline_rows(&self) -> Option<&[TimelineRow]> {
        Some(&self.active_session()?.animation.timeline.current()?.visible)
    }
    /// Acknowledge a UI reveal without ending the candidate that requested it.
    pub fn acknowledge_timeline_reveal(
        &mut self,
        document: DocumentId,
        row: &TimelineRowId,
        scroll: f64,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            scroll.is_finite() && scroll >= 0.,
            "Invalid timeline scroll"
        );
        if let Some(state) = self
            .active_session_mut()
            .unwrap()
            .animation
            .timeline
            .current_mut()
        {
            if state.view.reveal_row.as_ref() == Some(row) {
                state.view.scroll = scroll;
                state.view.reveal_row = None;
            }
        }
        Ok(())
    }
    pub fn timeline_baseline_projection(&self) -> Option<Arc<TimelineProjection>> {
        self.timeline_edit()
            .map(|edit| edit.original_projection.clone())
            .or_else(|| self.timeline_projection())
    }
    pub fn timeline_edit(&self) -> Option<&TimelineEdit> {
        self.active_session()?.animation.timeline.edit.as_ref()
    }
    /// Delayed panel callbacks may only cancel the candidate they started.
    pub fn cancel_timeline_edit_for(
        &mut self,
        document: DocumentId,
        token: TimelineCandidateIdentity,
    ) -> bool {
        if self.active_id() != Some(document)
            || !self
                .timeline_edit()
                .is_some_and(|edit| edit.identity.edit == token.edit)
        {
            return false;
        }
        self.cancel_timeline_edit();
        true
    }
    pub fn cancel_timeline_edit(&mut self) {
        if self
            .pose_drag
            .as_ref()
            .is_some_and(|drag| drag.owner.binding.kind == crate::ViewportKind::Animation)
        {
            self.cancel_pose_interaction();
        }
        if let Some(session) = self.active_session_mut() {
            session.cancel_timeline_edit();
        }
    }
    pub fn update_timeline_view(
        &mut self,
        document: DocumentId,
        update: impl FnOnce(&mut TimelineViewState),
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        let state = self
            .active_session()
            .unwrap()
            .animation
            .timeline
            .current()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let mut view = state.view.clone();
        update(&mut view);
        let selection_changed = state.view.channels != view.channels
            || state.view.keys != view.keys
            || state.view.events != view.events;
        ensure!(
            view.time_range.0.is_finite()
                && view.time_range.1.is_finite()
                && view.time_range.0 < view.time_range.1
                && view.scroll.is_finite()
                && view.scroll >= 0.,
            "Invalid timeline view"
        );
        self.cancel_timeline_edit();
        if selection_changed {
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .inspected = None;
        }
        let state = self
            .active_session_mut()
            .unwrap()
            .animation
            .timeline
            .current_mut()
            .unwrap();
        let visibility_changed = state.view.collapsed != view.collapsed
            || state.view.search != view.search
            || state.view.filter != view.filter
            || (state.view.mode != view.mode
                && state.projection.channels.iter().any(|channel| {
                    channel.id.visible_in(state.view.mode) != channel.id.visible_in(view.mode)
                }));
        state.view = view;
        if visibility_changed {
            state.refresh_visible();
        } else {
            state.retain_selection();
        }
        Ok(())
    }
    /// Camera motion is allowed during a candidate gesture and never changes selection.
    pub fn navigate_timeline_view(
        &mut self,
        document: DocumentId,
        time_range: (f64, f64),
        scroll: f64,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            time_range.0.is_finite()
                && time_range.0 >= 0.
                && time_range.1.is_finite()
                && time_range.0 < time_range.1
                && scroll.is_finite()
                && scroll >= 0.,
            "Invalid timeline navigation"
        );
        let state = self
            .active_session_mut()
            .unwrap()
            .animation
            .timeline
            .current_mut()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        state.view.time_range = time_range;
        state.view.scroll = scroll;
        Ok(())
    }
    pub fn create_timeline_motion(&mut self, document: DocumentId) -> Result<String> {
        let result = self.create_timeline_motion_result(document)?;
        Ok(result
            .suggested_selection
            .iter()
            .find(|r| r.kind == crate::ObjectKind::Motion)
            .unwrap()
            .id
            .clone())
    }
    /// Preserve the existing New Motion activation while returning the same
    /// receipt and view hints as every other authoring entry point.
    pub fn create_timeline_motion_result(
        &mut self,
        document: DocumentId,
    ) -> Result<crate::OperationResult> {
        self.ensure_animation_target(document)?;
        self.cancel_timeline_edit();
        let result = self
            .active_session_mut()
            .unwrap()
            .document
            .create_timeline_clip()?;
        let id = result
            .suggested_selection
            .iter()
            .find(|r| r.kind == crate::ObjectKind::Motion)
            .unwrap()
            .id
            .clone();
        self.select_motion(
            document,
            MotionSelection {
                clip_id: id,
                entry: None,
            },
        )?;
        self.set_animation_preview_mode(document, AnimationPreviewMode::Editing)?;
        Ok(result)
    }
    pub fn begin_timeline_edit(
        &mut self,
        document: DocumentId,
        label: impl Into<String>,
    ) -> Result<TimelineCandidateIdentity> {
        self.ensure_animation_target(document)?;
        self.set_physics_manual(document, false)?;
        ensure!(
            !self.animation().unwrap().playing,
            "Pause before editing the timeline"
        );
        self.cancel_timeline_edit();
        self.pause_animation();
        let session = self.active_session_mut().unwrap();
        session.document.finish_edit()?;
        session.reconcile_animation();
        if !session.animation.playback.head_located {
            if let Some(frame) = &session.animation.playback.presented {
                session.animation.playback.time = frame.time;
                session.animation.playback.edit_time = session
                    .animation
                    .playback
                    .motion
                    .as_ref()
                    .and_then(|motion| {
                        frame
                            .motion_positions
                            .iter()
                            .find(|position| position.motion_id == motion.clip_id)
                    })
                    .map_or(frame.time, |position| position.local_time);
            }
        }
        if session.animation.playback.preview_mode == AnimationPreviewMode::Editing {
            session.animation.playback.time = session.animation.playback.edit_time;
        }
        session.animation.playback.head_located = true;
        let clip_id = session
            .animation
            .timeline
            .active
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let source = Arc::new(session.document.animation_source());
        let original = source
            .document()
            .motion(clip_id)
            .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?
            .clone();
        ensure!(
            !original.has_extensions(),
            "Reimport motion3 to edit unknown fields"
        );
        let candidate = original.clone();
        let original_projection = session
            .animation
            .timeline
            .current()
            .unwrap()
            .projection
            .clone();
        session.animation.timeline.next_edit += 1;
        let identity = TimelineCandidateIdentity {
            edit: session.animation.timeline.next_edit,
            revision: 0,
        };
        let zipzi_sdk::QuerySource::Published(base_version) = source.snapshot.source else {
            anyhow::bail!("Finish the inspector gesture first");
        };
        let draft = session
            .document
            .session
            .begin_draft(label, Some(base_version))?
            .interactive()?;
        session.animation.timeline.edit = Some(TimelineEdit {
            draft,
            owner: None,
            identity,
            base_version,
            original_candidate: candidate.clone(),
            original_projection,
            source,
            candidate,
            local_time: f64::from(session.animation.playback.edit_time),
            target: None,
            track_id: uuid::Uuid::new_v4().to_string(),
            key_id: uuid::Uuid::new_v4().to_string(),
            selection_ids: Vec::new(),
            secondary_bone_ids: std::array::from_fn(|_| uuid::Uuid::new_v4().to_string()),
            event_id: uuid::Uuid::new_v4().to_string(),
        });
        session.animation.playback.set_candidate(Some(identity));
        Ok(identity)
    }
    /// Keep the gesture token returned by begin across updates. Only its edit ID
    /// is matched here; the returned revision identifies each immutable candidate.
    pub fn update_timeline_edit(
        &mut self,
        document: DocumentId,
        gesture: TimelineCandidateIdentity,
        command: TimelineCommand,
    ) -> Result<TimelineCandidateIdentity> {
        self.ensure_animation_target(document)?;
        let session = self.active_session_mut().unwrap();
        let snap = session
            .animation
            .timeline
            .current()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?
            .view
            .snap;
        let previous_projection = session
            .animation
            .timeline
            .current()
            .unwrap()
            .projection
            .clone();
        let edit = session
            .animation
            .timeline
            .edit
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("No timeline edit"))?;
        ensure!(
            edit.identity.edit == gesture.edit,
            "Timeline gesture changed"
        );
        ensure!(
            edit.base_version == session.document.session.version(),
            "Timeline edit is stale"
        );
        let target = command.target();
        ensure!(
            edit.target
                .as_ref()
                .is_none_or(|expected| expected == &target),
            "Gesture target changed"
        );
        let clip_id = edit.original_candidate.id.clone();
        if let TimelineCommand::RetimeSelection {
            keys,
            events,
            fixed_end,
            moving_time,
        } = &command
        {
            let curve = edit.original_projection.retime_command(
                keys,
                events,
                *fixed_end,
                *moving_time,
                snap,
            )?;
            edit.draft
                .preview_from_baseline(|commands| commands.edit_motion_curve(&clip_id, curve))?;
        } else {
            let (clip, curves) = edit.prepare(&command, snap)?;
            let replace = clip != edit.original_candidate;
            edit.draft.preview_from_baseline(|commands| {
                if replace {
                    commands.replace_motion(clip)?;
                }
                commands.edit_motion_curves(&clip_id, curves)?;
                Ok(())
            })?;
        }
        let snapshot = edit.draft.read_snapshot()?;
        let candidate = snapshot
            .snapshot
            .document()
            .motion(&clip_id)
            .expect("Timeline clip")
            .clone();
        edit.target = Some(target);
        if candidate != edit.candidate {
            let source = Arc::new(AnimationSource {
                snapshot: edit.source.snapshot.clone(),
                textures: edit.source.textures.clone(),
                candidate: Some(Arc::new(snapshot)),
            });
            let incremental = matches!(
                command,
                TimelineCommand::WriteValue { .. }
                    | TimelineCommand::WriteSelection(_)
                    | TimelineCommand::WriteBoneTranslation { .. }
                    | TimelineCommand::WriteMeshDeform { .. }
            )
            .then(|| previous_projection.with_value_changes(&edit.candidate, &candidate))
            .flatten();
            let projection = Arc::new(match incremental {
                Some(projection) => projection,
                None => TimelineProjection::from_clip(&session.document, &candidate)?,
            });
            let same_rows = Arc::ptr_eq(&previous_projection.rows, &projection.rows);
            let may_insert = matches!(
                command,
                TimelineCommand::WriteValue { .. }
                    | TimelineCommand::WriteSelection(_)
                    | TimelineCommand::WriteBoneTranslation { .. }
                    | TimelineCommand::InsertKey { .. }
                    | TimelineCommand::WriteMeshDeform { .. }
            );
            let added: Vec<_> = if same_rows || !may_insert {
                vec![]
            } else {
                projection
                    .tracks
                    .values()
                    .flat_map(|track| &track.keys)
                    .filter(|key| edit.original_projection.key(&key.reference).is_none())
                    .map(|key| key.reference.clone())
                    .collect()
            };
            edit.candidate = candidate;
            edit.identity.revision += 1;
            session
                .animation
                .playback
                .set_candidate(Some(edit.identity));
            session.animation.playback.source = Some(source);
            let state = session.animation.timeline.current_mut().unwrap();
            state.projection = projection;
            // Value changes do not change filtering, hierarchy or selection.
            if !same_rows {
                if added.is_empty()
                    || session
                        .animation
                        .playback
                        .inspected
                        .as_ref()
                        .is_some_and(|r| !matches!(r.kind, crate::ObjectKind::Motion))
                {
                    state.refresh_visible();
                } else {
                    state.reveal(&added);
                }
            }
        }
        Ok(session.animation.timeline.edit.as_ref().unwrap().identity)
    }
    pub fn finish_timeline_edit(
        &mut self,
        document: DocumentId,
        gesture: TimelineCandidateIdentity,
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.timeline_edit()
                .is_some_and(|edit| edit.identity.edit == gesture.edit),
            "Timeline gesture changed"
        );
        self.active_session_mut().unwrap().finish_timeline_edit()
    }
    pub fn execute_timeline(
        &mut self,
        document: DocumentId,
        command: TimelineCommand,
    ) -> Result<()> {
        let gesture = self.begin_timeline_edit(document, "Edit motion")?;
        if let Err(error) = self.update_timeline_edit(document, gesture, command) {
            self.cancel_timeline_edit();
            return Err(error);
        }
        self.finish_timeline_edit(document, gesture)
    }
    pub fn delete_timeline_selection(&mut self, document: DocumentId) -> Result<()> {
        self.ensure_animation_target(document)?;
        let view = self
            .timeline_view()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let command = TimelineCommand::Delete {
            keys: view.keys.iter().cloned().collect(),
            events: view.events.iter().cloned().collect(),
        };
        if view.keys.is_empty() && view.events.is_empty() {
            return Ok(());
        }
        self.execute_timeline(document, command)
    }
}
