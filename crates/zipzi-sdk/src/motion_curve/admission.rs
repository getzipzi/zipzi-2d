//! Admission for authored track payloads. File import uses document validation
//! directly, so retaining an imported key does not turn it into a new edit.
use super::*;
use zipzi_contract::document::NumericBinding;
use zipzi_core::{
    document::{MotionKeyView, MotionTrackView},
    skeleton::{BoundChannel, Channel},
};

pub(super) fn scalar_value(channel: Channel, id: &str, value: f32) -> Result<(), Status> {
    let valid = match channel {
        Channel::Bone(c) if c.discrete() && !matches!(value, 0. | 1.) => {
            return Err(error("INVALID_REFLECTION_KEYS", id))
        }
        Channel::Bone(_) => value.is_finite(),
        Channel::Constraint(c) => c.accepts_key_value(value),
        _ => (0.0..=1.0).contains(&value),
    };
    if valid {
        Ok(())
    } else {
        Err(error("INVALID_MOTION_VALUE", id))
    }
}

pub(crate) fn check_track_content(
    builder: &DocumentBuilder,
    clip: &MotionClipView,
) -> Result<(), Status> {
    use MotionTrackView::*;
    let before = builder.motion(&clip.id);
    let mix = motion_mix(builder, clip);
    // A complete motion3 source can be reconstructed with its explicit
    // pre-roll and tail. Subsequent edits use the playback duration.
    let source_range = clip.source_key_range().filter(|_| before.is_none());
    let mut old: HashMap<_, _> = before
        .into_iter()
        .flat_map(|c| c.grouped_tracks())
        .map(|t| (t.id(), t))
        .collect();
    for track in clip.grouped_tracks() {
        let previous = old.remove(track.id());
        if previous == Some(track) {
            continue;
        }
        if matches!(track, Sequence(..)) || matches!(previous, Some(Sequence(..))) {
            return Err(error("READ_ONLY_SEQUENCE", &clip.id));
        }
        if let Numeric(NumericBinding::Motion(t)) = track {
            editable(t)?;
        }
        let previous = previous.filter(|&prior| match (prior, track) {
            (Numeric(NumericBinding::Motion(a)), Numeric(NumericBinding::Motion(b))) => {
                a.target == b.target
            }
            (Numeric(NumericBinding::Rig(a)), Numeric(NumericBinding::Rig(b))) => {
                a.target == b.target && a.channel == b.channel
            }
            _ => std::mem::discriminant(&prior) == std::mem::discriminant(&track),
        });
        // Most writes keep key order. Build an index only after an insertion,
        // removal or reorder shifts the stable identities.
        let mut positions = None;
        for (i, key) in track.keys().enumerate() {
            let prior = previous.and_then(|t| prior_key(t, i, key.id, &mut positions));
            if prior.map(|(_, k)| k) != Some(key) {
                if !matches!(track, Numeric(NumericBinding::Motion(_)))
                    || !source_range
                        .is_some_and(|range| (range.start..=range.end).contains(&key.time))
                {
                    time_in_clip(clip, key.time)?;
                }
                match track {
                    Numeric(NumericBinding::Motion(t)) => {
                        value_in_track(builder, mix, t, key.value.unwrap())?
                    }
                    Numeric(NumericBinding::Rig(t)) => {
                        scalar_value(t.channel, key.id, key.value.unwrap())?
                    }
                    _ => {}
                }
            }
            if let Numeric(NumericBinding::Rig(t)) = track {
                if let Some(segment) = t.curve.segments.get(i) {
                    let original = match (previous, prior) {
                        (Some(Numeric(NumericBinding::Rig(old))), Some((j, start))) => old
                            .curve
                            .segments
                            .get(j)
                            .filter(|s| s.end.id == segment.end.id)
                            .map(|s| (point(start), s)),
                        _ => None,
                    };
                    scalar_interval(t, key, segment, original)?;
                }
            }
        }
    }
    if old.values().any(|t| matches!(t, Sequence(..))) {
        return Err(error("READ_ONLY_SEQUENCE", &clip.id));
    }
    Ok(())
}

fn point(key: MotionKeyView<'_>) -> MotionPoint {
    MotionPoint {
        time: key.time,
        value: key.value.unwrap(),
    }
}

fn prior_key<'a>(
    track: MotionTrackView<'a>,
    index: usize,
    id: &str,
    positions: &mut Option<HashMap<&'a str, (usize, MotionKeyView<'a>)>>,
) -> Option<(usize, MotionKeyView<'a>)> {
    if let Some(key) = track.keys().nth(index).filter(|k| k.id == id) {
        return Some((index, key));
    }
    positions
        .get_or_insert_with(|| {
            track
                .keys()
                .enumerate()
                .map(|(i, k)| (k.id, (i, k)))
                .collect()
        })
        .get(id)
        .copied()
}

fn scalar_interval(
    track: &BoundChannel,
    key: MotionKeyView<'_>,
    segment: &zipzi_contract::document::MotionSegment,
    previous: Option<(MotionPoint, &zipzi_contract::document::MotionSegment)>,
) -> Result<(), Status> {
    let start = point(key);
    if previous == Some((start, segment)) {
        return Ok(());
    }
    let same_times =
        previous.is_some_and(|(p, s)| p.time == start.time && s.end.time == segment.end.time);
    if start.time >= segment.end.time && !same_times {
        return Err(error("MOTION_KEY_COLLISION", &segment.end.id));
    }
    let same_shape = previous.is_some_and(|(_, s)| s.curve == segment.curve);
    let discrete = track.channel.is_discrete();
    // New intervals use the channel default. Changing an existing interval
    // (including stepped -> linear) requires its manual interpolation capability.
    if previous.is_none() && !segment.has_samples() && segment.stepped() == discrete {
        return Ok(());
    }
    if !same_shape || (discrete && !segment.stepped()) {
        if !segment.interior().is_empty() {
            return Err(error("UNSUPPORTED_TRACK_INTERPOLATION", &track.id));
        }
        let kind = if segment.handles().is_some() {
            MotionInterpolation::Bezier
        } else if segment.stepped() {
            MotionInterpolation::Stepped
        } else {
            MotionInterpolation::Linear
        };
        let (from, source) = previous.unwrap_or((start, segment));
        check_scalar_interpolation(track, key.id, from, source, Some(kind))?;
    }
    if segment.handles().is_some()
        && (!same_times || !same_shape)
        && !bezier_time_editable(start.time, segment)
    {
        return Err(error("NON_MONOTONIC_SKELETAL_CURVE", &track.id));
    }
    Ok(())
}
