use super::*;
use zipzi_contract::document::NumericBinding;
use zipzi_core::document::motion_interval_lock;
use zipzi_core::skeleton::{
    BoneChannel, BoundChannel, Channel, DeformKey, NumericCurve, SkeletalChannels, SkeletalMotion,
    SkeletalTimedKey,
};

pub(super) fn authored_channels<'a>(
    document: &DocumentBuilder,
    clip_id: &str,
    skeletal: &'a mut Option<SkeletalMotion>,
) -> &'a mut SkeletalChannels {
    let skeletal = skeletal.get_or_insert_with(|| {
        let binding_name = document.available_motion_binding(clip_id);
        SkeletalMotion {
            binding_name,
            channels: Arc::default(),
        }
    });
    Arc::make_mut(&mut skeletal.channels)
}

pub(super) fn set_scalar_intervals(
    document: &DocumentBuilder,
    clip: &mut MotionClipView,
    keys: &[MotionKeyRef],
    action: MotionIntervalAction,
) -> Result<(), Status> {
    let Some(motion) = &mut clip.skeletal else {
        return Err(error("MISSING_MOTION_TRACK", &keys[0].track_id));
    };
    let tracks = &mut Arc::make_mut(&mut motion.channels).scalars;
    for key in keys {
        let track = tracks
            .iter_mut()
            .find(|track| track.id == key.track_id)
            .ok_or_else(|| error("MISSING_MOTION_TRACK", &key.track_id))?;
        let index = track
            .keys()
            .position(|(id, _)| id == key.key_id)
            .ok_or_else(|| error("MISSING_MOTION_KEY", &key.key_id))?;
        let Some(segment) = track.curve.segments.get(index) else {
            continue;
        };
        let kind = scalar_interpolation(action);
        scalar_interval_edit(document.editor_state(), &clip.id, track, index, kind)?;
        if let MotionIntervalAction::EasingPreset { preset } = action {
            let start = track.keys().nth(index).unwrap().1;
            let [control1, control2] = preset
                .mapped_controls(start, segment.end.point())
                .ok_or_else(|| error("INVALID_MOTION_INTERVAL", &key.key_id))?;
            // Rig presets use Spine's ten parameter steps. Their explicit time
            // controls are independent of the native clip's time restriction.
            let curve = MotionCurve::UniformCubic { control1, control2 };
            if segment.curve != curve {
                Arc::make_mut(&mut track.curve.segments)[index].curve = curve;
            }
        } else if kind == Some(MotionInterpolation::Bezier) {
            if !segment.continuous() {
                let start = track.keys().nth(index).unwrap().1;
                let [mut control1, mut control2] = segment
                    .handles()
                    .unwrap_or_else(|| straight_controls(start, segment.end.point()));
                if clip.restricted_beziers {
                    (control1.time, control2.time) = thirds(start.time, segment.end.time);
                }
                Arc::make_mut(&mut track.curve.segments)[index].curve = MotionCurve::Bezier {
                    control1,
                    control2,
                    preset: None,
                };
            }
        } else {
            Arc::make_mut(&mut track.curve.segments)[index].curve =
                hold_or_linear(kind == Some(MotionInterpolation::Stepped));
        }
    }
    Ok(())
}

pub(super) fn set_channel_handle(
    document: &DocumentBuilder,
    clip_id: &str,
    track: &mut BoundChannel,
    end_key: &str,
    restricted: bool,
    handle: MotionBezierHandle,
    point: MotionPoint,
) -> Result<(), Status> {
    let index = track
        .keys()
        .position(|(id, _)| id == end_key)
        .ok_or_else(|| error("MISSING_MOTION_KEY", end_key))?
        .checked_sub(1)
        .ok_or_else(|| error("MISSING_MOTION_SEGMENT", end_key))?;
    let (_, start) = track.keys().nth(index).unwrap();
    let segment = &track.curve.segments[index];
    scalar_interval_edit(
        document.editor_state(),
        clip_id,
        track,
        index,
        Some(MotionInterpolation::Bezier),
    )?;
    if segment.continuous() {
        return set_native_handle(
            start.time,
            &mut Arc::make_mut(&mut track.curve.segments)[index],
            restricted,
            handle,
            point,
        );
    }
    let mut controls = segment
        .handles()
        .ok_or_else(|| error("NOT_MOTION_BEZIER", end_key))?;
    let control = match handle {
        MotionBezierHandle::Control1 => 0,
        MotionBezierHandle::Control2 => 1,
    };
    if point.time != controls[control].time && !bezier_time_editable(start.time, segment) {
        return Err(error("NON_MONOTONIC_SKELETAL_CURVE", &track.id));
    }
    let time_changed = point.time != controls[control].time;
    controls[control] = point;
    if time_changed
        && !motion_bezier_time_is_monotonic(
            start.time,
            controls[0].time,
            controls[1].time,
            segment.end.time,
        )
    {
        return Err(error(
            "INVALID_MOTION_BEZIER",
            "Handle times must define a monotone curve",
        ));
    }
    if Some(controls) != segment.handles() {
        let [control1, control2] = controls;
        let curve = MotionCurve::UniformCubic { control1, control2 };
        Arc::make_mut(&mut track.curve.segments)[index].curve = curve;
    }
    Ok(())
}

