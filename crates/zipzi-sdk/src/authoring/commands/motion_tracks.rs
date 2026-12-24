use super::*;
use zipzi_contract::{
    document::{MotionCurve, TrackContent},
    kernel_commands::{MotionCurveEdit as E, TrackChange as C, TrackSharing},
};
use zipzi_core::state::DocumentBuilder;

fn cost(content: &TrackContent) -> usize {
    use TrackContent::*;
    content.key_count().saturating_add(match content {
        Numeric { segments, .. } => segments
            .iter()
            .map(|s| match &s.curve {
                MotionCurve::Sampled { interior, .. } => interior.len(),
                MotionCurve::Bezier { .. } => 9,
                _ => 0,
            })
            .sum(),
        Warp { keys } => keys.iter().map(|k| k.offsets.len()).sum(),
        DrawOrder { keys } => keys
            .iter()
            .map(|k| k.values.len() + k.mesh_values.len())
            .sum(),
        MeshDeform { keys } | SourceDeform { keys } => keys
            .iter()
            .map(|k| {
                k.values.len()
                    + k.vertex_offsets.as_ref().map_or(0, |v| v.len())
                    + k.influence_offsets.as_ref().map_or(0, |v| v.len())
            })
            .sum(),
        _ => 0,
    })
}

fn patch_tracks(edit: &E) -> Result<Vec<&str>, Status> {
    Ok(match edit {
        E::InsertKey { track, .. } => vec![track],
        E::BezierHandle { end, .. } | E::BezierHandleAligned { end, .. } => vec![&end.track_id],
        E::MoveKeys(moves) => moves.iter().map(|m| m.key.track_id.as_str()).collect(),
        E::DeleteKeys(keys)
        | E::Interpolation { keys, .. }
        | E::EasingPreset { keys, .. }
        | E::FrameStep { keys, .. }
        | E::TidyHandles { keys } => keys.iter().map(|k| k.track_id.as_str()).collect(),
        _ => {
            return Err(Status::error(
                "UNSUPPORTED_TRACK_PATCH",
                "Expected a direct key or interval edit",
            ))
        }
    })
}

impl Commands<'_> {
    pub(super) fn edit_tracks(
        &mut self,
        id: &str,
        changes: Vec<C>,
        sharing: TrackSharing,
        control: &ConversionControl,
    ) -> Result<(), Status> {
        if changes.is_empty() || changes.len() > 4096 {
            return Err(Status::error("INVALID_TRACK_CHANGES", id));
        }
        let mut remaining = 1_000_000usize;
        let mut changes = changes.into_iter().peekable();
        while changes.peek().is_some() {
            control.check()?;
            let shared = self.builder.shared_motion_tracks(id)?;
            let mut independent = std::collections::BTreeSet::new();
            let mut prepare = |track: &str| -> Result<(), Status> {
                if shared.contains(track) {
                    match sharing {
                        TrackSharing::Reject => {
                            return Err(Status::error("SHARED_MOTION_TRACK", track))
                        }
                        TrackSharing::Independent => {
                            independent.insert(track.to_owned());
                        }
                        TrackSharing::Linked => {}
                    }
                }
                Ok(())
            };
            if matches!(changes.peek(), Some(C::Patch { .. })) {
                let mut edits = Vec::new();
                while let Some(C::Patch { edit }) = changes.peek() {
                    control.check()?;
                    let tracks = patch_tracks(edit)?;
                    remaining = remaining
                        .checked_sub(tracks.len())
                        .ok_or_else(|| Status::error("RESOURCE_LIMIT", id))?;
                    for t in tracks {
                        prepare(t)?;
                    }
                    let Some(C::Patch { edit }) = changes.next() else {
                        unreachable!()
                    };
                    edits.push(edit);
                }
                for t in independent {
                    self.builder.link_motion_curve(id, &t, None)?;
                }
                self.edit_motion_group(id, edits, || control.check())?;
                continue;
            }
            let original = self
                .builder
                .motion(id)
                .ok_or_else(|| Status::error("MISSING_MOTION", id))?;
            if original.has_extensions() {
                return Err(Status::error("OPAQUE_EDIT_REQUIRES_IMPORT", id));
            }
            let mut writes = Vec::new();
            while changes
                .peek()
                .is_some_and(|c| !matches!(c, C::Patch { .. }))
            {
                control.check()?;
                let change = changes.next().unwrap();
                let work = match &change {
                    C::Create { track } => cost(&track.content),
                    C::ReplaceContent { track, content } => {
                        prepare(track)?;
                        cost(content)
                    }
                    C::Delete { .. } => 0,
                    C::Patch { .. } => unreachable!(),
                };
                remaining = remaining
                    .checked_sub(work)
                    .ok_or_else(|| Status::error("RESOURCE_LIMIT", id))?;
                writes.push(change);
            }
            for t in independent {
                self.builder.link_motion_curve(id, &t, None)?;
            }
            let mut draft = self.builder.motion_track_draft(id)?;
            for change in writes {
                control.check()?;
                match change {
                    C::Create { track } => draft.create(track)?,
                    C::ReplaceContent { track, content } => {
                        draft.replace_content(&track, content)?
                    }
                    C::Delete { track } => draft.delete(track)?,
                    C::Patch { .. } => unreachable!(),
                }
            }
            self.builder
                .install_motion_tracks(draft, Self::check_track_content)?;
        }
        control.check()
    }
}

