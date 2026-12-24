use super::*;
use zipzi_contract::{
    document::{MotionCurve, TrackContent},
    kernel_commands::{MotionCurveEdit as E, TrackChange as C, TrackSharing},
};
use zipzi_core::state::{authoring_motion, project_motion};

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
            let mut clip = authoring_motion(original);
            let mut positions: std::collections::HashMap<_, _> = clip
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| (t.id.clone(), i))
                .collect();
            let mut deleted = std::collections::HashSet::new();
            while changes
                .peek()
                .is_some_and(|c| !matches!(c, C::Patch { .. }))
            {
                control.check()?;
                let content = match changes.next().unwrap() {
                    C::Create { track } => {
                        if deleted.contains(&track.id)
                            || positions
                                .insert(track.id.clone(), clip.tracks.len())
                                .is_some()
                        {
                            return Err(Status::error("DUPLICATE_ID", &track.id));
                        }
                        if !matches!(
                            track.content,
                            TrackContent::Numeric {
                                sampling: zipzi_contract::function::CurveSampling::Standard,
                                ..
                            }
                        ) && clip.skeletal_binding.is_none()
                        {
                            clip.skeletal_binding = Some(
                                std::iter::once(id.to_owned())
                                    .chain((2..).map(|n| format!("{id} ({n})")))
                                    .find(|name| {
                                        !self.builder.motion_order().iter().any(|m| {
                                            self.builder
                                                .motion(m)
                                                .and_then(|c| c.skeletal.as_ref())
                                                .is_some_and(|s| s.binding_name == *name)
                                        })
                                    })
                                    .unwrap(),
                            );
                        }
                        if !clip.track_order.is_empty() {
                            clip.track_order.push(track.id.clone());
                        }
                        clip.tracks.push(track);
                        &clip.tracks.last().unwrap().content
                    }
                    C::ReplaceContent { track, content } => {
                        let slot = *positions
                            .get(&track)
                            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", &track))?;
                        let old = &mut clip.tracks[slot].content;
                        if *old == content {
                            continue;
                        }
                        prepare(&track)?;
                        if std::mem::discriminant(old) != std::mem::discriminant(&content)
                            || matches!((&*old,&content),(TrackContent::Numeric{sampling:a,..},TrackContent::Numeric{sampling:b,..}) if a!=b)
                        {
                            return Err(Status::error("INCOMPATIBLE_TRACK_CONTENT", &track));
                        }
                        *old = content;
                        &*old
                    }
                    C::Delete { track } => {
                        positions
                            .remove(&track)
                            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", &track))?;
                        deleted.insert(track);
                        continue;
                    }
                    C::Patch { .. } => unreachable!(),
                };
                remaining = remaining
                    .checked_sub(cost(content))
                    .ok_or_else(|| Status::error("RESOURCE_LIMIT", id))?;
            }
            clip.tracks.retain(|t| !deleted.contains(&t.id));
            clip.track_order.retain(|t| !deleted.contains(t));
            for t in independent {
                self.builder.link_motion_curve(id, &t, None)?;
            }
            let view = project_motion(clip)?;
            let status = self.builder.validate_motion(&view);
            if !status.is_ok() {
                return Err(status);
            }
            self.check_track_content(&view)?;
            self.replace_motion(view)?;
        }
        control.check()
    }
}

impl Commands<'_> {
    /// Imported data can contain sampled or nonmonotone intervals. Preserve
    /// them unchanged, but never introduce one through a full-content write.
    pub(super) fn check_track_content(
        &self,
        clip: &zipzi_core::document::MotionClipView,
    ) -> Result<(), Status> {
        use zipzi_core::skeleton::{Channel, SlotColorChannel};
        let Some(rig) = &clip.skeletal else {
            return Ok(());
        };
        let before = self
            .builder
            .motion(&clip.id)
            .and_then(|c| c.skeletal.as_ref());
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
            if color && self.builder.editor_state().get(&track.target).locked {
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