impl CurveWorkspace {
    pub(crate) fn write_draw_order(
        &mut self,
        document: &DocumentBuilder,
        member: &str,
        time: f32,
        value: Option<i32>,
    ) -> Result<(), Status> {
        use zipzi_core::skeleton::DrawOrderKey;
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let slot = document.slot(member).is_some();
            if !slot && (document.mesh(member).is_none() || document.slot_member(member).is_some())
            {
                return Err(error("INVALID_DRAW_ORDER", member));
            }
            document.authoring_unlocked(member)?;
            let track = &mut authored_channels(document, &clip.id, &mut clip.skeletal).draw_order;
            let fresh = || uuid::Uuid::new_v4().to_string();
            if track.id.is_empty() {
                track.id = fresh()
            }
            document.authoring_unlocked(&track.id)?;
            let i = track.keys.partition_point(|k| k.time < time);
            if track.keys.get(i + 1).is_some_and(|k| k.time == time) {
                return Err(collision(
                    &track.id,
                    &track.keys[i].id,
                    &track.keys[i + 1].id,
                ));
            }
            if track.keys.get(i).is_none_or(|k| k.time != time) {
                let prev = i.checked_sub(1).map(|p| &track.keys[p]);
                let key = DrawOrderKey {
                    id: fresh(),
                    time,
                    values: prev.map(|k| k.values.clone()).unwrap_or_default(),
                    mesh_values: prev.map(|k| k.mesh_values.clone()).unwrap_or_default(),
                };
                track.keys.insert(i, key);
            }
            let key = &mut track.keys[i];
            document.authoring_unlocked(&key.id)?;
            let members = if slot {
                &mut key.values
            } else {
                &mut key.mesh_values
            };
            if let Some(v) = value {
                members.insert(member.into(), v);
            } else if members.remove(member).is_none() {
                return Err(error("MISSING_DRAW_ORDER_MEMBER", member));
            }
            Ok(())
        })
    }
    pub(crate) fn write_slot_attachment(
        &mut self,
        document: &DocumentBuilder,
        slot: String,
        placeholder_id: Option<String>,
        time: f32,
        track_id: Option<String>,
        key_id: Option<String>,
    ) -> Result<(), Status> {
        use zipzi_core::skeleton::{AttachmentKey, AttachmentTrack};
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let owner = document
                .slot(&slot)
                .ok_or_else(|| error("MISSING_SLOT", &slot))?;
            if let Some(id) = &placeholder_id {
                if !owner.placeholders.iter().any(|p| p.id == *id) {
                    return Err(error("MISSING_SLOT_PLACEHOLDER", id));
                }
            }
            if document.editor_state().get(&slot).locked {
                return Err(error("OBJECT_LOCKED", &slot));
            }
            let tracks = &mut authored_channels(document, &clip.id, &mut clip.skeletal).attachments;
            let track = match tracks.iter().position(|t| t.slot == slot) {
                Some(index) => &mut tracks[index],
                None => tracks.push_mut(AttachmentTrack {
                    id: track_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                    slot,
                    keys: Vec::new(),
                }),
            };
            let i = track.keys.partition_point(|k| k.time < time);
            if track.keys.get(i + 1).is_some_and(|k| k.time == time) {
                return Err(collision(
                    &track.id,
                    &track.keys[i].id,
                    &track.keys[i + 1].id,
                ));
            }
            if let Some(key) = track.keys.get_mut(i).filter(|k| k.time == time) {
                key.placeholder_id = placeholder_id;
            } else {
                track.keys.insert(
                    i,
                    AttachmentKey {
                        id: key_id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
                        time,
                        placeholder_id,
                    },
                );
            }
            Ok(())
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_bone_key(
        &mut self,
        document: &DocumentBuilder,
        bone: &str,
        channel: BoneChannel,
        new_track: &str,
        new_key: &str,
        time: f32,
        value: Option<f32>,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            write_bone_key_in_clip(
                clip, document, bone, channel, new_track, new_key, time, value,
            )
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn write_bone_key_in_clip(
    clip: &mut MotionClipView,
    document: &DocumentBuilder,
    bone: &str,
    channel: BoneChannel,
    new_track: &str,
    new_key: &str,
    time: f32,
    value: Option<f32>,
) -> Result<(), Status> {
    time_in_clip(clip, time)?;
    if document.bone(bone).is_none() {
        return Err(error("MISSING_BONE", bone));
    }
    write_scalar_key(
        clip,
        document,
        bone,
        Channel::Bone(channel),
        channel.neutral(),
        new_track,
        new_key,
        time,
        value,
    )
}

impl CurveWorkspace {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_slot_color_key(
        &mut self,
        document: &DocumentBuilder,
        id: &str,
        channel: zipzi_core::skeleton::SlotColorChannel,
        new_track: &str,
        new_key: &str,
        time: f32,
        value: Option<f32>,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let slot = document.slot(id).ok_or_else(|| error("MISSING_SLOT", id))?;
            if document.editor_state().get(id).locked {
                return Err(error("OBJECT_LOCKED", id));
            }
            write_scalar_key(
                clip,
                document,
                id,
                channel.into_channel(),
                channel.setup_value(slot),
                new_track,
                new_key,
                time,
                value,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_constraint_key(
        &mut self,
        document: &DocumentBuilder,
        id: &str,
        channel: zipzi_core::skeleton::ConstraintChannel,
        new_track: &str,
        new_key: &str,
        time: f32,
        value: Option<f32>,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            let constraint = document
                .skeletal_constraint(id)
                .ok_or_else(|| error("MISSING_RIG_CONSTRAINT", id))?;
            let (_, default) = constraint
                .setup_channels()
                .into_iter()
                .find(|(c, _)| *c == channel)
                .ok_or_else(|| error("INVALID_CONSTRAINT_CHANNEL", id))?;
            if document.editor_state().get(id).locked {
                return Err(error("OBJECT_LOCKED", id));
            }
            write_scalar_key(
                clip,
                document,
                id,
                Channel::Constraint(channel),
                default,
                new_track,
                new_key,
                time,
                value,
            )
        })
    }

    pub(crate) fn insert_physics_reset(
        &mut self,
        document: &DocumentBuilder,
        id: &str,
        new_track: &str,
        new_key: &str,
        time: f32,
    ) -> Result<(), Status> {
        self.apply(document, |clip| {
            time_in_clip(clip, time)?;
            if !document
                .skeletal_constraint(id)
                .is_some_and(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_)))
            {
                return Err(error("INVALID_PHYSICS_CONSTRAINT", id));
            }
            if document.editor_state().get(id).locked {
                return Err(error("OBJECT_LOCKED", id));
            }
            let channels = authored_channels(document, &clip.id, &mut clip.skeletal);
            let track = channels.physics_resets.entry(id.into()).or_insert_with(|| {
                zipzi_core::skeleton::SkeletalKeyTrack {
                    id: new_track.into(),
                    keys: Default::default(),
                }
            });
            if document.editor_state().get(&track.id).locked {
                return Err(error("OBJECT_LOCKED", &track.id));
            }
            let i = track.keys.partition_point(|key| key.time < time);
            if track.keys.get(i).is_none_or(|k| k.time != time) {
                track.keys.insert(
                    i,
                    zipzi_core::skeleton::PhysicsResetKey {
                        id: new_key.into(),
                        time,
                    },
                );
            }
            Ok(())
        })
    }
}

