use super::*;
use zipzi_contract::{document::MotionTrackView, kernel_wire::MotionIntervalAction};
use zipzi_core::{
    document::{motion_interval_lock, EditorState},
    state::DocumentState,
};

pub fn bone_interpolation_supported(kind: MotionInterpolation) -> bool {
    matches!(
        kind,
        MotionInterpolation::Linear | MotionInterpolation::Stepped
    )
}

pub(super) fn skeletal_interpolation_supported(
    channel: zipzi_core::skeleton::Channel,
    kind: MotionInterpolation,
) -> bool {
    match channel {
        zipzi_core::skeleton::Channel::Constraint(c) if c.is_discrete() => {
            kind == MotionInterpolation::Stepped
        }
        _ => bone_interpolation_supported(kind),
    }
}

pub fn motion_interval_locked(
    editor: &EditorState,
    clip: &str,
    track: &str,
    start: &str,
    end: &str,
) -> Option<Status> {
    motion_interval_lock(editor, clip, track, start, end).map(|id| error("OBJECT_LOCKED", id))
}

pub use zipzi_contract::authoring::reports::{MotionIntervalReport, MotionIntervalRow};
pub fn motion_intervals(
    doc: &DocumentState,
    clip_id: &str,
    keys: &[MotionKeyRef],
    action: MotionIntervalAction,
) -> Result<MotionIntervalReport, Status> {
    if keys.len() > 256 {
        return Err(error(
            "RESOURCE_LIMIT",
            "Select at most 256 interval starts",
        ));
    }
    let clip = doc
        .motion(clip_id)
        .ok_or_else(|| error("MISSING_MOTION", clip_id))?;
    let mut needs: HashMap<&str, HashSet<&str>> = HashMap::new();
    for key in keys {
        needs.entry(&key.track_id).or_default().insert(&key.key_id);
    }
    let mut ends = HashMap::new();
    let mut tracks = HashMap::new();
    for track in clip.all_tracks() {
        let Some(selected) = needs.get(track.id()) else {
            continue;
        };
        tracks.insert(track.id(), track);
        let mut iter = track.keys().peekable();
        while let Some(key) = iter.next() {
            if selected.contains(key.id) {
                ends.insert((track.id(), key.id), iter.peek().map(|k| k.id));
            }
        }
    }
    let mut intervals = Vec::new();
    for key in keys {
        let pair = (key.track_id.as_str(), key.key_id.as_str());
        let end = ends.get(&pair).copied().flatten();
        let reason = match (tracks.get(pair.0), ends.get(&pair)) {
            (None, _) => Some(error("MISSING_MOTION_TRACK", pair.0)),
            (_, None) => Some(error("MISSING_MOTION_KEY", pair.1)),
            (_, Some(None)) => Some(error("NO_OUTGOING_INTERVAL", pair.1)),
            (Some(track), Some(Some(end))) => {
                let lock =
                    || motion_interval_locked(doc.editor_state(), clip_id, pair.0, pair.1, end);
                match track {
                    MotionTrackView::Curve(t) => editable(t).err().or_else(lock),
                    MotionTrackView::Scalar(t)
                        if matches!(
                            t.channel,
                            zipzi_core::skeleton::Channel::Bone(_)
                                | zipzi_core::skeleton::Channel::Constraint(_)
                        ) =>
                    {
                        lock().or_else(|| match action {
                            MotionIntervalAction::Interpolation { kind }
                                if skeletal_interpolation_supported(t.channel, kind) =>
                            {
                                None
                            }
                            _ => Some(error("UNSUPPORTED_BONE_INTERPOLATION", pair.0)),
                        })
                    }
                    _ => Some(error("READ_ONLY_MOTION_TRACK", pair.0)),
                }
            }
        };
        intervals.push(MotionIntervalRow {
            key: key.clone(),
            end: end.map(str::to_owned),
            error: reason,
        });
    }
    let doc = doc.builder();
    let batch_error = CurveWorkspace::new(&doc, clip.clone())
        .and_then(|mut workspace| match action {
            MotionIntervalAction::Interpolation { kind } => {
                workspace.set_interpolation(&doc, keys, kind)
            }
            MotionIntervalAction::EasingPreset { preset } => {
                workspace.set_easing_preset(&doc, keys, preset)
            }
            MotionIntervalAction::FrameStep { frame_step } => {
                workspace.set_frame_step(&doc, keys, frame_step)
            }
        })
        .err();
    Ok(MotionIntervalReport {
        intervals,
        batch_error,
    })
}
