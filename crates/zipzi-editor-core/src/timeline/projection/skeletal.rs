use super::*;
use zipzi_contract::document::NumericBinding;
use zipzi_core::function::PropertyKey as StateProperty;
use zipzi_core::skeleton::{BoneChannel, BoundChannel, DeformKey, SkeletalKeyTrack};

fn scalar_track_data(
    curve: NumericCurve,
    channel: Channel,
    before_first: zipzi_contract::function::BeforeFirst,
) -> TimelineTrackData {
    let handle_range = if matches!(channel, Channel::Bone(_)) {
        curve
            .segments
            .iter()
            .flat_map(|segment| segment.handles().into_iter().flatten())
            .map(|point| (point.value, point.value))
            .reduce(|(min, max), (next_min, next_max)| (min.min(next_min), max.max(next_max)))
    } else {
        None
    };
    TimelineTrackData::Skeletal {
        curve,
        before_first,
        handle_range,
    }
}

impl TimelineKey {
    fn set_scalar_segment(
        &mut self,
        channel: Channel,
        segment: &zipzi_contract::document::MotionSegment,
    ) {
        let start = zipzi_core::document::MotionPoint {
            time: self.time as f32,
            value: self.value,
        };
        self.interval_capabilities = MotionIntervalCapabilities::scalar(channel, start, segment);
        let bezier = matches!(channel, Channel::Bone(_)) && segment.handles().is_some();
        self.outgoing_sampled = !segment.stepped() && !bezier && segment.has_samples();
        self.outgoing = if bezier {
            Some(MotionInterpolation::Bezier)
        } else if self.outgoing_sampled {
            None
        } else if segment.stepped() {
            Some(MotionInterpolation::Stepped)
        } else {
            Some(MotionInterpolation::Linear)
        };
    }
}

fn scalar_curve_range(curve: &NumericCurve, neutral: f32) -> (f32, f32) {
    let mut range = (
        neutral.min(curve.initial.value),
        neutral.max(curve.initial.value),
    );
    let mut start = curve.initial;
    for segment in curve.segments.iter() {
        for point in segment
            .samples(start)
            .chain(std::iter::once(segment.end.point()))
        {
            range = (range.0.min(point.value), range.1.max(point.value));
        }
        start = segment.end.point();
    }
    range
}

impl TimelineProjection {
    // A key insertion can change adjacency locks, handles and the curve range.
    // Regenerate these from the same builder as a fresh projection.
    pub(super) fn replace_bone_keys(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        track: &BoundChannel,
    ) -> Option<()> {
        let Channel::Bone(kind) = track.channel else {
            return None;
        };
        let index = self.channel_index(&self.tracks.get(&track.id)?.channel)?;
        let mut channel = self.channels[index].clone();
        channel.curve_range = Some(scalar_curve_range(&track.curve, kind.neutral()));
        self.project_skeletal_keys(
            model,
            &channel,
            &track.id,
            true,
            Some((track.curve.clone(), track.before_first)),
            track.keys().map(|(id, p)| (id, p.time, p.value)),
        );
        Arc::make_mut(&mut self.channels).update(index, |slot| *slot = channel);
        Some(())
    }

    pub(super) fn replace_mesh_keys(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        track: &SkeletalKeyTrack<DeformKey>,
    ) -> Option<()> {
        let channel = self.channel(&self.tracks.get(&track.id)?.channel)?.clone();
        if track.keys.is_empty()
            || !matches!(
                channel.id,
                TimelineChannelId::Property(StateProperty::MeshGeometry { .. })
            )
        {
            return None;
        }
        self.project_skeletal_keys(
            model,
            &channel,
            &track.id,
            true,
            None,
            track.keys.iter().map(|key| (key.id.as_str(), key.time, 0.)),
        );
        Some(())
    }

