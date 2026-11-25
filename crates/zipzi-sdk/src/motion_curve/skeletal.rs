use super::*;
use zipzi_core::document::motion_interval_lock;
use zipzi_core::skeleton::SkeletalChannels;

pub(super) fn track_points<'a>(
    clip: &'a MotionClip,
    track_id: &str,
) -> Result<HashMap<&'a str, MotionPoint>, Status> {
    let missing_track = || error("MISSING_MOTION_TRACK", track_id);
    let channels = &clip.skeletal.as_ref().ok_or_else(missing_track)?.channels;
    if let Some(track) = channels.scalars.iter().find(|track| track.id == track_id) {
        return Ok(track.keys().collect());
    }
    let track = channels
        .attachments
        .iter()
        .find(|track| track.id == track_id)
        .ok_or_else(missing_track)?;
    Ok(track
        .keys
        .iter()
        .map(|key| {
            (
                key.id.as_str(),
                MotionPoint {
                    time: key.time,
                    value: 0.,
                },
            )
        })
        .collect())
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
                if start == end && new_start != new_end && !updated.interior.is_empty() {
                    return Err(error("SKELETAL_ZERO_WIDTH_INTERVAL", end_id));
                }
                let width = f64::from(end) - f64::from(start);
                let new_width = f64::from(new_end) - f64::from(new_start);
                for point in &mut updated.interior {
                    let offset = f64::from(point.time) - f64::from(start);
                    let offset = if width == 0. {
                        offset
                    } else {
                        offset * new_width / width
                    };
                    point.time = (f64::from(new_start) + offset) as f32;
                    if !point.time.is_finite() {
                        return Err(error("INVALID_SKELETAL_KEY_TIME", end_id));
                    }
                }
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
        let mut previous: Option<(&str, f32, f32)> = None;
        for key in &mut track.keys {
            let original = key.time;
            let time = time_at(
                &key.id,
                MotionPoint {
                    time: original,
                    value: 0.,
                },
            )?;
            if let Some((previous_id, previous_time, previous_new)) = previous {
                check_order(
                    track_id,
                    previous_id,
                    &key.id,
                    previous_time,
                    original,
                    previous_new,
                    time,
                )?;
            }
            key.time = time;
            previous = Some((&key.id, original, time));
        }
    } else {
        return Err(error("MISSING_MOTION_TRACK", track_id));
    }
    if matched != edits.len() {
        return Err(error("MISSING_MOTION_KEY", track_id));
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