#[allow(clippy::too_many_arguments)]
fn write_scalar_key(
    clip: &mut MotionClipView,
    document: &DocumentBuilder,
    owner: &str,
    target: Channel,
    neutral: f32,
    new_track: &str,
    new_key: &str,
    time: f32,
    value: Option<f32>,
) -> Result<(), Status> {
    let channels = authored_channels(document, &clip.id, &mut clip.skeletal);
    let Some(track) = channels
        .scalars
        .iter_mut()
        .find(|track| track.target == owner && track.channel == target)
    else {
        let value = value.unwrap_or(neutral);
        admission::scalar_value(target, new_key, value)?;
        channels.scalars.push(BoundChannel {
            before_first: zipzi_contract::function::BeforeFirst::Inactive,
            id: new_track.into(),
            initial_key_id: new_key.into(),
            target: owner.into(),
            channel: target,
            curve: NumericCurve {
                initial: MotionPoint { time, value },
                segments: Arc::default(),
            },
        });
        return Ok(());
    };
    let track_id = track.id.clone();
    let existing = {
        let mut matching = track.keys().filter(|(_, point)| point.time == time);
        let existing = matching.next().map(|(id, _)| id.to_owned());
        if let (Some(first), Some((other, _))) = (&existing, matching.next()) {
            return Err(collision(&track_id, first, other));
        }
        existing
    };
    let key_id = match existing {
        Some(id) => id,
        None => {
            insert_bone_key(
                track,
                new_key,
                time,
                neutral,
                value.is_none(),
                clip.fps,
                clip.restricted_beziers,
            )?;
            new_key.to_owned()
        }
    };
    if let Some(value) = value {
        move_track(
            document,
            &clip.id,
            channels,
            &track_id,
            &HashMap::from([(key_id.as_str(), MotionPoint { time, value })]),
        )?;
    }
    Ok(())
}

