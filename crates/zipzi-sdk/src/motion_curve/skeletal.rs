use super::*;
use zipzi_core::document::motion_interval_lock;
use zipzi_core::skeleton::{
    BoneChannel, Channel, DeformKey, ScalarCurve, ScalarSegment, ScalarTrack, SkeletalChannels,
    SkeletalMotion, SkeletalTimedKey,
};

pub(super) fn authored_channels<'a>(
    document: &DocumentBuilder,
    clip_id: &str,
    skeletal: &'a mut Option<SkeletalMotion>,
) -> &'a mut SkeletalChannels {
    let skeletal = skeletal.get_or_insert_with(|| {
        let available = |name: &str| {
            !document.motion_order().iter().any(|id| {
                document
                    .motion(id)
                    .and_then(|clip| clip.skeletal.as_ref())
                    .is_some_and(|skeletal| skeletal.binding_name == name)
            })
        };
        let binding_name = std::iter::once(clip_id.to_owned())
            .chain((2..).map(|n| format!("{clip_id} ({n})")))
            .find(|name| available(name))
            .unwrap();
        SkeletalMotion {
            binding_name,
            channels: Arc::default(),
        }
    });
    Arc::make_mut(&mut skeletal.channels)
}

pub(super) fn set_bone_interpolation(
    document: &DocumentBuilder,
    clip: &mut MotionClip,
    keys: &[MotionKeyRef],
    kind: MotionInterpolation,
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
        if !matches!(track.channel, Channel::Bone(_)) {
            return Err(error("READ_ONLY_MOTION_TRACK", &track.id));
        }
        if let Some(locked) = motion_interval_lock(
            document.editor_state(),
            &clip.id,
            &track.id,
            &key.key_id,
            &segment.key_id,
        ) {
            return Err(error("OBJECT_LOCKED", locked));
        }
        let stepped = match kind {
            MotionInterpolation::Linear => false,
            MotionInterpolation::Stepped => true,
            _ => return Err(error("UNSUPPORTED_BONE_INTERPOLATION", &track.id)),
        };
        if segment.stepped != stepped || !segment.interior.is_empty() {
            let segment = &mut Arc::make_mut(&mut track.curve.segments)[index];
            segment.stepped = stepped;
            segment.interior.clear();
        }
    }
    Ok(())
}

impl CurveWorkspace {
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

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_bone_key_unchecked(
        &mut self,
        document: &DocumentBuilder,
        bone: &str,
        channel: BoneChannel,
        new_track: &str,
        new_key: &str,
        time: f32,
        value: Option<f32>,
    ) -> Result<(), Status> {
        write_bone_key_in_clip(
            &mut self.clip,
            document,
            bone,
            channel,
            new_track,
            new_key,
            time,
            value,
        )
    }
}

