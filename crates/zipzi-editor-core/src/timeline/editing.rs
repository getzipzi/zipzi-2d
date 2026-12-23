use super::*;
use crate::{AnimationSource, DocumentId, DocumentSession, Editor, MotionSelection};
use anyhow::{Result, ensure};
use std::borrow::Cow;
use zipzi_core::document::{MotionClip, MotionEdit, MotionKey, MotionPoint, MotionTrack};
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_sdk::{MotionBezierHandle, MotionCurveEdit, MotionInterpolation, MotionKeyMove, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TimelineCandidateIdentity {
    pub edit: u64,
    pub revision: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallKeySelection {
    pub binding: crate::TimelineBinding,
    pub source: String,
    pub keys: Vec<String>,
}

impl Editor {
    pub fn call_key_selection(&self) -> Option<&CallKeySelection> {
        self.focused_function_curve().filter(|s| !s.keys.is_empty())
    }

    /// A focused lane can accept K without supplying keys for Delete or Copy.
    pub fn focused_function_curve(&self) -> Option<&CallKeySelection> {
        let selection = self.function_view_state()?.function_keys.as_ref()?;
        (self.timeline_binding_valid(selection.binding)
            && matches!(
                self.edit_target(),
                crate::EditTarget::Motion
                    | crate::EditTarget::Definition
                    | crate::EditTarget::Character
            ))
        .then_some(selection)
    }
    pub fn focus_motion_call(&mut self, binding: TimelineBinding, call: Option<String>) {
        if !self.timeline_binding_valid(binding) || self.edit_target() != crate::EditTarget::Motion
        {
            return;
        }
        let Some(view) = self.function_view_mut() else {
            return;
        };
        let changed = view.focused_call != call || view.function_keys.is_some();
        if call.is_some() {
            view.keys.clear();
            view.events.clear();
        }
        let inspect = call.is_some();
        view.focused_call = call;
        view.function_keys = None;
        if changed {
            view.selection_revision += 1;
        }
        if inspect {
            let selection = &mut self
                .active_session_mut()
                .unwrap()
                .animation
                .playback
                .selection;
            selection.inspected = None;
            selection.inspected_field = None;
        }
    }

    pub fn set_call_key_selection(
        &mut self,
        binding: crate::TimelineBinding,
        selection: Option<CallKeySelection>,
    ) {
        if !self.timeline_binding_valid(binding) {
            return;
        }
        if selection.as_ref().is_some_and(|s| s.binding != binding) {
            return;
        }
        let Some(view) = self.function_view_mut() else {
            return;
        };
        if view.function_keys == selection {
            return;
        }
        view.selection_revision += 1;
        if selection.is_some() {
            view.keys.clear();
            view.events.clear();
        }
        view.function_keys = selection;
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TimelineCommand {
    /// Absolute field values and vertex positions evaluated against one gesture baseline.
    WriteSelection(Vec<TimelineCommand>),
    /// Reuse another track's definition, or detach this call for local editing.
    CurveSource {
        track: String,
        source_track: Option<String>,
    },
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
    WriteWarpPoint {
        deformer: String,
        row: u32,
        column: u32,
        offset: zipzi_core::Vec2,
    },
    WriteDrawOrder {
        member: String,
        value: Option<i32>,
    },
    WriteSlotColor {
        slot: String,
        color: [f32; 4],
    },
    WriteSlotDarkColor {
        slot: String,
        color: [f32; 3],
    },
    WriteSequence {
        mesh: String,
        selected_key: Option<TimelineKeyRef>,
        index: usize,
        mode: zipzi_core::skeleton::SequenceMode,
        delay: f32,
    },
    WriteSlotAttachment {
        slot: String,
        placeholder_id: Option<String>,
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
        id: String,
        time: f64,
        value: String,
    },
    ScaleTime(f64),
    Timing {
        duration: f32,
        fps: f32,
        looping: bool,
        fade_in: Option<f32>,
        fade_out: Option<f32>,
    },
}
#[derive(PartialEq)]
enum TimelineEditTarget<'a> {
    Selection,
    CurveSource(&'a str),
    Write(
        &'a TimelineChannelId,
        Option<&'a str>,
        Option<&'a TimelineKeyRef>,
    ),
    BoneTranslation(&'a str, &'a [Option<TimelineKeyRef>; 2]),
    WarpPoint(&'a str, u32, u32),
    DrawOrder(&'a str),
    SlotColor(&'a str),
    SlotDarkColor(&'a str),
    Sequence(&'a str, Option<&'a TimelineKeyRef>),
    SlotAttachment(&'a str),
    MeshDeform(
        &'a str,
        zipzi_core::VertexId,
        Option<u32>,
        Option<&'a TimelineKeyRef>,
    ),
    Move(&'a [TimelineKeyRef], &'a TimelineKeyRef),
    Key(&'a TimelineKeyRef),
    Delete(&'a [TimelineKeyRef], &'a [String]),
    Interpolation(&'a [TimelineKeyRef]),
    EasingPreset(&'a [TimelineKeyRef]),
    FrameStep(&'a [TimelineKeyRef]),
    TidyHandles(&'a [TimelineKeyRef]),
    Handle(&'a TimelineKeyRef, MotionBezierHandle),
    AlignedHandle(&'a TimelineKeyRef, MotionBezierHandle),
    Event(&'a str),
    ScaleTime,
    Timing,
}

/// How a gesture can change a motion projection. Keep key discovery and
/// incremental updates together so each new command declares its behavior.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PreviewChange {
    /// Absolute writes can either change existing values or create keys.
    AbsoluteWrite,
    InsertKey,
    Values,
    RebuildWithNewKeys,
    Rebuild,
}

impl PreviewChange {
    fn may_insert(self) -> bool {
        matches!(
            self,
            Self::AbsoluteWrite | Self::InsertKey | Self::RebuildWithNewKeys
        )
    }

    fn incremental(
        self,
        projection: &TimelineProjection,
        model: &zipzi_core::state::DocumentState,
        previous: &MotionClip,
        next: &MotionClip,
    ) -> Option<TimelineProjection> {
        match self {
            Self::AbsoluteWrite => projection
                .with_value_changes(previous, next)
                .or_else(|| projection.with_key_changes(model, previous, next)),
            Self::InsertKey => projection.with_key_changes(model, previous, next),
            Self::Values => projection.with_value_changes(previous, next),
            Self::RebuildWithNewKeys | Self::Rebuild => None,
        }
    }
}

impl TimelineCommand {
    fn preview_change(&self) -> PreviewChange {
        use PreviewChange as P;
        match self {
            Self::WriteValue { .. }
            | Self::WriteSelection(_)
            | Self::WriteBoneTranslation { .. }
            | Self::WriteMeshDeform { .. } => P::AbsoluteWrite,
            Self::InsertKey { .. } => P::InsertKey,
            Self::WriteWarpPoint { .. }
            | Self::WriteDrawOrder { .. }
            | Self::WriteSlotColor { .. }
            | Self::WriteSlotDarkColor { .. }
            | Self::WriteSequence { .. }
            | Self::WriteSlotAttachment { .. } => P::RebuildWithNewKeys,
            Self::MoveKeys { time_delta, .. } if *time_delta == 0. => P::Values,
            Self::Handle { .. } | Self::AlignedHandle { .. } | Self::SetKey { .. } => P::Values,
            Self::MoveKeys { .. }
            | Self::CurveSource { .. }
            | Self::Delete { .. }
            | Self::Interpolation { .. }
            | Self::EasingPreset { .. }
            | Self::FrameStep { .. }
            | Self::TidyHandles { .. }
            | Self::Event { .. }
            | Self::ScaleTime(_)
            | Self::Timing { .. } => P::Rebuild,
        }
    }

    fn target(&self) -> TimelineEditTarget<'_> {
        use TimelineEditTarget as T;
        match self {
            Self::WriteSelection(_) => T::Selection,
            Self::CurveSource { track, .. } => T::CurveSource(track),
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
            } => T::Write(channel, track_id.as_deref(), selected_key.as_ref()),
            Self::WriteBoneTranslation {
                bone,
                selected_keys,
                ..
            } => T::BoneTranslation(bone, selected_keys),
            Self::WriteWarpPoint {
                deformer,
                row,
                column,
                ..
            } => T::WarpPoint(deformer, *row, *column),
            Self::WriteDrawOrder { member, .. } => T::DrawOrder(member),
            Self::WriteSlotColor { slot, .. } => T::SlotColor(slot),
            Self::WriteSlotDarkColor { slot, .. } => T::SlotDarkColor(slot),
            Self::WriteSequence {
                mesh, selected_key, ..
            } => T::Sequence(mesh, selected_key.as_ref()),
            Self::WriteSlotAttachment { slot, .. } => T::SlotAttachment(slot),
            Self::WriteMeshDeform {
                mesh,
                vertex,
                influence,
                selected_key,
                ..
            } => T::MeshDeform(mesh, *vertex, *influence, selected_key.as_ref()),
            Self::MoveKeys { keys, anchor, .. } => T::Move(keys, anchor),
            Self::SetKey { key, .. } => T::Key(key),
            Self::Delete { keys, events } => T::Delete(keys, events),
            Self::Interpolation { keys, .. } => T::Interpolation(keys),
            Self::EasingPreset { keys, .. } => T::EasingPreset(keys),
            Self::FrameStep { keys, .. } => T::FrameStep(keys),
            Self::TidyHandles { keys } => T::TidyHandles(keys),
            Self::AlignedHandle { end, handle, .. } => T::AlignedHandle(end, *handle),
            Self::Handle { end, handle, .. } => T::Handle(end, *handle),
            Self::Event { id, .. } => T::Event(id),
            Self::ScaleTime(_) => T::ScaleTime,
            Self::Timing { .. } => T::Timing,
        }
    }

    fn same_target(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::WriteSelection(left), Self::WriteSelection(right)) => {
                left.len() == right.len()
                    && left
                        .iter()
                        .zip(right)
                        .all(|(left, right)| left.same_target(right))
            }
            _ => self.target() == other.target(),
        }
    }
}

#[derive(PartialEq, Eq)]
enum MappingTarget {
    Keys(String, Vec<String>),
    Sample {
        call: String,
        port: String,
        curve: String,
        create: bool,
    },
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
    last_command: Option<TimelineCommand>,
    function_key: Option<MappingTarget>,
    channel_ids: std::collections::HashMap<TimelineChannelId, [String; 2]>,
    // A gesture always writes against the original clip, even after a preview.
    mesh_poses: HashMap<String, (f32, zipzi_animation::MeshDeformPose)>,
}

#[derive(Default)]
struct TimelineChanges {
    replacement: Option<MotionClip>,
    curves: Vec<MotionCurveEdit>,
    motion: Option<MotionEdit>,
}

impl TimelineEdit {
    fn stage(&mut self, clip_id: &str, command: &TimelineCommand, snap: bool) -> Result<()> {
        let TimelineChanges {
            replacement,
            curves,
            motion,
        } = self.prepare(command, snap)?;
        self.draft.preview_from_baseline(|commands| {
            if let Some(clip) = replacement {
                commands.replace_motion(clip)?;
            }
            if let Some(motion) = motion {
                commands.edit_motion(motion)?;
            }
            commands.edit_motion_curves(clip_id, curves)?;
            Ok(())
        })?;
        Ok(())
    }

    fn prepare(&mut self, command: &TimelineCommand, snap: bool) -> Result<TimelineChanges> {
        if let TimelineCommand::WriteSelection(writes) = command {
            ensure!(!writes.is_empty(), "Select at least one field or vertex");
            for write in writes {
                ensure!(
                    matches!(
                        write,
                        TimelineCommand::WriteValue { .. }
                            | TimelineCommand::SetKey { .. }
                            | TimelineCommand::CurveSource {
                                source_track: None,
                                ..
                            }
                            | TimelineCommand::InsertKey { .. }
                            | TimelineCommand::WriteMeshDeform { .. }
                    ),
                    "Invalid selection edit"
                );
                self.register_channel_ids(write);
                if writes.len() > 1
                    && let TimelineCommand::WriteMeshDeform {
                        mesh, selected_key, ..
                    } = write
                    && !self.mesh_poses.contains_key(mesh)
                {
                    let channel = TimelineChannelId::Property(StateProperty::MeshGeometry {
                        mesh: mesh.clone(),
                    });
                    let time = self.mesh_deform_time(&channel, selected_key.as_ref(), snap)?;
                    let pose = zipzi_animation::MeshDeformPose::sample(
                        self.source.document(),
                        &self.original_candidate,
                        mesh,
                        time,
                    )?;
                    self.mesh_poses.insert(mesh.clone(), (time, pose));
                }
            }
        } else {
            self.register_channel_ids(command);
        }
        let mut clip = Cow::Borrowed(&self.original_candidate);
        let mut changes = TimelineChanges::default();
        if let TimelineCommand::WriteSelection(writes) = command {
            for write in writes {
                self.prepare_command(write, snap, &mut clip, &mut changes)?;
            }
        } else {
            self.prepare_command(command, snap, &mut clip, &mut changes)?;
        }
        changes.replacement = match clip {
            Cow::Owned(clip) if clip != self.original_candidate => Some(clip),
            _ => None,
        };
        Ok(changes)
    }

    fn register_channel_ids(&mut self, command: &TimelineCommand) {
        let mut register = |channel| {
            self.channel_ids
                .entry(channel)
                .or_insert_with(|| std::array::from_fn(|_| uuid::Uuid::new_v4().to_string()));
        };
        match command {
            TimelineCommand::WriteValue { channel, .. }
            | TimelineCommand::InsertKey { channel, .. } => register(channel.clone()),
            TimelineCommand::WriteWarpPoint { deformer, .. } => register(
                StateProperty::WarpPoints {
                    deformer: deformer.clone(),
                }
                .into(),
            ),
            TimelineCommand::WriteMeshDeform { mesh, .. } => {
                register(TimelineChannelId::Property(StateProperty::MeshGeometry {
                    mesh: mesh.clone(),
                }))
            }
            TimelineCommand::WriteBoneTranslation { bone, .. } => {
                for channel in [
                    zipzi_core::skeleton::BoneChannel::X,
                    zipzi_core::skeleton::BoneChannel::Y,
                ] {
                    register(TimelineChannelId::Property(StateProperty::Bone {
                        bone: bone.clone(),
                        channel,
                    }));
                }
            }
            _ => {}
        }
    }

    fn ids_for(&self, channel: &TimelineChannelId) -> (&str, &str) {
        let [track, key] = &self.channel_ids[channel];
        (track, key)
    }

    fn prepare_command(
        &self,
        command: &TimelineCommand,
        snap: bool,
        clip: &mut Cow<'_, MotionClip>,
        changes: &mut TimelineChanges,
    ) -> Result<()> {
        let TimelineChanges { curves, motion, .. } = changes;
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
            TimelineCommand::CurveSource {
                track,
                source_track,
            } => {
                curves.push(match source_track {
                    Some(source_track) => MotionCurveEdit::Share {
                        track: track.clone(),
                        source_track: source_track.clone(),
                    },
                    None => MotionCurveEdit::MakeIndependent {
                        track: track.clone(),
                    },
                });
            }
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
                            projection,
                            clip,
                            curves,
                            &TimelineChannelId::Property(StateProperty::Bone {
                                bone: bone.clone(),
                                channel,
                            }),
                            None,
                            selected.as_ref(),
                            Some(*value),
                            false,
                        )?;
                    }
                }
            }
            TimelineCommand::WriteWarpPoint {
                deformer,
                row,
                column,
                offset,
            } => {
                let time = timeline_time(self.local_time, projection.fps, snap)?;
                let w = self
                    .source
                    .document()
                    .transform(deformer)
                    .and_then(|t| t.warp())
                    .ok_or_else(|| anyhow::anyhow!("Missing Warp"))?;
                ensure!(
                    *row <= w.rows && *column <= w.columns,
                    "Point outside Warp lattice"
                );
                let channel = TimelineChannelId::Property(StateProperty::WarpPoints {
                    deformer: deformer.clone(),
                });
                ensure!(
                    projection.channel(&channel).is_some_and(|c| c.editable),
                    "Warp is read-only"
                );
                let ids = self.ids_for(&channel);
                let track = clip
                    .skeletal
                    .as_ref()
                    .and_then(|s| s.channels.warps.get(deformer));
                let mut offsets = track
                    .and_then(|t| zipzi_core::skeleton::WarpKey::sample(&t.keys, time))
                    .unwrap_or_else(|| vec![zipzi_core::Vec2::default(); w.points.len()]);
                offsets[*row as usize * (w.columns as usize + 1) + *column as usize] = *offset;
                let bezier = track
                    .and_then(|t| t.keys.iter().find(|k| k.time == time))
                    .and_then(|k| k.bezier.clone());
                curves.push(MotionCurveEdit::WriteWarpKey {
                    deformer: deformer.clone(),
                    track_id: ids.0.into(),
                    key_id: ids.1.into(),
                    time,
                    offsets: Some(offsets),
                    bezier,
                });
            }
            TimelineCommand::WriteDrawOrder { member, value } => {
                let time = timeline_time(self.local_time, projection.fps, snap)?;
                curves.push(MotionCurveEdit::WriteDrawOrder {
                    member: member.clone(),
                    time,
                    value: *value,
                });
            }
            TimelineCommand::WriteSlotColor { slot, color } => {
                use zipzi_core::skeleton::SlotColorChannel as C;
                let time = timeline_time(self.local_time, projection.fps, snap)?;
                for (channel, value) in [C::Red, C::Green, C::Blue, C::Alpha]
                    .into_iter()
                    .zip(*color)
                {
                    curves.push(MotionCurveEdit::WriteSlotColorKey {
                        slot: slot.clone(),
                        channel,
                        track_id: uuid::Uuid::new_v4().to_string(),
                        key_id: uuid::Uuid::new_v4().to_string(),
                        time,
                        value: Some(value),
                    });
                }
            }
            TimelineCommand::WriteSlotDarkColor { slot, color } => {
                use zipzi_core::skeleton::SlotColorChannel as C;
                let time = timeline_time(self.local_time, projection.fps, snap)?;
                for (channel, value) in [C::DarkRed, C::DarkGreen, C::DarkBlue]
                    .into_iter()
                    .zip(*color)
                {
                    curves.push(MotionCurveEdit::WriteSlotColorKey {
                        slot: slot.clone(),
                        channel,
                        track_id: uuid::Uuid::new_v4().to_string(),
                        key_id: uuid::Uuid::new_v4().to_string(),
                        time,
                        value: Some(value),
                    });
                }
            }
            TimelineCommand::WriteSequence {
                mesh,
                index,
                mode,
                delay,
                selected_key,
            } => {
                let time = match selected_key {
                    Some(key) => {
                        validate_key(key)?;
                        let track = clip
                            .skeletal
                            .as_ref()
                            .and_then(|s| s.channels.sequences.get(mesh))
                            .filter(|t| t.id == key.track_id)
                            .ok_or_else(|| anyhow::anyhow!("Missing sequence track"))?;
                        let time = projection.key(key).unwrap().time as f32;
                        ensure!(
                            track
                                .keys
                                .iter()
                                .any(|k| k.id == key.key_id && k.time == time),
                            "Missing sequence key"
                        );
                        time
                    }
                    None => timeline_time(self.local_time, projection.fps, snap)?,
                };
                curves.push(MotionCurveEdit::WriteSequenceKey {
                    mesh: mesh.clone(),
                    track_id: None,
                    key: zipzi_core::skeleton::SequenceKey {
                        id: String::new(),
                        time,
                        index: *index,
                        mode: *mode,
                        delay: *delay,
                    },
                });
            }
            TimelineCommand::WriteSlotAttachment {
                slot,
                placeholder_id,
            } => {
                let time = timeline_time(self.local_time, projection.fps, snap)?;
                curves.push(MotionCurveEdit::WriteSlotAttachment {
                    slot: slot.clone(),
                    placeholder_id: placeholder_id.clone(),
                    time,
                    track_id: None,
                    key_id: None,
                });
            }
            TimelineCommand::WriteMeshDeform { .. } => {
                curves.push(self.prepare_mesh_deform(command, snap)?);
            }
            TimelineCommand::WriteValue {
                channel,
                track_id,
                selected_key,
                value,
            } => self.write(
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
                &projection,
                clip,
                curves,
                channel,
                track_id.as_deref(),
                selected_key.as_ref(),
                None,
                snap,
            )?,
            TimelineCommand::MoveKeys { .. } => {
                curves.extend(self.prepare_key_move(command, snap)?);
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
                if !keys.is_empty() {
                    for key in keys {
                        validate_key(key)?;
                    }
                    curves.push(MotionCurveEdit::DeleteKeys(
                        keys.iter().map(TimelineKeyRef::sdk).collect(),
                    ));
                }
                for id in events {
                    ensure!(
                        projection.events.iter().any(|event| &event.id == id),
                        "Event no longer exists"
                    );
                }
                if !events.is_empty() {
                    *motion = Some(MotionEdit::DeleteEvents {
                        ids: events.clone(),
                    });
                }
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
                let handles = projection
                    .display_handles(end)
                    .filter(|handles| handles.value_editable)
                    .ok_or_else(|| {
                        anyhow::anyhow!("Bezier handles are read-only for this segment")
                    })?;
                let aligned = matches!(command, TimelineCommand::AlignedHandle { .. });
                ensure!(
                    !aligned || handles.supports_alignment,
                    "This interval only supports independent handles"
                );
                ensure!(time.is_finite(), "Invalid handle time");
                let point = MotionPoint {
                    time: *time as f32,
                    value: *value,
                };
                curves.push(if aligned {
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
                });
            }
            TimelineCommand::Event { id, time, value } => {
                let event = projection
                    .events
                    .iter()
                    .find(|event| &event.id == id)
                    .ok_or_else(|| anyhow::anyhow!("Event no longer exists"))?;
                let time = (*time != f64::from(event.time))
                    .then(|| timeline_time(*time, projection.fps, snap))
                    .transpose()?;
                *motion = Some(MotionEdit::PatchEvent {
                    clip: self.original_candidate.id.clone(),
                    id: id.clone(),
                    time,
                    value: (value != &event.value).then(|| value.clone()),
                });
            }
            TimelineCommand::ScaleTime(duration) => {
                ensure!(duration.is_finite(), "Invalid duration");
                curves.push(MotionCurveEdit::ScaleTime {
                    duration: *duration as f32,
                });
            }
            TimelineCommand::Timing {
                duration,
                fps,
                looping,
                fade_in,
                fade_out,
            } => {
                let clip = clip.to_mut();
                clip.duration = *duration;
                clip.fps = *fps;
                clip.looping = *looping;
                clip.fade_in = *fade_in;
                clip.fade_out = *fade_out;
            }
        }
        Ok(())
    }

    fn mesh_deform_time(
        &self,
        channel_id: &TimelineChannelId,
        selected_key: Option<&TimelineKeyRef>,
        snap: bool,
    ) -> Result<f32> {
        let projection = &self.original_projection;
        let channel = projection
            .channel(channel_id)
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
        Ok(time)
    }

    fn prepare_mesh_deform(
        &self,
        command: &TimelineCommand,
        snap: bool,
    ) -> Result<MotionCurveEdit> {
        let TimelineCommand::WriteMeshDeform {
            mesh,
            vertex,
            influence,
            selected_key,
            x,
            y,
        } = command
        else {
            unreachable!("mesh deform command required");
        };
        let channel_id =
            TimelineChannelId::Property(StateProperty::MeshGeometry { mesh: mesh.clone() });
        let ids = self.ids_for(&channel_id);
        let time = self.mesh_deform_time(&channel_id, selected_key.as_ref(), snap)?;
        let single;
        let sample = if let Some((_, pose)) = self.mesh_poses.get(mesh).filter(|(t, _)| *t == time)
        {
            pose.get(*vertex, *influence)
                .ok_or_else(|| anyhow::anyhow!("Missing mesh deform target"))?
        } else {
            single = super::mesh_deform::sample_mesh_deform(
                self.source.document(),
                &self.original_candidate,
                mesh,
                *vertex,
                *influence,
                time,
            )?;
            &single
        };
        let offset = zipzi_core::Vec2::new(
            x.map_or(sample.offset.x, |x| x - sample.base.x),
            y.map_or(sample.offset.y, |y| y - sample.base.y),
        );
        Ok(if let Some(influence_id) = influence {
            MotionCurveEdit::WriteMeshInfluenceDeformKey {
                mesh: mesh.clone(),
                vertex_id: *vertex,
                influence_id: *influence_id,
                track_id: ids.0.to_owned(),
                key_id: ids.1.to_owned(),
                time,
                offset,
            }
        } else {
            MotionCurveEdit::WriteMeshDeformKey {
                mesh: mesh.clone(),
                vertex_id: *vertex,
                track_id: ids.0.to_owned(),
                key_id: ids.1.to_owned(),
                time,
                offset,
            }
        })
    }

    fn prepare_key_move(
        &self,
        command: &TimelineCommand,
        snap: bool,
    ) -> Result<Option<MotionCurveEdit>> {
        let TimelineCommand::MoveKeys {
            keys,
            anchor,
            time_delta,
            value_delta,
        } = command
        else {
            unreachable!("key movement command required");
        };
        let projection = &self.original_projection;
        ensure!(
            time_delta.is_finite() && value_delta.is_finite() && keys.contains(anchor),
            "Invalid key movement"
        );
        for key in keys {
            ensure!(
                projection.key(key).is_some(),
                "Key no longer exists in this clip"
            );
            let track = &projection.tracks[&key.track_id];
            ensure!(
                track.editable
                    || (*value_delta == 0. && projection.key(key).unwrap().time_editable),
                "Key movement is unavailable"
            );
        }
        if *time_delta == 0. && *value_delta == 0. {
            return Ok(None);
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
                        .clamp(f64::from(range.0), f64::from(range.1)) as f32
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
        Ok(Some(MotionCurveEdit::MoveKeys(moves)))
    }

    #[allow(clippy::too_many_arguments)]
    fn write(
        &self,
        projection: &TimelineProjection,
        clip: &mut Cow<'_, zipzi_core::document::MotionClip>,
        curves: &mut Vec<MotionCurveEdit>,
        channel_id: &TimelineChannelId,
        track_id: Option<&str>,
        selected: Option<&TimelineKeyRef>,
        value: Option<f32>,
        snap: bool,
    ) -> Result<()> {
        let ids = self.ids_for(channel_id);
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
            TimelineChannelId::Property(StateProperty::WarpPoints { deformer }) => {
                ensure!(value.is_none(), "Select the Warp control points");
                curves.push(MotionCurveEdit::WriteWarpKey {
                    deformer: deformer.clone(),
                    track_id: ids.0.to_owned(),
                    key_id: ids.1.to_owned(),
                    time,
                    offsets: None,
                    bezier: None,
                });
                return Ok(());
            }
            TimelineChannelId::Property(StateProperty::SlotColor { slot, channel }) => {
                curves.push(MotionCurveEdit::WriteSlotColorKey {
                    slot: slot.clone(),
                    channel: *channel,
                    track_id: ids.0.to_owned(),
                    key_id: ids.1.to_owned(),
                    time,
                    value,
                });
                return Ok(());
            }
            TimelineChannelId::Property(StateProperty::Constraint {
                constraint: id,
                channel,
            }) => {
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
        if let TimelineChannelId::Property(StateProperty::Bone {
            bone: bone_id,
            channel: component,
        }) = channel_id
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
                curves.push(MotionCurveEdit::WriteBoneKey {
                    bone: bone_id.clone(),
                    channel: *component,
                    track_id: ids.0.to_owned(),
                    key_id: ids.1.to_owned(),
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
            clip.to_mut().push_curve_track(MotionTrack {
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

impl TimelineProjection {
    fn keys_added_since(&self, before: &Self) -> Vec<TimelineKeyRef> {
        self.tracks
            .values()
            .flat_map(|track| &track.keys)
            .filter(|key| before.key(&key.reference).is_none())
            .map(|key| key.reference.clone())
            .collect()
    }
}

impl DocumentSession {
    pub(crate) fn cancel_timeline_edit(&mut self) {
        if let Some(edit) = self.animation.timeline.edit.take() {
            let published = self.document.committed_view();
            let same_base =
                published.source() == zipzi_sdk::QuerySource::Published(edit.base_version);
            if let Some(state) = self.animation.timeline.current_mut() {
                if same_base && state.projection.clip_id == edit.original_projection.clip_id {
                    state.projection = edit.original_projection;
                    state.record_published_input(published.model());
                    state.refresh_visible();
                } else {
                    state.timeline_input_id = None;
                }
            }
            self.animation.playback.set_candidate(None);
            self.reconcile_animation();
        }
    }
    pub(crate) fn finish_timeline_edit(&mut self) -> Result<()> {
        self.publish_timeline_edit(false)
    }

    fn publish_timeline_edit(&mut self, staged_selection: bool) -> Result<()> {
        if let Some(mut edit) = self.animation.timeline.edit.take() {
            let previous_frame = self.document.committed_model().frame_input_id();
            let result = self.document.commit_timeline_draft(&mut edit.draft);
            if result.is_err() && edit.draft.is_active() {
                self.animation.timeline.edit = Some(edit);
                return result.map(|_| ());
            }
            self.animation.playback.set_candidate(None);
            // A mapped motion can drive Modeling even while Animation owns
            // the active viewport. Retire its cached scene on publication.
            let published = self.document.committed_model();
            if published.frame_input_id() != previous_frame {
                self.invalidate_scene();
            }
            if let Some(state) = self.animation.timeline.current_mut() {
                let clip_id = &edit.original_candidate.id;
                let current = state.projection.clip_id == *clip_id;
                match &result {
                    Ok(receipt)
                        if current
                            && receipt.kind == zipzi_sdk::PublicationKind::Unchanged
                            && receipt.version == edit.base_version
                            && published.motion(clip_id) == Some(&edit.original_candidate) =>
                    {
                        state.projection = edit.original_projection.clone();
                        state.record_published_input(&published);
                        state.refresh_visible();
                    }
                    Ok(receipt)
                        if current
                            && (staged_selection || edit.identity.revision != 0)
                            && receipt.version.generation == edit.base_version.generation
                            && receipt.version.revision == edit.base_version.revision + 1
                            && receipt.content == published.content_id()
                            && (staged_selection
                                || published.motion(clip_id) == Some(&edit.candidate))
                            && !receipt.writes.setup_changed()
                            && receipt.writes.changed_orders().next().is_none()
                            && receipt.writes.changed_content_roots().next().is_none()
                            && !receipt
                                .writes
                                .root_changed(zipzi_core::state::RootDomain::EditorState)
                            && receipt.writes.records().iter().all(|write| {
                                write.domain == zipzi_core::state::RecordDomain::Motion
                                    && write.id == *clip_id
                            }) =>
                    {
                        if !staged_selection {
                            state.record_published_input(&published);
                        } else if let Some(projection) =
                            published.motion(clip_id).and_then(|next| {
                                edit.original_projection.with_key_changes(
                                    &published,
                                    &edit.original_candidate,
                                    next,
                                )
                            })
                        {
                            state.projection = Arc::new(projection);
                            state.record_published_input(&published);
                            state.refresh_visible();
                        } else {
                            state.timeline_input_id = None;
                        }
                    }
                    _ => state.timeline_input_id = None,
                }
            }
            self.reconcile_animation();
            result?;
            if let Some(state) = self.animation.timeline.current_mut() {
                // The single-command path never exposed a candidate. Resolve
                // key identities and selection only from the published clip.
                if staged_selection
                    && state.projection.clip_id == edit.original_candidate.id
                    && self
                        .animation
                        .playback
                        .selection
                        .inspected
                        .as_ref()
                        .is_none_or(|r| matches!(r.kind, crate::ObjectKind::Motion))
                {
                    let added = state.projection.keys_added_since(&edit.original_projection);
                    if !added.is_empty() {
                        state.reveal(&added);
                    }
                }
                state.follow_first_key(&edit.original_projection);
            }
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

    /// Mapping lanes only need the sampled program, not a complete object index.
    pub fn call_curve_model(&self) -> Option<zipzi_core::state::DocumentState> {
        let session = self.active_session()?;
        if let Some(edit) = &session.animation.timeline.edit
            && edit.function_key.is_some()
            && let Some(source) = &session.animation.playback.frames.source
        {
            return Some(source.evaluation_snapshot().document().clone());
        }
        Some(session.document.skeletal_document())
    }

    /// Inspect the exact model used by the current Timeline projection.
    pub fn timeline_document_view(&self) -> Option<crate::DocumentView> {
        let session = self.active_session()?;
        let document = &session.document;
        if let Some(edit) = &session.animation.timeline.edit
            && let Some(source) = &session.animation.playback.frames.source
            && (edit.function_key.is_some()
                || source.snapshot.source == edit.source.snapshot.source)
            && let Some(candidate) = &source.candidate
        {
            return Some(document.view_of_motion_edit(
                &edit.source.snapshot,
                candidate,
                &edit.candidate.id,
            ));
        }
        Some(document.view())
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
        // Transport changes and new key edits release any gesture pinned to the old pose.
        self.cancel_animation_weight_stroke();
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
        if state.view.search != view.search {
            view.scroll = 0.;
        }
        if selection_changed || state.view.search != view.search {
            view.focused_call = None;
            view.function_keys = None;
        }
        self.cancel_timeline_edit();
        if selection_changed {
            self.active_session_mut()
                .unwrap()
                .animation
                .playback
                .selection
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
            || (state.view.mode != view.mode
                && (state.unkeyed_object.is_some()
                    || state.projection.channels.iter().any(|channel| {
                        channel.id.visible_in(state.view.mode) != channel.id.visible_in(view.mode)
                    })));
        let scene_selection_changed = state.view.channels != view.channels
            || state.view.keys != view.keys
            || state.view.events != view.events
            || state.view.curve_focus != view.curve_focus;
        view.selection_revision =
            state.view.selection_revision + u64::from(scene_selection_changed);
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
        ensure!(
            self.active_id() == Some(document)
                && !self.is_busy()
                && !self.exiting()
                && !self.read_only_preview()
                && self.edit_target() != crate::EditTarget::SetupWeights,
            "Exit preview before creating a motion"
        );
        self.end_editing(document, crate::EditingLifecycle::ContextChange)?;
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
        Ok(result)
    }
    pub fn begin_timeline_edit(
        &mut self,
        document: DocumentId,
        label: impl Into<String>,
    ) -> Result<TimelineCandidateIdentity> {
        self.ensure_animation_target(document)?;
        ensure!(self.motion_target_writable(), "Choose an editable function");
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
            last_command: None,
            function_key: None,
            channel_ids: Default::default(),
            mesh_poses: Default::default(),
        });
        session.animation.playback.set_candidate(Some(identity));
        Ok(identity)
    }
    /// Call mappings have no MotionTrack. They still use the owning panel's
    /// Timeline draft, cancellation barriers and single publication on release.
    pub(super) fn update_call_curve(
        &mut self,
        document: DocumentId,
        gesture: TimelineCandidateIdentity,
        source: &str,
        keys: &[String],
        change: crate::FunctionCurveEdit,
    ) -> Result<TimelineCandidateIdentity> {
        use zipzi_core::function::FunctionDef;
        self.preview_mapping(
            document,
            gesture,
            MappingTarget::Keys(source.to_owned(), keys.to_vec()),
            |edit| {
                let owner = &edit.original_projection.context.definition;
                let program = edit
                    .source
                    .document()
                    .function_program()
                    .ok_or_else(|| anyhow::anyhow!("Missing function"))?;
                let Some(FunctionDef::Composite(body)) = program.definition(owner) else {
                    anyhow::bail!("Missing owner");
                };
                ensure!(
                    body.calls.iter().any(|call| call.function_id == source)
                        && program.caller_count(source) == 1,
                    "Select a local mapping"
                );
                let (_, next) = crate::document::changed_curve(program, source, keys, change)?;
                preview_curve(&mut edit.draft, source, next)?;
                Ok(())
            },
        )
    }

    /// One inline drag targets one call argument at a fixed parent coordinate.
    /// Rebuild from the original graph so a previously unkeyed sample is inserted once.
    pub fn preview_motion_sample(
        &mut self,
        binding: crate::TimelineBinding,
        gesture: TimelineCandidateIdentity,
        change: zipzi_core::function::FunctionEdit,
    ) -> Result<TimelineCandidateIdentity> {
        use zipzi_core::function::{Argument, FunctionDef, FunctionEdit};
        ensure!(
            self.timeline_edit_owned(binding, gesture),
            "Sample gesture changed"
        );
        let FunctionEdit::ArgumentKey {
            ref call,
            ref port,
            ref curve,
            create,
            ..
        } = change
        else {
            anyhow::bail!("Expected a motion sample");
        };
        let target = MappingTarget::Sample {
            call: call.clone(),
            port: port.clone(),
            curve: curve.clone(),
            create,
        };
        self.preview_mapping(binding.document, gesture, target, |edit| {
            let FunctionEdit::ArgumentKey {
                owner,
                axis,
                coordinate,
                call,
                port,
                curve,
                ..
            } = &change
            else {
                unreachable!()
            };
            let view = &edit.original_projection.context;
            ensure!(
                *owner == view.definition
                    && *axis == view.axis.id
                    && f64::from(*coordinate) == edit.local_time,
                "Sample target changed"
            );
            if !create {
                let program = edit
                    .source
                    .document()
                    .function_program()
                    .ok_or_else(|| anyhow::anyhow!("Missing function"))?;
                let Some(FunctionDef::Composite(body)) = program.definition(owner) else {
                    anyhow::bail!("Missing owner")
                };
                let Some(Argument::Output { call_id, .. }) = body
                    .calls
                    .iter()
                    .find(|c| &c.id == call)
                    .and_then(|c| c.arguments.get(port))
                else {
                    anyhow::bail!("Missing mapping")
                };
                ensure!(
                    program.caller_count(curve) == 1
                        && !body.outputs.iter().any(|o| &o.call_id == call_id)
                        && body
                            .calls
                            .iter()
                            .flat_map(|c| c.arguments.values())
                            .filter(
                                |a| matches!(a, Argument::Output {call_id:id,..} if id==call_id)
                            )
                            .count()
                            == 1,
                    "Select a local mapping"
                );
            }
            edit.draft
                .preview_from_baseline(|commands| commands.edit_function_batch(vec![change]))?;
            Ok(())
        })
    }

    fn preview_mapping(
        &mut self,
        document: DocumentId,
        gesture: TimelineCandidateIdentity,
        target: MappingTarget,
        update: impl FnOnce(&mut TimelineEdit) -> Result<()>,
    ) -> Result<TimelineCandidateIdentity> {
        self.ensure_animation_target(document)?;
        ensure!(self.motion_target_writable(), "Function changed");
        let session = self.active_session_mut().unwrap();
        let edit = session
            .animation
            .timeline
            .edit
            .as_mut()
            .ok_or_else(|| anyhow::anyhow!("No timeline edit"))?;
        ensure!(
            edit.identity.edit == gesture.edit
                && edit.base_version == session.document.session.version()
                && edit.last_command.is_none()
                && edit
                    .function_key
                    .as_ref()
                    .is_none_or(|previous| previous == &target),
            "Gesture target changed"
        );
        update(edit)?;
        let candidate = Arc::new(edit.draft.read_snapshot()?);
        edit.function_key.get_or_insert(target);
        edit.identity.revision += 1;
        session
            .animation
            .playback
            .set_candidate(Some(edit.identity));
        // Both the compiled function program and its clip must come from the
        // candidate. The published program still has the old argument curve.
        session.animation.playback.frames.source = Some(Arc::new(AnimationSource {
            physics_edit: None,
            snapshot: candidate.clone(),
            textures: edit.source.textures.clone(),
            candidate: Some(candidate),
        }));
        Ok(edit.identity)
    }

    /// Returning to the press value must also undo any track or key inserted by
    /// the preview. Keep the draft so cancellation and version checks still apply.
    pub(crate) fn restore_timeline_baseline(
        &mut self,
        document: DocumentId,
        gesture: TimelineCandidateIdentity,
    ) -> Result<TimelineCandidateIdentity> {
        self.ensure_animation_target(document)?;
        let session = self.active_session_mut().unwrap();
        let timeline = &mut session.animation.timeline;
        let edit = timeline
            .edit
            .as_mut()
            .filter(|edit| edit.identity == gesture && edit.function_key.is_none())
            .ok_or_else(|| anyhow::anyhow!("Timeline gesture changed"))?;
        ensure!(
            edit.base_version == session.document.session.version(),
            "Timeline edit is stale"
        );
        edit.draft.preview_from_baseline(|_| Ok(()))?;
        edit.last_command = None;
        edit.candidate = edit.original_candidate.clone();
        edit.identity.revision += 1;
        let identity = edit.identity;
        session.animation.playback.set_candidate(Some(identity));
        session.animation.playback.frames.source = Some(edit.source.clone());
        let projection = edit.original_projection.clone();
        let state = timeline.current_mut().unwrap();
        let same_rows = Arc::ptr_eq(&state.projection.rows, &projection.rows);
        state.projection = projection;
        if !same_rows {
            state.refresh_visible();
        }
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
        let allow_snap = matches!(command, TimelineCommand::MoveKeys { .. });
        let session = self.active_session_mut().unwrap();
        let snap = allow_snap
            && session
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
        ensure!(
            edit.function_key.is_none()
                && edit
                    .last_command
                    .as_ref()
                    .is_none_or(|first| first.same_target(&command)),
            "Gesture target changed"
        );
        // A pointer-up normally repeats the last absolute pose. The draft
        // already contains that exact command, including all vertex writes.
        // Keep the generation checks above, and never elide relative edits.
        let change = command.preview_change();
        if change == PreviewChange::AbsoluteWrite && edit.last_command.as_ref() == Some(&command) {
            return Ok(edit.identity);
        }
        let clip_id = edit.original_candidate.id.clone();
        edit.stage(&clip_id, &command, snap)?;
        let snapshot = edit.draft.read_snapshot()?;
        let candidate = snapshot
            .snapshot
            .document()
            .motion(&clip_id)
            .expect("Timeline clip")
            .clone();
        edit.last_command = Some(command);
        if candidate != edit.candidate {
            let incremental = change.incremental(
                &previous_projection,
                snapshot.snapshot.document(),
                &edit.candidate,
                &candidate,
            );
            let projection = Arc::new(match incremental {
                Some(projection) => projection,
                None => {
                    // A timeline command can change tracks and keys, never the
                    // names of the rig objects they target. Use the exact base
                    // for labels and the candidate for all motion data.
                    let names = session.document.committed_view().object_index();
                    TimelineProjection::from_motion(
                        snapshot.snapshot.document(),
                        &candidate,
                        &names,
                    )
                }
            });
            let same_rows = Arc::ptr_eq(&previous_projection.rows, &projection.rows);
            let added: Vec<_> = if same_rows || !change.may_insert() {
                vec![]
            } else {
                projection.keys_added_since(&edit.original_projection)
            };
            edit.candidate = candidate;
            edit.identity.revision += 1;
            session
                .animation
                .playback
                .set_candidate(Some(edit.identity));
            session.animation.playback.frames.source = Some(Arc::new(AnimationSource {
                physics_edit: None,
                snapshot: edit.source.snapshot.clone(),
                textures: edit.source.textures.clone(),
                candidate: Some(Arc::new(snapshot)),
            }));
            let state = session.animation.timeline.current_mut().unwrap();
            state.projection = projection;
            // Value changes do not change filtering, hierarchy or selection.
            if !same_rows {
                if added.is_empty()
                    || session
                        .animation
                        .playback
                        .selection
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
        if matches!(command, TimelineCommand::WriteSelection(_)) {
            // K is synchronous. Keep multi-row validation and the same hosted
            // draft, but do not project or schedule an intermediate pose.
            let session = self.active_session_mut().unwrap();
            let edit = session.animation.timeline.edit.as_mut().unwrap();
            let clip_id = edit.original_candidate.id.clone();
            let result = edit
                .stage(&clip_id, &command, false)
                .and_then(|_| session.publish_timeline_edit(true));
            if result.is_err() {
                session.cancel_timeline_edit();
            }
            return result;
        }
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