    pub(super) fn update_skeletal_values(
        &mut self,
        previous: &MotionClipView,
        next: &MotionClipView,
    ) -> Option<()> {
        let (old_c, new_c) = match (&previous.skeletal, &next.skeletal) {
            (None, None) => return Some(()),
            (Some(old), Some(new)) if Arc::ptr_eq(&old.channels, &new.channels) => return Some(()),
            (Some(old), Some(new)) => (&old.channels, &new.channels),
            _ => return None,
        };
        if old_c.scalars.len() != new_c.scalars.len()
            || old_c.attachments != new_c.attachments
            || old_c.physics_resets != new_c.physics_resets
            || old_c.draw_order != new_c.draw_order
            || old_c.sequences != new_c.sequences
            || old_c.warps != new_c.warps
            || old_c.deforms.len() != new_c.deforms.len()
            || old_c.deforms.iter().any(|(mesh, before)| {
                new_c.deforms.get(mesh).is_none_or(|after| {
                    before.id != after.id
                        || before.keys.len() != after.keys.len()
                        || !before
                            .keys
                            .iter()
                            .zip(&after.keys)
                            .all(|(a, b)| a.id == b.id && a.time == b.time)
                })
            })
            || old_c.source_deforms != new_c.source_deforms
        {
            return None;
        }
        for (before, track) in old_c.scalars.iter().zip(&new_c.scalars) {
            if before.id != track.id
                || before.target != track.target
                || before.channel != track.channel
            {
                return None;
            }
            if before.initial_key_id == track.initial_key_id
                && before.curve.initial == track.curve.initial
                && Arc::ptr_eq(&before.curve.segments, &track.curve.segments)
            {
                continue;
            }

            let existing = self.tracks.get(&track.id)?;
            if !existing.has_key_layout(track.keys().map(|(id, point)| (id, point.time))) {
                return None;
            }
            let mut changed = (**existing).clone();
            for ((_, point), key) in track.keys().zip(&mut changed.keys) {
                key.value = point.value;
            }
            for (index, segment) in track.curve.segments.iter().enumerate() {
                let key = &mut changed.keys[index];
                key.set_scalar_segment(track.channel, segment);
            }
            changed.data =
                scalar_track_data(track.curve.clone(), track.channel, track.before_first);
            let index = self.channel_index(&existing.channel)?;
            let neutral = match track.channel {
                Channel::Bone(c) => c.neutral(),
                _ => self.channels[index].default_value,
            };
            let range = Some(scalar_curve_range(&track.curve, neutral));
            if self.channels[index].curve_range != range {
                Arc::make_mut(&mut self.channels)
                    .update(index, |channel| channel.curve_range = range);
            }
            self.tracks.insert(track.id.clone(), Arc::new(changed));
        }
        Some(())
    }

    pub(super) fn append_mesh_deforms(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        clip: &MotionClipView,
        properties: &[zipzi_core::state::PropertyDescriptor],
        deforms: &HashMap<&str, &SkeletalKeyTrack<DeformKey>>,
    ) {
        for descriptor in properties {
            if let StateProperty::WarpPoints { deformer } = &descriptor.key {
                let t = model.transform(deformer).unwrap();
                let track = clip
                    .skeletal
                    .as_ref()
                    .and_then(|s| s.channels.warps.get(deformer));
                let channel = TimelineChannel {
                    id: descriptor.key.clone().into(),
                    name: format!("{} · Control points", t.name),
                    runtime_id: t.runtime_id.clone(),
                    range: None,
                    curve_range: None,
                    default_value: 0.,
                    tracks: track.into_iter().map(|t| t.id.clone()).collect(),
                    editable: self.editable
                        && descriptor.unavailable != Some("OBJECT_LOCKED")
                        && track.is_none_or(|t| !model.editor_state().get(&t.id).locked),
                    diagnostics: vec![],
                };
                if let Some(track) = track {
                    self.append_projected_skeletal_track(
                        model,
                        channel,
                        &track.id,
                        true,
                        None,
                        track.keys.iter().map(|k| (k.id.as_str(), k.time, 0.)),
                    );
                } else {
                    self.push_channel(channel);
                }
                continue;
            }
            let StateProperty::MeshGeometry { mesh: id } = &descriptor.key else {
                continue;
            };
            if descriptor.unavailable == Some("EMPTY_MESH") {
                continue;
            }
            let mesh = model.mesh(id).unwrap();
            let track = deforms.get(mesh.id.as_str()).copied();
            let channel = TimelineChannel {
                id: TimelineChannelId::Property(StateProperty::MeshGeometry {
                    mesh: mesh.id.clone(),
                }),
                name: mesh.name.clone(),
                runtime_id: mesh.runtime_id.clone(),
                range: None,
                curve_range: None,
                default_value: 0.,
                tracks: track.into_iter().map(|track| track.id.clone()).collect(),
                editable: self.editable
                    && descriptor.unavailable != Some("OBJECT_LOCKED")
                    && !model.editor_state().get(&clip.id).locked
                    && track.is_none_or(|track| !model.editor_state().get(&track.id).locked),
                diagnostics: vec![],
            };
            if let Some(track) = track {
                self.append_projected_skeletal_track(
                    model,
                    channel,
                    &track.id,
                    true,
                    None,
                    track.keys.iter().map(|key| (key.id.as_str(), key.time, 0.)),
                );
            } else {
                self.push_channel(channel);
            }
        }
    }