fn is_slot_color(channel: Channel) -> bool {
    matches!(
        channel,
        Channel::SlotRed
            | Channel::SlotGreen
            | Channel::SlotBlue
            | Channel::SlotAlpha
            | Channel::SlotDarkRed
            | Channel::SlotDarkGreen
            | Channel::SlotDarkBlue
    )
}

// Keep the original playback polyline up to the point where the color saturates.
fn color_boundary_crossing(
    sample: MotionPoint,
    neighbor: MotionPoint,
    limit: f32,
) -> Option<MotionPoint> {
    if !(sample.value.min(neighbor.value) < limit && limit < sample.value.max(neighbor.value)) {
        return None;
    }
    let fraction = (f64::from(limit) - f64::from(sample.value))
        / (f64::from(neighbor.value) - f64::from(sample.value));
    let time = (f64::from(sample.time)
        + fraction * (f64::from(neighbor.time) - f64::from(sample.time))) as f32;
    (sample.time.min(neighbor.time) < time && time < sample.time.max(neighbor.time))
        .then_some(MotionPoint { time, value: limit })
}

fn hold_or_linear(hold: bool) -> MotionCurve {
    if hold {
        MotionCurve::Stepped {}
    } else {
        MotionCurve::Linear {}
    }
}
fn channel_segment(id: String, p: MotionPoint, curve: MotionCurve) -> MotionSegment {
    MotionSegment::new(
        MotionKey {
            id,
            time: p.time,
            value: p.value,
        },
        curve,
    )
}
fn insert_bone_key(
    track: &mut BoundChannel,
    id: &str,
    time: f32,
    neutral: f32,
    sample_only: bool,
    fps: f32,
    restricted: bool,
) -> Result<(), Status> {
    if track.keys().any(|(existing, _)| existing == id) {
        return Err(error("DUPLICATE_ID", id));
    }
    let discrete = track.channel.is_discrete();
    let sampled = CompiledCurve::from_channel(track, fps).sample(time, restricted);
    let curve = &mut track.curve;
    let index = curve
        .segments
        .partition_point(|segment| segment.end.time < time);
    let start = index
        .checked_sub(1)
        .map_or(curve.initial, |i| curve.segments[i].end.point());
    let value = if discrete && time >= curve.initial.time {
        start.value
    } else {
        sampled.unwrap_or(neutral)
    };
    let sample = MotionPoint { time, value };
    let point = if sample_only && is_slot_color(track.channel) {
        MotionPoint {
            time,
            value: value.clamp(0., 1.),
        }
    } else {
        sample
    };
    if sample_only {
        admission::scalar_value(track.channel, id, point.value)?;
    }
    let segments = Arc::make_mut(&mut curve.segments);
    if time < curve.initial.time {
        // The original contribution jumps from neutral at its first key.
        let stepped = discrete || (sample_only && point.value != curve.initial.value);
        segments.insert(
            0,
            channel_segment(
                std::mem::replace(&mut track.initial_key_id, id.into()),
                std::mem::replace(&mut curve.initial, point),
                hold_or_linear(stepped),
            ),
        );
        return Ok(());
    }
    let mut incoming = channel_segment(id.into(), point, hold_or_linear(discrete));
    if let Some(outgoing) = segments.get_mut(index) {
        if discrete {
            outgoing.curve = MotionCurve::Stepped {};
        }
        // Ordinary motion intervals keep their interpolation and frame step
        // on both sides. Only sampled and Spine cubics need a point split.
        if !matches!(
            outgoing.curve,
            MotionCurve::Sampled { .. } | MotionCurve::UniformCubic { .. }
        ) {
            let (left, right) = split(start, outgoing, incoming.end, restricted)?;
            *outgoing = right;
            segments.insert(index, left);
            return Ok(());
        }
        let mut left: Vec<_> = outgoing.samples(start).collect();
        let mut previous = start.time;
        for p in &left {
            if p.time <= previous || p.time >= outgoing.end.time {
                return Err(error("NON_MONOTONIC_SKELETAL_CURVE", &track.id));
            }
            previous = p.time;
        }
        let stepped = outgoing.stepped();
        let mut right = left.split_off(left.partition_point(|p| p.time <= time));
        if left.last().is_some_and(|p| p.time == time) {
            left.pop();
        }
        if point.value != sample.value && !stepped {
            let a = left.last().copied().unwrap_or(start);
            let b = right.first().copied().unwrap_or(outgoing.end.point());
            if let Some(p) = color_boundary_crossing(sample, a, point.value) {
                left.push(p);
            }
            if let Some(p) = color_boundary_crossing(sample, b, point.value) {
                right.insert(0, p);
            }
        }
        incoming.frame_step = outgoing.frame_step;
        incoming.curve = MotionCurve::Sampled {
            interior: left,
            stepped,
        };
        outgoing.curve = MotionCurve::Sampled {
            interior: right,
            stepped,
        };
    }
    segments.insert(index, incoming);
    Ok(())
}

