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
        let destination_function = self
            .source
            .motion_curves(&destination_clip.id)
            .and_then(|curves| curves.get(destination_track))
            .map(|usage| usage.call.function_id.as_str());
        let mut moving = vec![];
        let mut internal = BTreeMap::new();
        let mut remap = BTreeMap::new();
        for id in ids {
            let (_, track, mut key) = self
                .source
                .get_motion_key(id)
                .ok_or_else(|| Status::error("MISSING_MOTION_KEY", id))?;
            // Moving between two calls of the same curve is a retime.
            // Edit the destination alias once and let publication propagate
            // that change, preserving every call's local key identity.
            if !copy && track.id != destination_track {
                if let Some((function, index)) = self.source.curve_key_slot(id) {
                    if Some(function) == destination_function {
                        compatible(track, dest)?;
                        sources.push(id.clone());
                        key = if index == 0 {
                            &dest.initial
                        } else {
                            &dest.segments[index - 1].end
                        };
                    }
                }
            }
            if remap
                .insert(
                    key.id.clone(),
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
                compatible(t, dest)?;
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

fn compatible(t: &MotionTrack, dest: &MotionTrack) -> Result<(), Status> {
    let compatible = match (&t.target, &dest.target) {
        (MotionTrackTarget::Property { key: a }, MotionTrackTarget::Property { key: b }) => {
            use crate::function::PropertyKey as K;
            match (a, b) {
                (K::Parameter { .. }, K::Parameter { .. })
                | (K::PartOpacity { .. }, K::PartOpacity { .. })
                | (K::ModelOpacity, K::ModelOpacity) => true,
                (K::PartOrder { .. }, K::PartOrder { .. })
                | (K::GlueIntensity { .. }, K::GlueIntensity { .. }) => true,
                (K::Rotation { channel: a, .. }, K::Rotation { channel: b, .. }) => a == b,
                (
                    K::DeformerAppearance { channel: a, .. },
                    K::DeformerAppearance { channel: b, .. },
                )
                | (K::MeshAppearance { channel: a, .. }, K::MeshAppearance { channel: b, .. }) => {
                    a == b
                }
                _ => false,
            }
        }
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
    Ok(())
}
