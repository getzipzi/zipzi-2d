use super::*;

impl MotionWorkspace<'_, '_> {
    pub(super) fn transfer_keys(
        &mut self,
        ids: &[String],
        destination_track: &str,
        time_offset: f32,
        copy: bool,
        sources: &mut Vec<String>,
    ) -> Result<(), Status> {
        if !time_offset.is_finite() {
            return Err(Status::error(
                "INVALID_MOTION_POINT",
                "Time offset must be finite",
            ));
        }
        let (destination_clip, dest) = self
            .source
            .get_motion_track(destination_track)
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", destination_track))?;
        let mut moving = vec![];
        let mut internal = BTreeMap::new();
        let mut remap = BTreeMap::new();
        for id in ids {
            let (_, _, key) = self
                .source
                .get_motion_key(id)
                .ok_or_else(|| Status::error("MISSING_MOTION_KEY", id))?;
            if remap
                .insert(
                    id.clone(),
                    if copy {
                        uuid::Uuid::new_v4().to_string()
                    } else {
                        key.id.clone()
                    },
                )
                .is_some()
            {
                return Err(Status::error("INVALID_SELECTION", "Select distinct keys"));
            }
        }
        if ids.is_empty() {
            return Err(Status::error("INVALID_SELECTION", "Select keys"));
        }
        for clip in self
            .source
            .motion_order()
            .iter()
            .filter_map(|id| self.source.get_motion(id))
        {
            for t in &clip.tracks {
                let selected: Vec<_> = t.keys().filter(|k| remap.contains_key(&k.id)).collect();
                if selected.is_empty() {
                    continue;
                }
                let compatible = match (&t.target, &dest.target) {
                    (MotionTrackTarget::Parameter { .. }, MotionTrackTarget::Parameter { .. })
                    | (
                        MotionTrackTarget::PartOpacity { .. },
                        MotionTrackTarget::PartOpacity { .. },
                    ) => true,
                    (
                        MotionTrackTarget::Model { runtime_id: from },
                        MotionTrackTarget::Model { runtime_id: to },
                    ) => from == to,
                    _ => false,
                };
                if !compatible {
                    return Err(Status::error(
                        "INCOMPATIBLE_MOTION_TARGET",
                        "Configure compatible source and destination tracks",
                    ));
                }
                sources.push(t.id.clone());
                sources.extend(selected.iter().map(|k| k.id.clone()));
                for k in selected {
                    let mut k = k.clone();
                    k.id = remap[&k.id].clone();
                    k.time += time_offset;
                    moving.push(k);
                }
                for (start_key, segment) in t.keys().zip(t.segments.iter()) {
                    let left = &start_key.id;
                    let right = &segment.end().id;
                    if !remap.contains_key(left) || !remap.contains_key(right) {
                        continue;
                    }
                    if clip.restricted_beziers != destination_clip.restricted_beziers
                        && matches!(
                            segment,
                            MotionSegment {
                                curve: MotionCurve::Bezier { .. },
                                ..
                            }
                        )
                    {
                        return Err(Status::error(
                            "INCOMPATIBLE_BEZIER_MODE",
                            "Internal Beziers require the same runtime mode",
                        ));
                    }
                    let mut segment = segment.clone();
                    segment.end_mut().id = remap[right].clone();
                    segment.end_mut().time += time_offset;
                    let start = MotionPoint {
                        time: start_key.time + time_offset,
                        value: start_key.value,
                    };
                    let end = segment.end.point();
                    validate_motion_interval_times(start.time, end.time)?;
                    if let MotionCurve::Bezier {
                        control1,
                        control2,
                        preset,
                    } = &mut segment.curve
                    {
                        if let Some(source) = preset {
                            [*control1, *control2] = source
                                .mapped_controls(start, end)
                                .expect("validated interval and finite key values");
                        } else {
                            control1.time += time_offset;
                            control2.time += time_offset;
                        }
                    }
                    internal.insert((remap[left].clone(), remap[right].clone()), segment);
                }
            }
        }
        if !copy {
            for a in self.content.motions.values_mut().filter(|a| {
                a.tracks
                    .iter()
                    .any(|t| t.keys().any(|k| remap.contains_key(&k.id)))
            }) {
                let a = Arc::make_mut(a);
                let mut empty = HashSet::new();
                for t in &mut a.tracks {
                    if !t.keys().any(|k| remap.contains_key(&k.id)) {
                        continue;
                    }
                    if !t.retain_keys(|key| !remap.contains_key(key), a.restricted_beziers) {
                        empty.insert(t.id.clone());
                    }
                }
                a.retain_curve_tracks(|id| !empty.contains(id) || id == destination_track);
            }
        }
        let a = Arc::make_mut(self.content.motions.get_mut(&destination_clip.id).unwrap());
        let t = a
            .tracks
            .iter_mut()
            .find(|t| t.id == destination_track)
            .unwrap();
        let mut keys = if !copy {
            dest.keys()
                .filter(|k| !remap.contains_key(&k.id))
                .cloned()
                .collect::<Vec<_>>()
        } else {
            t.keys().cloned().collect::<Vec<_>>()
        };
        keys.extend(moving);
        keys.sort_by(|a, b| a.time.total_cmp(&b.time));
        rebuild_key_connections(t, keys, &internal)
    }
}

/// Keep untouched neighbouring segments and copied internal segments. New paste
/// boundaries are linear; a paste does not claim to preserve the destination curve.
fn rebuild_key_connections(
    track: &mut MotionTrack,
    keys: Vec<MotionKey>,
    internal: &BTreeMap<(String, String), MotionSegment>,
) -> Result<(), Status> {
    for pair in keys.windows(2) {
        validate_motion_interval_times(pair[0].time, pair[1].time)?;
    }
    let old: Vec<_> = track.keys().collect();
    let connections: BTreeMap<_, _> = track
        .segments
        .iter()
        .enumerate()
        .map(|(i, s)| ((old[i].id.clone(), old[i + 1].id.clone()), s.clone()))
        .collect();
    let segments = keys
        .windows(2)
        .map(|p| {
            let pair = (p[0].id.clone(), p[1].id.clone());
            internal
                .get(&pair)
                .or_else(|| {
                    connections
                        .get(&pair)
                        .filter(|segment| segment.end() == &p[1] && old.iter().any(|k| **k == p[0]))
                })
                .cloned()
                .unwrap_or_else(|| MotionSegment::new(p[1].clone(), MotionCurve::Linear {}))
        })
        .collect();
    track.initial = keys[0].clone();
    track.segments = Arc::new(segments);
    Ok(())
}