/// The workspace discards the candidate on any missing reference.
pub(super) fn delete_timed_keys(
    keys: &mut Vec<impl SkeletalTimedKey>,
    mut removed: HashSet<&str>,
) -> Result<bool, Status> {
    keys.retain(|key| !removed.remove(key.id()));
    if let Some(missing) = removed.into_iter().next() {
        return Err(error("MISSING_MOTION_KEY", missing));
    }
    Ok(keys.is_empty())
}

pub(super) fn delete_bone_keys(
    channels: &mut SkeletalChannels,
    track_id: &str,
    removed: &HashSet<&str>,
) -> Result<(), Status> {
    let index = channels
        .scalars
        .iter()
        .position(|track| track.id == track_id)
        .ok_or_else(|| error("MISSING_MOTION_TRACK", track_id))?;
    let track = &mut channels.scalars[index];
    let keys: Vec<_> = track.keys().collect();
    let existing: HashSet<_> = keys.iter().map(|(id, _)| *id).collect();
    if let Some(id) = removed.iter().find(|id| !existing.contains(**id)) {
        return Err(error("MISSING_MOTION_KEY", id));
    }
    let mut retained = keys
        .iter()
        .enumerate()
        .filter(|(_, (id, _))| !removed.contains(id));
    let Some((mut previous, (id, initial))) = retained.next() else {
        channels.scalars.remove(index);
        return Ok(());
    };
    let segments = retained
        .map(|(index, (id, end))| {
            let incoming = &track.curve.segments[index - 1];
            let segment = if index == previous + 1 {
                incoming.clone()
            } else {
                channel_segment(
                    (*id).into(),
                    *end,
                    hold_or_linear(track.curve.segments[previous].stepped()),
                )
            };
            previous = index;
            segment
        })
        .collect();
    let initial = *initial;
    track.initial_key_id = (*id).into();
    track.curve.initial = initial;
    track.curve.segments = Arc::new(segments);
    Ok(())
}