impl Commands<'_> {
    /// Imported data can contain sampled or nonmonotone intervals. Preserve
    /// them unchanged, but never introduce one through a full-content write.
    pub(super) fn check_track_content(
        builder: &DocumentBuilder,
        clip: &zipzi_core::document::MotionClipView,
    ) -> Result<(), Status> {
        use zipzi_core::skeleton::{Channel, SlotColorChannel};
        let before = builder.motion(&clip.id).and_then(|c| c.skeletal.as_ref());
        let sequences = |rig: Option<&zipzi_core::skeleton::SkeletalMotion>| {
            rig.is_some_and(|r| !r.channels.sequences.is_empty())
        };
        if (sequences(before) || sequences(clip.skeletal.as_ref()))
            && before.map(|s| &s.channels.sequences)
                != clip.skeletal.as_ref().map(|s| &s.channels.sequences)
        {
            return Err(Status::error("READ_ONLY_SEQUENCE", &clip.id));
        }
        let Some(rig) = &clip.skeletal else {
            return Ok(());
        };
        let old: std::collections::HashMap<_, _> = before
            .into_iter()
            .flat_map(|s| s.channels.scalars.iter())
            .map(|t| (&t.id, t))
            .collect();
        for track in &rig.channels.scalars {
            let previous = old
                .get(&track.id)
                .copied()
                .filter(|t| t.target == track.target && t.channel == track.channel);
            if previous == Some(track) {
                continue;
            }
            let color = SlotColorChannel::from_channel(track.channel).is_some();
            if color && builder.editor_state().get(&track.target).locked {
                return Err(Status::error("OBJECT_LOCKED", &track.target));
            }
            for (key, point) in track.keys() {
                if !point.value.is_finite()
                    || (color && !(0.0..=1.0).contains(&point.value))
                    || matches!(track.channel,Channel::Constraint(c) if !c.accepts_key_value(point.value))
                {
                    return Err(Status::error("INVALID_MOTION_VALUE", key));
                }
            }
            for (i, ((start_id, start), segment)) in
                track.keys().zip(track.curve.segments.iter()).enumerate()
            {
                let prior = previous.and_then(|t| t.curve.segments.get(i).zip(t.keys().nth(i)));
                if prior == Some((segment, (start_id, start))) {
                    continue;
                }
                if start.time >= segment.end.time {
                    return Err(Status::error("MOTION_KEY_COLLISION", &segment.key_id));
                }
                if !segment.interior.is_empty()
                    || (color && (segment.stepped || segment.has_samples()))
                    || matches!(track.channel,Channel::Constraint(c) if segment.has_samples() || c.is_discrete() && !segment.stepped)
                {
                    return Err(Status::error("UNSUPPORTED_TRACK_INTERPOLATION", &track.id));
                }
                if segment.spine_bezier.is_some()
                    && !crate::motion_curve::bone_bezier_time_editable(start.time, segment)
                {
                    return Err(Status::error("NON_MONOTONIC_SKELETAL_CURVE", &track.id));
                }
            }
        }
        Ok(())
    }
}
