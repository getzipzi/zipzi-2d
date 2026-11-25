use super::*;
use zipzi_core::document::motion_interval_lock;
use zipzi_core::skeleton::{DeformKey, SkeletalChannels, SkeletalTimedKey};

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
    if let Some(track) = channels.deforms.values().find(|track| track.id == track_id) {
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
    let mut time_at = |id: &str, previous: MotionPoint| {
        let Some(edit) = edits.get(id) else {
            return Ok(previous.time);
        };
        matched += 1;
        if edit.value != previous.value {
            return Err(error("SKELETAL_KEY_VALUE_READ_ONLY", id));
        }
        if edit.time != previous.time {
            if let Some(locked) = [clip_id, track_id, id]
                .into_iter()
                .find(|id| state.get(id).locked)
            {
                return Err(error("OBJECT_LOCKED", locked));
            }
        }
        Ok(edit.time)
    };
    if let Some(track) = channels
        .scalars
        .iter_mut()
        .find(|track| track.id == track_id)
    {
        let original = track.curve.clone();
        let mut start_id = track.initial_key_id.as_str();
        let mut start = original.initial.time;
        let mut new_start = time_at(start_id, original.initial)?;
        track.curve.initial.time = new_start;
        for (index, segment) in original.segments.iter().enumerate() {
            let end = segment.end.time;
            let end_id = segment.key_id.as_str();
            let new_end = time_at(end_id, segment.end)?;
            check_order(track_id, start_id, end_id, start, end, new_start, new_end)?;
            if new_start != start || new_end != end {
                if let Some(locked) =
                    motion_interval_lock(state, clip_id, track_id, start_id, end_id)
                {
                    return Err(error("OBJECT_LOCKED", locked));
                }
                let updated = &mut Arc::make_mut(&mut track.curve.segments)[index];
                updated.end.time = new_end;
                let interval = IntervalEdit {
                    before: [start, end],
                    after: [new_start, new_end],
                };
                interval.remap_samples(&mut updated.interior, end_id)?;
            }
            start_id = end_id;
            start = end;
            new_start = new_end;
        }
    } else if let Some(track) = channels
        .attachments
        .iter_mut()
        .find(|track| track.id == track_id)
    {
        move_timed_keys(&mut track.keys, track_id, &mut time_at)?;
    } else if channels.draw_order.id == track_id && !track_id.is_empty() {
        move_timed_keys(&mut channels.draw_order.keys, track_id, &mut time_at)?;
    } else if let Some(track) = channels
        .sequences
        .values_mut()
        .find(|track| track.id == track_id)
    {
        move_timed_keys(&mut track.keys, track_id, &mut time_at)?;
    } else if let Some(track) = channels
        .deforms
        .values_mut()
        .find(|track| track.id == track_id)
    {
        let before: Vec<_> = track.keys.iter().map(|key| key.time).collect();
        move_timed_keys(&mut track.keys, track_id, &mut time_at)?;
        retime_deform_intervals(state, clip_id, track_id, &before, &mut track.keys)?;
    } else if let Some(track) = channels
        .physics_resets
        .values_mut()
        .find(|track| track.id == track_id)
    {
        move_timed_keys(&mut track.keys, track_id, &mut time_at)?;
    } else {
        return Err(error("MISSING_MOTION_TRACK", track_id));
    }
    if matched != edits.len() {
        return Err(error("MISSING_MOTION_KEY", track_id));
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