pub(super) fn move_track(
    document: &DocumentBuilder,
    clip_id: &str,
    channels: &mut SkeletalChannels,
    track_id: &str,
    edits: &HashMap<&str, MotionPoint>,
) -> Result<(), Status> {
    let state = document.editor_state();
    let mut matched = 0;
    let mut point_at = |id: &str, previous: MotionPoint, editable_value: bool| {
        let Some(edit) = edits.get(id) else {
            return Ok(previous);
        };
        matched += 1;
        if !edit.value.is_finite() {
            return Err(error("INVALID_MOTION_VALUE", id));
        }
        if !editable_value && edit.value != previous.value {
            return Err(error("SKELETAL_KEY_VALUE_READ_ONLY", id));
        }
        if *edit != previous {
            if let Some(locked) = [clip_id, track_id, id]
                .into_iter()
                .find(|id| state.get(id).locked)
            {
                return Err(error("OBJECT_LOCKED", locked));
            }
        }
        Ok(*edit)
    };
    if let Some(track) = channels
        .scalars
        .iter_mut()
        .find(|track| track.id == track_id)
    {
        if let Some(id) = zipzi_core::document::motion_target_lock(
            state,
            zipzi_core::document::MotionTrackView::Numeric(NumericBinding::Rig(track)),
        ) {
            return Err(error("OBJECT_LOCKED", id));
        }
        for (id, point) in edits {
            admission::scalar_value(track.channel, id, point.value)?;
        }
        let original = track.curve.clone();
        let mut start_id = track.initial_key_id.as_str();
        let editable_value = true;
        let mut start = original.initial;
        let mut new_start = point_at(start_id, start, editable_value)?;
        track.curve.initial = new_start;
        for (index, segment) in original.segments.iter().enumerate() {
            let end = segment.end.point();
            let end_id = segment.end.id.as_str();
            let new_end = point_at(end_id, end, editable_value)?;
            check_order(
                track_id,
                start_id,
                end_id,
                start.time,
                end.time,
                new_start.time,
                new_end.time,
            )?;
            // Older native tracks can contain linear IK switches. Repair the
            // adjacent intervals when an existing switch key is authored again.
            let repair_switch = matches!(track.channel, Channel::Constraint(c) if c.is_discrete())
                && (!segment.stepped() || segment.has_samples())
                && (edits.contains_key(start_id) || edits.contains_key(end_id));
            if new_start != start || new_end != end || repair_switch {
                if let Some(locked) =
                    motion_interval_lock(state, clip_id, track_id, start_id, end_id)
                {
                    return Err(error("OBJECT_LOCKED", locked));
                }
                let updated = &mut Arc::make_mut(&mut track.curve.segments)[index];
                updated.end.time = new_end.time;
                updated.end.value = new_end.value;
                if repair_switch {
                    updated.curve = MotionCurve::Stepped {};
                }
                let interval = IntervalEdit {
                    before: [start.time, end.time],
                    after: [new_start.time, new_end.time],
                };
                if start.value != new_start.value || end.value != new_end.value {
                    let width = f64::from(end.time) - f64::from(start.time);
                    let offset_start = f64::from(new_start.value) - f64::from(start.value);
                    let offset_end = f64::from(new_end.value) - f64::from(end.value);
                    let has_controls = updated.handles().is_some();
                    for point in updated.controls_or_samples_mut() {
                        let fraction = if width == 0. {
                            0.
                        } else {
                            let t = (f64::from(point.time) - f64::from(start.time)) / width;
                            // The affine transform applies to the whole cubic, including
                            // controls outside the key interval. Keep legacy sample edits clamped.
                            if has_controls {
                                t
                            } else {
                                t.clamp(0., 1.)
                            }
                        };
                        point.value = (f64::from(point.value)
                            + offset_start
                            + (offset_end - offset_start) * fraction)
                            as f32;
                        if !point.value.is_finite() {
                            return Err(error("INVALID_MOTION_VALUE", end_id));
                        }
                    }
                }
                if interval.before != interval.after {
                    interval.remap_samples(updated.controls_or_samples_mut(), end_id)?;
                }
                if let Channel::Constraint(channel) = track.channel {
                    if !updated.stepped()
                        && updated
                            .samples(new_start)
                            .any(|p| !channel.accepts_key_value(p.value))
                    {
                        return Err(error("INVALID_MOTION_VALUE", end_id));
                    }
                }
            }
            start_id = end_id;
            start = end;
            new_start = new_end;
        }
    } else {
        let mut time_at =
            |id: &str, previous: MotionPoint| point_at(id, previous, false).map(|point| point.time);
        move_timed_track(document, clip_id, channels, track_id, &mut time_at)?;
    }
    if matched != edits.len() {
        return Err(error("MISSING_MOTION_KEY", track_id));
    }
    Ok(())
}

fn move_timed_track(
    document: &DocumentBuilder,
    clip_id: &str,
    channels: &mut SkeletalChannels,
    track_id: &str,
    time_at: &mut impl FnMut(&str, MotionPoint) -> Result<f32, Status>,
) -> Result<(), Status> {
    if let Some(track) = channels
        .attachments
        .iter_mut()
        .find(|track| track.id == track_id)
    {
        move_timed_keys(&mut track.keys, track_id, time_at)?;
    } else if channels.draw_order.id == track_id && !track_id.is_empty() {
        move_timed_keys(&mut channels.draw_order.keys, track_id, time_at)?;
    } else if channels
        .sequences
        .values()
        .any(|track| track.id == track_id)
    {
        return Err(error("READ_ONLY_SEQUENCE", track_id));
    } else if let Some(track) = channels.warps.values_mut().find(|t| t.id == track_id) {
        move_timed_keys(&mut track.keys, track_id, time_at)?;
    } else if let Some(track) = channels
        .deforms
        .values_mut()
        .chain(channels.source_deforms.values_mut())
        .find(|track| track.id == track_id)
    {
        let before: Vec<_> = track.keys.iter().map(|key| key.time).collect();
        move_timed_keys(&mut track.keys, track_id, time_at)?;
        retime_deform_intervals(
            document.editor_state(),
            clip_id,
            track_id,
            &before,
            &mut track.keys,
        )?;
    } else if let Some(track) = channels
        .physics_resets
        .values_mut()
        .find(|track| track.id == track_id)
    {
        move_timed_keys(&mut track.keys, track_id, time_at)?;
    } else {
        return Err(error("MISSING_MOTION_TRACK", track_id));
    }
    Ok(())
}

