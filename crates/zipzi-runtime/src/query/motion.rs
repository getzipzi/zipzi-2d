//! Projections borrow the source until the selected page is serialized.
use super::*;
use zipzi_contract::authoring::reports::{MotionSummary, MotionTrackKind, MotionTrackSummary};
use zipzi_contract::document::NumericBinding;

pub(super) enum QueryRecord<'a> {
    Stored(&'a dyn Record),
    Summary(&'a MotionClipView),
    Track(&'a str, MotionTrackView<'a>),
    Key(MotionTrackView<'a>, usize, MotionKeyView<'a>),
}

impl Record for QueryRecord<'_> {
    fn id(&self) -> &str {
        match self {
            Self::Stored(record) => record.id(),
            Self::Summary(clip) => &clip.id,
            Self::Track(_, track) => track.id(),
            Self::Key(_, _, key) => key.id,
        }
    }

    fn value(&self, remaining: &mut usize) -> Result<Value, Status> {
        match *self {
            Self::Stored(record) => record.value(remaining),
            Self::Summary(clip) => bounded(
                &MotionSummary {
                    id: clip.id.clone(),
                    name: clip.name.clone(),
                    duration: clip.duration,
                    fps: clip.fps,
                    looping: clip.looping,
                    loop_period: clip.looping.then(|| clip.playback_period()),
                    track_count: clip.all_tracks().count(),
                    event_count: clip.events.len(),
                },
                remaining,
            ),
            Self::Track(clip, track) => {
                use MotionTrackView::*;
                let target = match track {
                    Numeric(NumericBinding::Rig(t)) => Some(t.target.as_str()),
                    Attachment(t) => Some(t.slot.as_str()),
                    PhysicsReset(id, _)
                    | Sequence(id, _)
                    | Warp(id, _)
                    | MeshDeform(id, _)
                    | SourceDeform(id, _) => Some(id),
                    Numeric(NumericBinding::Motion(_)) | DrawOrder(_) => None,
                };
                bounded(
                    &MotionTrackSummary {
                        id: track.id().into(),
                        clip: clip.into(),
                        kind: track_kind(track),
                        target_id: target.map(str::to_owned),
                        curve_target: if let Numeric(NumericBinding::Motion(t)) = track {
                            Some(t.target.clone())
                        } else {
                            None
                        },
                        channel: if let Numeric(NumericBinding::Rig(t)) = track {
                            Some(t.channel)
                        } else {
                            None
                        },
                        key_count: track.keys().len(),
                    },
                    remaining,
                )
            }
            Self::Key(track, i, key) => {
                use MotionTrackView::*;
                match track {
                    Numeric(_) => bounded(
                        &MotionKey {
                            id: key.id.into(),
                            time: key.time,
                            value: key.value.unwrap(),
                        },
                        remaining,
                    ),
                    Attachment(t) => bounded(&t.keys[i], remaining),
                    DrawOrder(t) => bounded(&t.keys[i], remaining),
                    PhysicsReset(_, t) => bounded(&t.keys[i], remaining),
                    Sequence(_, t) => bounded(&t.keys[i], remaining),
                    Warp(_, t) => bounded(&t.keys[i], remaining),
                    MeshDeform(_, t) | SourceDeform(_, t) => bounded(&t.keys[i], remaining),
                }
            }
        }
    }
}

fn track_kind(track: MotionTrackView<'_>) -> MotionTrackKind {
    match track {
        MotionTrackView::Numeric(_) => MotionTrackKind::Numeric,
        MotionTrackView::Attachment(_) => MotionTrackKind::Attachment,
        MotionTrackView::DrawOrder(_) => MotionTrackKind::DrawOrder,
        MotionTrackView::PhysicsReset(..) => MotionTrackKind::PhysicsReset,
        MotionTrackView::Sequence(..) => MotionTrackKind::Sequence,
        MotionTrackView::Warp(..) => MotionTrackKind::Warp,
        MotionTrackView::MeshDeform(..) => MotionTrackKind::MeshDeform,
        MotionTrackView::SourceDeform(..) => MotionTrackKind::SourceDeform,
    }
}

pub(super) fn clips(s: &DocumentState) -> impl Iterator<Item = &MotionClipView> {
    s.motion_order().iter().filter_map(|id| s.motion(id))
}

pub(super) fn clip<'a>(s: &'a DocumentState, id: &str) -> Result<&'a MotionClipView, Status> {
    s.motion(id).ok_or_else(|| error("MISSING_MOTION", id))
}

pub(super) fn tracks(
    clip: &MotionClipView,
    kind: Option<MotionTrackKind>,
) -> impl Iterator<Item = QueryRecord<'_>> {
    clip.all_tracks()
        .filter(move |track| kind.is_none_or(|kind| kind == track_kind(*track)))
        .map(|track| QueryRecord::Track(&clip.id, track))
}