#[allow(clippy::too_many_arguments)]
fn write_bone_key_in_clip(
    clip: &mut MotionClip,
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
    if value.is_some_and(|value| !value.is_finite()) {
        return Err(error("INVALID_MOTION_VALUE", bone));
    }
    let channels = authored_channels(document, &clip.id, &mut clip.skeletal);
    let target = Channel::Bone(channel);
    let Some(track) = channels
        .scalars
        .iter_mut()
        .find(|track| track.target == bone && track.channel == target)
    else {
        channels.scalars.push(ScalarTrack {
            id: new_track.into(),
            initial_key_id: new_key.into(),
            target: bone.into(),
            channel: target,
            curve: ScalarCurve {
                initial: MotionPoint {
                    time,
                    value: value.unwrap_or_else(|| channel.neutral()),
                },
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
            insert_bone_key(track, new_key, time, channel.neutral(), value.is_none())?;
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

fn insert_bone_key(
    track: &mut ScalarTrack,
    id: &str,
    time: f32,
    neutral: f32,
    sample_only: bool,
) -> Result<(), Status> {
    if track.keys().any(|(existing, _)| existing == id) {
        return Err(error("DUPLICATE_ID", id));
    }
    let curve = &mut track.curve;
    let value = zipzi_animation::skeletal::sample_scalar_curve(curve, time, neutral);
    let point = MotionPoint { time, value };
    let segments = Arc::make_mut(&mut curve.segments);
    if time < curve.initial.time {
        // The original contribution jumps from neutral at its first key.
        let stepped = sample_only && neutral != curve.initial.value;
        segments.insert(
            0,
            ScalarSegment {
                key_id: std::mem::replace(&mut track.initial_key_id, id.into()),
                end: std::mem::replace(&mut curve.initial, point),
                stepped,
                interior: vec![],
            },
        );
        return Ok(());
    }
    let index = segments.partition_point(|segment| segment.end.time < time);
    let start = index
        .checked_sub(1)
        .map_or(curve.initial, |previous| segments[previous].end);
    let mut incoming = ScalarSegment {
        key_id: id.into(),
        end: point,
        stepped: false,
        interior: vec![],
    };
    if let Some(outgoing) = segments.get_mut(index) {
        let mut previous = start.time;
        for sample in &outgoing.interior {
            if sample.time <= previous || sample.time >= outgoing.end.time {
                return Err(error("NON_MONOTONIC_SKELETAL_CURVE", &track.id));
            }
            previous = sample.time;
        }
        incoming.stepped = outgoing.stepped;
        let split = outgoing
            .interior
            .partition_point(|sample| sample.time <= time);
        let right = outgoing.interior.split_off(split);
        incoming.interior = std::mem::replace(&mut outgoing.interior, right);
        if incoming
            .interior
            .last()
            .is_some_and(|sample| sample.time == time)
        {
            incoming.interior.pop();
        }
    }
    segments.insert(index, incoming);
    Ok(())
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
    if !matches!(track.channel, Channel::Bone(_)) {
        return Err(error("READ_ONLY_MOTION_TRACK", track_id));
    }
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
                ScalarSegment {
                    key_id: (*id).into(),
                    end: *end,
                    stepped: track.curve.segments[previous].stepped,
                    interior: vec![],
                }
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

pub(super) fn track_points<'a>(
    clip: &'a MotionClip,
    track_id: &str,
) -> Result<HashMap<&'a str, MotionPoint>, Status> {
    let missing_track = || error("MISSING_MOTION_TRACK", track_id);
    let channels = &clip.skeletal.as_ref().ok_or_else(missing_track)?.channels;
    if let Some(track) = channels.scalars.iter().find(|track| track.id == track_id) {
        return Ok(track.keys().collect());
    }
    if let Some(track) = channels
        .attachments
        .iter()
        .find(|track| track.id == track_id)
    {
        return Ok(timed_points(&track.keys));
    }
    if channels.draw_order.id == track_id && !track_id.is_empty() {
        return Ok(timed_points(&channels.draw_order.keys));
    }
    if let Some(track) = channels
        .sequences
        .values()
        .find(|track| track.id == track_id)
    {
        return Ok(timed_points(&track.keys));
    }
    if let Some(track) = channels
        .deforms
        .values()
        .chain(channels.source_deforms.values())
        .find(|track| track.id == track_id)
    {
        return Ok(timed_points(&track.keys));
    }
    if let Some(track) = channels
        .physics_resets
        .values()
        .find(|track| track.id == track_id)
    {
        return Ok(timed_points(&track.keys));
    }
    Err(missing_track())
}

fn timed_points(keys: &[impl SkeletalTimedKey]) -> HashMap<&str, MotionPoint> {
    keys.iter()
        .map(|key| {
            (
                key.id(),
                MotionPoint {
                    time: key.time(),
                    value: 0.,
                },
            )
        })
        .collect()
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
        let original = track.curve.clone();
        let mut start_id = track.initial_key_id.as_str();
        let editable_value = matches!(track.channel, Channel::Bone(_));
        let mut start = original.initial;
        let mut new_start = point_at(start_id, start, editable_value)?;
        track.curve.initial = new_start;
        for (index, segment) in original.segments.iter().enumerate() {
            let end = segment.end;
            let end_id = segment.key_id.as_str();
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
            if new_start != start || new_end != end {
                if let Some(locked) =
                    motion_interval_lock(state, clip_id, track_id, start_id, end_id)
                {
                    return Err(error("OBJECT_LOCKED", locked));
                }
                let updated = &mut Arc::make_mut(&mut track.curve.segments)[index];
                updated.end = new_end;
                let interval = IntervalEdit {
                    before: [start.time, end.time],
                    after: [new_start.time, new_end.time],
                };
                if start.value != new_start.value || end.value != new_end.value {
                    let width = f64::from(end.time) - f64::from(start.time);
                    let offset_start = f64::from(new_start.value) - f64::from(start.value);
                    let offset_end = f64::from(new_end.value) - f64::from(end.value);
                    for point in &mut updated.interior {
                        let fraction = if width == 0. {
                            0.
                        } else {
                            ((f64::from(point.time) - f64::from(start.time)) / width).clamp(0., 1.)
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
                    interval.remap_samples(&mut updated.interior, end_id)?;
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
    } else if let Some(track) = channels
        .sequences
        .values_mut()
        .find(|track| track.id == track_id)
    {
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

    fn remap_samples(&self, points: &mut [MotionPoint], key: &str) -> Result<(), Status> {
        if self.before[0] == self.before[1] && self.after[0] != self.after[1] && !points.is_empty()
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
                interval.remap_samples(&mut segment.interior, &end.id)?;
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
    fn sampling_a_new_key_splits_an_imported_interval_without_changing_its_shape() {
        let mut track = ScalarTrack {
            id: "track".into(),
            initial_key_id: "start".into(),
            target: "forearm".into(),
            channel: Channel::Bone(BoneChannel::Rotation),
            curve: ScalarCurve {
                initial: MotionPoint {
                    time: 0.,
                    value: 0.,
                },
                segments: Arc::new(vec![ScalarSegment {
                    key_id: "end".into(),
                    end: MotionPoint {
                        time: 1.,
                        value: 10.,
                    },
                    stepped: false,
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
                }]),
            },
        };
        let original = track.curve.clone();
        insert_bone_key(&mut track, "inside", 0.5, 0., true).unwrap();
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
    }
}