fn move_timed_keys(
    keys: &mut [impl SkeletalTimedKey],
    track_id: &str,
    time_at: &mut impl FnMut(&str, MotionPoint) -> Result<f32, Status>,
) -> Result<(), Status> {
    let mut previous = None;
    for key in keys {
        let (id, time) = key.timing_mut();
        let before = *time;
        let after = time_at(
            id,
            MotionPoint {
                time: before,
                value: 0.,
            },
        )?;
        if let Some((previous_id, previous_time, previous_new)) = previous {
            check_order(
                track_id,
                previous_id,
                id,
                previous_time,
                before,
                previous_new,
                after,
            )?;
        }
        *time = after;
        previous = Some((id, before, after));
    }
    Ok(())
}

pub(super) fn scale_times(
    channels: &mut SkeletalChannels,
    scale: impl Fn(f32) -> f32,
) -> Result<(), Status> {
    let scaled = |time| {
        let result = scale(time);
        if result.is_finite() {
            Ok(result)
        } else {
            Err(error(
                "INVALID_MOTION_DURATION",
                "Skeletal track time exceeds the supported range",
            ))
        }
    };
    let scale_curve = |curve: &mut NumericCurve, track_id: &str, initial_id: &str| {
        let mut previous_id = initial_id;
        let mut previous_time = curve.initial.time;
        curve.initial.time = scaled(previous_time)?;
        let mut previous_scaled = curve.initial.time;
        for segment in Arc::make_mut(&mut curve.segments) {
            let end = segment.end.time;
            let new_end = scaled(end)?;
            check_order(
                track_id,
                previous_id,
                &segment.end.id,
                previous_time,
                end,
                previous_scaled,
                new_end,
            )?;
            segment.end.time = new_end;
            for point in segment.controls_or_samples_mut() {
                point.time = scaled(point.time)?;
            }
            previous_id = &segment.end.id;
            previous_time = end;
            previous_scaled = new_end;
        }
        Ok::<_, Status>(())
    };
    let mut scale_key = |_: &str, point: MotionPoint| scaled(point.time);
    for track in &mut channels.scalars {
        scale_curve(&mut track.curve, &track.id, &track.initial_key_id)?;
    }
    for track in &mut channels.attachments {
        move_timed_keys(&mut track.keys, &track.id, &mut scale_key)?;
    }
    let order = &mut channels.draw_order;
    move_timed_keys(&mut order.keys, &order.id, &mut scale_key)?;
    for track in channels.physics_resets.values_mut() {
        move_timed_keys(&mut track.keys, &track.id, &mut scale_key)?;
    }
    for track in channels.warps.values_mut() {
        move_timed_keys(&mut track.keys, &track.id, &mut scale_key)?;
    }
    for track in channels
        .deforms
        .values_mut()
        .chain(channels.source_deforms.values_mut())
    {
        move_timed_keys(&mut track.keys, &track.id, &mut scale_key)?;
        for key in &mut track.keys {
            if let Some(curve) = &mut key.interpolation {
                scale_curve(curve, &track.id, &key.id)?;
            }
        }
    }
    Ok(())
}

struct IntervalEdit {
    before: [f32; 2],
    after: [f32; 2],
}

impl IntervalEdit {
    fn map(&self, time: f32) -> f32 {
        let [a, b] = self.before.map(f64::from);
        let [c, d] = self.after.map(f64::from);
        let offset = f64::from(time) - a;
        (c + if a == b {
            offset
        } else {
            offset * (d - c) / (b - a)
        }) as f32
    }

    fn remap_samples<'a>(
        &self,
        points: impl Iterator<Item = &'a mut MotionPoint>,
        key: &str,
    ) -> Result<(), Status> {
        let mut points = points.peekable();
        if self.before[0] == self.before[1]
            && self.after[0] != self.after[1]
            && points.peek().is_some()
        {
            return Err(error("SKELETAL_ZERO_WIDTH_INTERVAL", key));
        }
        for point in points {
            point.time = self.map(point.time);
            if !point.time.is_finite() {
                return Err(error("INVALID_SKELETAL_KEY_TIME", key));
            }
        }
        Ok(())
    }
}