/// The cursor is over payload units, not records. Bindings and local IDs
/// are resolved from the same immutable source for every record in the page.
pub(super) fn track_data(
    tracks: &zipzi_core::state::MotionTracks,
    ids: &[String],
    offset: usize,
    limit: usize,
    remaining: &mut usize,
) -> Result<Value, Status> {
    if !(1..=256).contains(&limit) {
        return Err(error("RESOURCE_LIMIT", "Page size must be 1–256"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut skip = offset;
    let mut left = limit;
    let mut records = Vec::new();
    let mut next_offset = None;
    for id in ids {
        if !seen.insert(id) {
            return Err(error("DUPLICATE_ID", id));
        }
        let usage = tracks
            .get(id)
            .ok_or_else(|| error("MISSING_MOTION_TRACK", id))?;
        let units = TrackContent::page_units(&usage.definition)
            .ok_or_else(|| error("INVALID_MOTION_TRACK", id))?;
        if skip >= units {
            skip -= units;
            continue;
        }
        let take = left.min(units - skip);
        if take > 0 {
            let data = usage
                .data_page(skip, take)
                .ok_or_else(|| error("INVALID_MOTION_TRACK", id))?;
            records.push(json!({"address":{"kind":ObjectKind::MotionTrack,"id":id},"value":bounded(&data,remaining)?}));
            left -= take;
        }
        if take < units - skip {
            next_offset = Some(offset + limit);
        }
        skip = 0;
    }
    Ok(json!({"records":records,"next_offset":next_offset}))
}

pub(super) fn keys(
    track: MotionTrackView<'_>,
    start: Option<f32>,
    end: Option<f32>,
) -> impl Iterator<Item = QueryRecord<'_>> {
    let count = track.keys().len();
    let boundary = |time: f32, inclusive: bool| {
        let (mut left, mut right) = (0, count);
        while left < right {
            let mid = left.midpoint(right);
            // MotionTrackView indexes its stored keys directly.
            let t = track.keys().nth(mid).unwrap().time;
            if t < time || (inclusive && t == time) {
                left = mid + 1;
            } else {
                right = mid;
            }
        }
        left
    };
    let first = start.map_or(0, |time| boundary(time, false));
    let past_last = end.map_or(count, |time| boundary(time, true));
    track
        .keys()
        .enumerate()
        .skip(first)
        .take(past_last - first)
        .map(move |(i, key)| QueryRecord::Key(track, i, key))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pages_exclude_oversized_deform_payloads_outside_the_selection() {
        let clip: MotionClipView = serde_json::from_value(json!({
            "id":"clip", "name":"clip", "duration":2, "fps":30, "looping":true,
            "restricted_beziers":false, "track_order":[], "tracks":[], "events":[],
            "extensions":{}, "meta_extensions":{},
            "skeletal":{"binding_name":"clip","channels":{"scalars":[],"attachments":[
                {"id":"switch","slot":"face","keys":[{"id":"hide","time":1,"placeholder_id":null}]}
            ],"source_deforms":{"target":{"id":"deform","keys":[
                {"id":"dense","time":0,"offset":0,"values":vec![0_f32; 8192]},
                {"id":"a","time":1,"offset":0,"values":[]},
                {"id":"b","time":1,"offset":0,"values":[]}
            ]}}}}
        }))
        .unwrap();
        let budget = || 512_usize;
        assert_eq!(
            bounded(&clip, &mut budget()).unwrap_err().code,
            "RESOURCE_LIMIT"
        );
        assert_eq!(
            QueryRecord::Summary(&clip).value(&mut budget()).unwrap()["track_count"],
            2
        );
        let selected = record_page(
            tracks(&clip, Some(MotionTrackKind::Attachment)),
            ObjectKind::MotionTrack,
            0,
            1,
            &mut budget(),
        )
        .unwrap();
        assert_eq!(selected["records"][0]["value"]["target_id"], "face");
        let track = clip
            .all_tracks()
            .find(|track| track.id() == "deform")
            .unwrap();
        let page = |offset, time| {
            record_page(
                keys(track, Some(time), Some(time)).skip(offset),
                ObjectKind::MotionKey,
                offset,
                1,
                &mut budget(),
            )
        };
        assert_eq!(page(0, 0.).unwrap_err().code, "RESOURCE_LIMIT");
        let first = page(0, 1.).unwrap();
        assert_eq!(first["records"][0]["address"]["id"], "a");
        assert_eq!(first["next_offset"], 1);
        let last = page(1, 1.).unwrap();
        assert_eq!(last["records"][0]["address"]["id"], "b");
        assert!(last["next_offset"].is_null());
        assert_eq!(page(usize::MAX, 1.).unwrap()["records"], json!([]));
    }
}