    pub(super) fn append_skeletal_tracks(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        properties: &[zipzi_core::state::PropertyDescriptor],
        bones: &HashMap<(&str, BoneChannel), &BoundChannel>,
        rows: Vec<MotionTrackView<'_>>,
    ) {
        let rig = model.rig().expect("validated skeletal motion");
        for descriptor in properties {
            let zipzi_core::function::PropertyKey::Bone {
                bone: bone_id,
                channel,
            } = &descriptor.key
            else {
                continue;
            };
            let channel = *channel;
            let bone = model.bone(bone_id).unwrap();
            let track = bones.get(&(bone.id.as_str(), channel)).copied();
            let id = TimelineChannelId::from(descriptor.key.clone());
            let channel = TimelineChannel {
                id: id.clone(),
                name: format!(
                    "{} · {}",
                    bone.name,
                    skeletal_channel_label(Channel::Bone(channel))
                ),
                runtime_id: String::new(),
                range: None,
                curve_range: track.map(|track| scalar_curve_range(&track.curve, channel.neutral())),
                default_value: channel.value(bone.setup),
                tracks: track.into_iter().map(|track| track.id.clone()).collect(),
                editable: self.editable
                    && descriptor.unavailable != Some("OBJECT_LOCKED")
                    && track.is_none_or(|track| !model.editor_state().get(&track.id).locked),
                diagnostics: vec![],
            };
            if let Some(track) = track {
                self.append_projected_skeletal_track(
                    model,
                    channel,
                    &track.id,
                    true,
                    Some((track.curve.clone(), track.before_first)),
                    track
                        .keys()
                        .map(|(id, point)| (id, point.time, point.value)),
                );
            } else {
                self.push_channel(channel);
            }
        }
        let mut authored = std::collections::HashSet::new();
        let mut constraint_tracks = HashMap::new();
        let mut color_tracks = HashMap::new();
        let mut resets = HashMap::new();
        for &track in &rows {
            match track {
                MotionTrackView::Numeric(NumericBinding::Rig(s)) => {
                    if let Channel::Constraint(c) = s.channel {
                        constraint_tracks.insert((s.target.as_str(), c), s);
                    } else if let Some(c) =
                        zipzi_core::skeleton::SlotColorChannel::from_channel(s.channel)
                    {
                        color_tracks.insert((s.target.as_str(), c), s);
                    }
                }
                MotionTrackView::PhysicsReset(id, t) => {
                    resets.insert(id, t);
                }
                _ => {}
            }
        }
        for descriptor in properties {
            let zipzi_core::function::PropertyKey::SlotColor {
                slot,
                channel: component,
            } = &descriptor.key
            else {
                continue;
            };
            let slot = model.slot(slot).unwrap();
            let component = *component;
            let editable = self.editable && descriptor.unavailable != Some("OBJECT_LOCKED");
            let t = color_tracks.get(&(slot.id.as_str(), component)).copied();
            let default_value = descriptor.neutral.expect("slot color neutral");
            let channel = TimelineChannel {
                id: TimelineChannelId::Property(StateProperty::SlotColor {
                    slot: slot.id.clone(),
                    channel: component,
                }),
                name: format!(
                    "{} · {}",
                    slot.name,
                    skeletal_channel_label(component.into_channel())
                ),
                runtime_id: String::new(),
                range: Some((0., 1.)),
                curve_range: t.map(|t| scalar_curve_range(&t.curve, default_value)),
                default_value,
                tracks: t.into_iter().map(|t| t.id.clone()).collect(),
                editable: editable && t.is_none_or(|t| !model.editor_state().get(&t.id).locked),
                diagnostics: vec![],
            };
            if let Some(t) = t {
                authored.insert(t.id.as_str());
                self.append_projected_skeletal_track(
                    model,
                    channel,
                    &t.id,
                    true,
                    Some((t.curve.clone(), t.before_first)),
                    t.keys().map(|(id, p)| (id, p.time, p.value)),
                );
            } else {
                self.push_channel(channel)
            }
        }
        let mut fields = HashMap::new();
        for descriptor in properties {
            if let StateProperty::Constraint {
                constraint,
                channel,
            } = &descriptor.key
            {
                fields
                    .entry(constraint.as_str())
                    .or_insert_with(Vec::new)
                    .push((*channel, descriptor));
            }
        }
        for c in &rig.constraints {
            let editable = self.editable
                && !model.editor_state().get(&self.clip_id).locked
                && !model.editor_state().get(&c.id).locked;
            for (component, descriptor) in fields.remove(c.id.as_str()).unwrap_or_default() {
                let default_value = descriptor.neutral.expect("constraint setup value");
                let editable = self.editable && descriptor.unavailable != Some("OBJECT_LOCKED");
                let t = constraint_tracks.get(&(c.id.as_str(), component)).copied();
                let channel = TimelineChannel {
                    id: descriptor.key.clone().into(),
                    name: format!("{} · {component:?}", c.name),
                    runtime_id: String::new(),
                    range: None,
                    curve_range: t.map(|t| scalar_curve_range(&t.curve, default_value)),
                    default_value,
                    tracks: t.into_iter().map(|t| t.id.clone()).collect(),
                    editable: editable && t.is_none_or(|t| !model.editor_state().get(&t.id).locked),
                    diagnostics: vec![],
                };
                if let Some(t) = t {
                    authored.insert(t.id.as_str());
                    self.append_projected_skeletal_track(
                        model,
                        channel,
                        &t.id,
                        true,
                        Some((t.curve.clone(), t.before_first)),
                        t.keys().map(|(id, p)| (id, p.time, p.value)),
                    );
                } else {
                    self.push_channel(channel);
                }
            }
            if matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_)) {
                let t = resets.get(c.id.as_str()).copied();
                let id = TimelineChannelId::PhysicsReset(c.id.clone());
                let channel = TimelineChannel {
                    id: id.clone(),
                    name: format!("{} · Physics reset", c.name),
                    runtime_id: String::new(),
                    range: None,
                    curve_range: None,
                    default_value: 0.,
                    tracks: t.into_iter().map(|t| t.id.clone()).collect(),
                    editable: editable && t.is_none_or(|t| !model.editor_state().get(&t.id).locked),
                    diagnostics: vec![],
                };
                if let Some(t) = t {
                    authored.insert(t.id.as_str());
                    self.append_projected_skeletal_track(
                        model,
                        channel,
                        &t.id,
                        false,
                        None,
                        t.keys.iter().map(|k| (k.id.as_str(), k.time, 0.)),
                    );
                } else {
                    self.push_channel(channel);
                }
            }
        }
        for track in rows {
            if authored.contains(track.id()) {
                continue;
            }
            let mut keys = track.keys().peekable();
            if keys.peek().is_none() {
                continue;
            }
            let name = match track {
                MotionTrackView::Numeric(NumericBinding::Rig(scalar)) => {
                    let owner = match scalar.channel {
                        Channel::Bone(_) => continue,
                        Channel::Constraint(_) => rig
                            .constraints
                            .iter()
                            .find(|c| c.id == scalar.target)
                            .map(|c| &c.name),
                        _ => rig
                            .slots
                            .iter()
                            .find(|s| s.id == scalar.target)
                            .map(|s| &s.name),
                    }
                    .unwrap_or(&scalar.target);
                    format!("{owner} · {}", skeletal_channel_label(scalar.channel))
                }
                MotionTrackView::Attachment(attachment) => {
                    let name = rig
                        .slots
                        .iter()
                        .find(|s| s.id == attachment.slot)
                        .map_or(attachment.slot.as_str(), |s| &s.name);
                    format!("{name} · Attachment")
                }
                MotionTrackView::DrawOrder(_) => "Draw order".into(),
                MotionTrackView::PhysicsReset(id, _) => {
                    let name = rig
                        .constraints
                        .iter()
                        .find(|c| c.id == id)
                        .map_or(id, |c| &c.name);
                    format!("{name} · Physics reset")
                }
                MotionTrackView::Sequence(id, _) | MotionTrackView::SourceDeform(id, _) => {
                    let name = rig.slot_member(id).map_or(id, |(_, member)| member.name());
                    let channel = if matches!(track, MotionTrackView::Sequence(..)) {
                        "Sequence"
                    } else {
                        "Deform"
                    };
                    format!("{name} · {channel}")
                }
                // Mesh deforms have their own rows, including empty authorable channels.
                MotionTrackView::Warp(..)
                | MotionTrackView::MeshDeform(..)
                | MotionTrackView::Numeric(NumericBinding::Motion(_)) => {
                    continue;
                }
            };
            let owner = match track {
                MotionTrackView::Numeric(NumericBinding::Rig(s)) => Some(crate::ObjectRef::new(
                    if matches!(s.channel, Channel::Constraint(_)) {
                        crate::ObjectKind::RigConstraint
                    } else {
                        crate::ObjectKind::Slot
                    },
                    &s.target,
                )),
                MotionTrackView::Attachment(a) => {
                    Some(crate::ObjectRef::new(crate::ObjectKind::Slot, &a.slot))
                }
                MotionTrackView::Sequence(id, _) | MotionTrackView::SourceDeform(id, _) => {
                    rig.slot_member(id).map(|(_, member)| {
                        crate::ObjectRef::new(
                            match member {
                                zipzi_core::skeleton::SlotMember::Mesh { .. } => {
                                    crate::ObjectKind::Mesh
                                }
                                zipzi_core::skeleton::SlotMember::Control { .. } => {
                                    crate::ObjectKind::ControlShape
                                }
                            },
                            id,
                        )
                    })
                }
                MotionTrackView::PhysicsReset(id, _) => {
                    Some(crate::ObjectRef::new(crate::ObjectKind::RigConstraint, id))
                }
                _ => None,
            };
            self.append_skeletal_track(
                model,
                owner,
                track.id(),
                name,
                track.protects_adjacent_intervals(),
                keys.map(|key| (key.id, key.time, key.value.unwrap_or_default())),
            );
        }
    }

    pub(super) fn append_skeletal_track<'a>(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        owner: Option<crate::ObjectRef>,
        id: &str,
        name: String,
        protect_adjacent_intervals: bool,
        points: impl Iterator<Item = (&'a str, f32, f32)>,
    ) {
        self.append_projected_skeletal_track(
            model,
            TimelineChannel {
                id: owner.map_or_else(
                    || TimelineChannelId::Skeletal(id.into()),
                    |owner| TimelineChannelId::ObjectTrack {
                        owner,
                        track_id: id.into(),
                    },
                ),
                name,
                runtime_id: String::new(),
                range: None,
                curve_range: None,
                default_value: 0.,
                tracks: vec![id.into()],
                editable: false,
                diagnostics: vec![],
            },
            id,
            protect_adjacent_intervals,
            None,
            points,
        );
    }

    fn append_projected_skeletal_track<'a>(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        channel: TimelineChannel,
        id: &str,
        protect_adjacent_intervals: bool,
        bone_curve: Option<(NumericCurve, zipzi_contract::function::BeforeFirst)>,
        points: impl Iterator<Item = (&'a str, f32, f32)>,
    ) {
        self.project_skeletal_keys(
            model,
            &channel,
            id,
            protect_adjacent_intervals,
            bone_curve,
            points,
        );
        self.push_channel(channel);
    }

    fn project_skeletal_keys<'a>(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        channel: &TimelineChannel,
        id: &str,
        protect_adjacent_intervals: bool,
        bone_curve: Option<(NumericCurve, zipzi_contract::function::BeforeFirst)>,
        points: impl Iterator<Item = (&'a str, f32, f32)>,
    ) {
        let track_unlocked = self.editable
            && ![self.clip_id.as_str(), id]
                .into_iter()
                .any(|id| model.editor_state().get(id).locked);
        let mut keys: Vec<_> = points
            .map(|(id_in_track, time, value)| {
                let mut key = TimelineKey::new(
                    TimelineKeyRef {
                        clip_id: self.clip_id.clone(),
                        track_id: id.into(),
                        key_id: id_in_track.into(),
                    },
                    time,
                    value,
                );
                key.locked = model.editor_state().get(id_in_track).locked;
                key.time_editable = track_unlocked && !key.locked;
                key
            })
            .collect();
        let data = if let Some((curve, before_first)) = bone_curve {
            let scalar = match channel.id {
                TimelineChannelId::Property(StateProperty::Bone { channel, .. }) => {
                    Channel::Bone(channel)
                }
                TimelineChannelId::Property(StateProperty::SlotColor { channel, .. }) => {
                    channel.into_channel()
                }
                TimelineChannelId::Property(StateProperty::Constraint { channel, .. }) => {
                    Channel::Constraint(channel)
                }
                _ => unreachable!("scalar curve on a non-scalar row"),
            };
            for (index, segment) in curve.segments.iter().enumerate() {
                let [key, end] = &mut keys[index..index + 2] else {
                    unreachable!()
                };
                key.outgoing_locked = !key.time_editable || !end.time_editable;
                key.set_scalar_segment(scalar, segment);
            }
            scalar_track_data(curve, scalar, before_first)
        } else if let TimelineChannelId::ObjectTrack { owner, .. } = &channel.id
            && model
                .motion(&self.clip_id)
                .and_then(|m| m.skeletal.as_ref())
                .and_then(|s| s.channels.sequences.get(&owner.id))
                .is_some_and(|t| t.id == id)
        {
            TimelineTrackData::Sequence
        } else {
            TimelineTrackData::Timed
        };
        if protect_adjacent_intervals && track_unlocked {
            let mut previous_locked = false;
            let mut iter = keys.iter_mut().peekable();
            while let Some(key) = iter.next() {
                let locked = !key.time_editable;
                key.time_editable &=
                    !previous_locked && iter.peek().is_none_or(|next| next.time_editable);
                previous_locked = locked;
            }
        }
        self.display_end = self.display_end.max(keys.last().map_or(0., |key| key.time));
        let channel_id = channel.id.clone();
        let editable =
            channel.editable || (track_unlocked && matches!(data, TimelineTrackData::Sequence));
        self.tracks.insert(
            id.into(),
            Arc::new(TimelineTrack {
                id: id.into(),
                channel: channel_id.clone(),
                key_indices: TimelineTrack::index_keys(&keys),
                keys,
                editable,
                data,
            }),
        );
    }
}

pub(in crate::timeline) fn skeletal_channel_label(
    channel: zipzi_core::skeleton::Channel,
) -> String {
    use zipzi_core::skeleton::{BoneChannel as Bone, Channel};
    match channel {
        Channel::Bone(Bone::X) => "Position X".into(),
        Channel::Bone(Bone::Y) => "Position Y".into(),
        Channel::Bone(Bone::Rotation) => "Rotation".into(),
        Channel::Bone(Bone::ScaleX) => "Scale X".into(),
        Channel::Bone(Bone::ScaleY) => "Scale Y".into(),
        Channel::Bone(Bone::ShearX) => "Shear X".into(),
        Channel::Bone(Bone::ShearY) => "Shear Y".into(),
        Channel::Constraint(channel) => format!("{channel:?}"),
        Channel::SlotRed => "Red".into(),
        Channel::SlotGreen => "Green".into(),
        Channel::SlotBlue => "Blue".into(),
        Channel::SlotAlpha => "Opacity".into(),
        Channel::SlotDarkRed => "Dark Red".into(),
        Channel::SlotDarkGreen => "Dark Green".into(),
        Channel::SlotDarkBlue => "Dark Blue".into(),
    }
}