fn retime_deform_intervals(
    state: &zipzi_core::document::EditorState,
    clip_id: &str,
    track_id: &str,
    times: &[f32],
    keys: &mut [DeformKey],
) -> Result<(), Status> {
    for (index, pair) in times.windows(2).enumerate() {
        let (left, right) = keys.split_at_mut(index + 1);
        let start = &mut left[index];
        let end = &right[0];
        let interval = IntervalEdit {
            before: [pair[0], pair[1]],
            after: [start.time, end.time],
        };
        if interval.before == interval.after {
            continue;
        }
        if let Some(locked) = motion_interval_lock(state, clip_id, track_id, &start.id, &end.id) {
            return Err(error("OBJECT_LOCKED", locked));
        }
        if let Some(curve) = &mut start.interpolation {
            if pair[0] == pair[1] && start.time != end.time {
                return Err(error("SKELETAL_ZERO_WIDTH_INTERVAL", &end.id));
            }
            curve.initial.time = start.time;
            let segments = Arc::make_mut(&mut curve.segments);
            for segment in segments.iter_mut() {
                segment.end.time = interval.map(segment.end.time);
                interval.remap_samples(segment.controls_or_samples_mut(), &end.id)?;
            }
            if let Some(last) = segments.last_mut() {
                last.end.time = end.time;
            }
        }
    }
    Ok(())
}

fn check_order(
    track: &str,
    start_id: &str,
    end_id: &str,
    start: f32,
    end: f32,
    new_start: f32,
    new_end: f32,
) -> Result<(), Status> {
    if new_start > new_end || (new_start == new_end && start != end) {
        return Err(collision(track, start_id, end_id));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use zipzi_animation::skeletal::sample_scalar_curve;

    #[test]
    fn inserting_a_bone_key_retains_migrated_interpolation_and_clock() {
        for curve in [
            MotionCurve::AutoSmooth {},
            MotionCurve::InverseStepped {},
            MotionCurve::Linear {},
        ] {
            let mut interval = channel_segment(
                "end".into(),
                MotionPoint {
                    time: 1.,
                    value: 10.,
                },
                curve.clone(),
            );
            interval.frame_step = MotionFrameStep::EveryFrames { frames: 2 };
            let mut track = BoundChannel {
                before_first: zipzi_contract::function::BeforeFirst::Inactive,
                id: "angle".into(),
                initial_key_id: "start".into(),
                target: "pivot".into(),
                channel: Channel::Bone(BoneChannel::Rotation),
                curve: NumericCurve {
                    initial: MotionPoint {
                        time: 0.,
                        value: 0.,
                    },
                    segments: Arc::new(vec![interval]),
                },
            };
            insert_bone_key(&mut track, "inside", 0.1, 0., true, 30., false).unwrap();
            assert_eq!(track.curve.segments.len(), 2);
            for s in track.curve.segments.iter() {
                assert_eq!(s.curve, curve);
                assert_eq!(s.frame_step, MotionFrameStep::EveryFrames { frames: 2 });
            }
            if matches!(curve, MotionCurve::Linear {}) {
                assert!((track.curve.segments[0].end.value - 10. * 2. / 30.).abs() < 1e-5);
            }
        }
    }

    #[test]
    fn sampling_a_new_key_splits_an_imported_interval_without_changing_its_shape() {
        let track = BoundChannel {
            before_first: zipzi_contract::function::BeforeFirst::Inactive,
            id: "track".into(),
            initial_key_id: "start".into(),
            target: "forearm".into(),
            channel: Channel::Bone(BoneChannel::Rotation),
            curve: NumericCurve {
                initial: MotionPoint {
                    time: 0.,
                    value: 0.,
                },
                segments: Arc::new(vec![zipzi_core::skeleton::LegacyInterval {
                    key_id: "end".into(),
                    end: MotionPoint {
                        time: 1.,
                        value: 10.,
                    },
                    stepped: false,
                    continuous: false,
                    spine_bezier: None,
                    interior: vec![
                        MotionPoint {
                            time: 0.25,
                            value: 1.,
                        },
                        MotionPoint {
                            time: 0.75,
                            value: 9.,
                        },
                    ],
                }
                .try_into()
                .unwrap()]),
            },
        };
        let mut with_controls = track.clone();
        let segment = &mut Arc::make_mut(&mut with_controls.curve.segments)[0];
        segment.curve = MotionCurve::UniformCubic {
            control1: segment.interior()[0],
            control2: segment.interior()[1],
        };
        for mut track in [track, with_controls] {
            let original = track.curve.clone();
            insert_bone_key(&mut track, "inside", 0.5, 0., true, 30., false).unwrap();
            assert_eq!(
                track.keys().map(|(id, _)| id).collect::<Vec<_>>(),
                ["start", "inside", "end"]
            );
            for time in [0., 0.125, 0.25, 0.4, 0.5, 0.6, 0.875, 1.] {
                assert!(
                    (sample_scalar_curve(&original, time, 0.)
                        - sample_scalar_curve(&track.curve, time, 0.))
                    .abs()
                        < 1e-6
                );
            }
            assert!(track
                .curve
                .segments
                .iter()
                .all(|segment| segment.handles().is_none()));
        }
    }
}
