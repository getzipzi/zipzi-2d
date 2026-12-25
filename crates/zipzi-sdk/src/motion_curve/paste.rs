use super::*;
use std::collections::BTreeMap;
use zipzi_contract::kernel_commands::MotionPasteKey;
use zipzi_core::document::{rebuild_key_connections, validate_motion_interval_times};

impl CurveWorkspace {
    pub(crate) fn paste_keys(
        &mut self,
        doc: &DocumentBuilder,
        track_id: String,
        target: MotionTrackTarget,
        offset: f64,
        captured: Vec<MotionPasteKey>,
    ) -> Result<(), Status> {
        if captured.is_empty() || !offset.is_finite() {
            return Err(error(
                "INVALID_SELECTION",
                "Expected captured motion keys and a finite time offset",
            ));
        }
        self.apply(doc, |clip| {
            let existing = clip.tracks.iter().position(|t| t.id == track_id);
            let shifted = |time: f32| (f64::from(time) + offset) as f32;
            let mut track = match existing {
                Some(i) if clip.tracks[i].target == target => clip.tracks[i].clone(),
                Some(_) => return Err(error("INCOMPATIBLE_MOTION_TARGET", &track_id)),
                None if matches!(
                    target,
                    MotionTrackTarget::Property {
                        key: zipzi_core::function::PropertyKey::Parameter { .. }
                    }
                ) =>
                {
                    MotionTrack {
                        before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                        id: track_id.clone(),
                        target,
                        initial: MotionKey {
                            id: captured[0].id.clone(),
                            time: shifted(captured[0].point.time),
                            value: captured[0].point.value,
                        },
                        segments: Default::default(),
                        fade_in: None,
                        fade_out: None,
                        extensions: Default::default(),
                    }
                }
                None => return Err(error("MISSING_MOTION_TRACK", &track_id)),
            };
            editable(&track)?;
            let mut keys: Vec<_> = if existing.is_some() {
                track.keys().cloned().collect()
            } else {
                vec![]
            };
            let mut previous: Option<MotionKey> = None;
            let mut intervals = BTreeMap::new();
            let mix = motion_mix(doc, clip);
            for captured in captured {
                let key = MotionKey {
                    id: captured.id,
                    time: shifted(captured.point.time),
                    value: captured.point.value,
                };
                time_in_clip(clip, key.time)?;
                value_in_track(doc, mix, &track, key.value)?;
                if let Some(prev) = &previous {
                    validate_motion_interval_times(prev.time, key.time)?;
                }
                if let Some(mut interval) = captured.incoming {
                    let start = previous.as_ref().ok_or_else(|| {
                        error(
                            "INVALID_MOTION_INTERVAL",
                            "First captured key has an incoming interval",
                        )
                    })?;
                    if interval.end.point() != captured.point {
                        return Err(error(
                            "INVALID_MOTION_INTERVAL",
                            "Captured endpoint differs from its interval",
                        ));
                    }
                    interval.end = key.clone();
                    if let MotionCurve::Bezier {
                        control1,
                        control2,
                        preset,
                    } = &mut interval.curve
                    {
                        if let Some(preset) = preset {
                            [*control1, *control2] = preset
                                .mapped_controls(start.point(), key.point())
                                .ok_or_else(|| {
                                    error("INVALID_MOTION_INTERVAL", "Invalid preset endpoints")
                                })?;
                        } else if clip.restricted_beziers {
                            (control1.time, control2.time) = thirds(start.time, key.time);
                        } else {
                            control1.time = shifted(control1.time);
                            control2.time = shifted(control2.time);
                        }
                    }
                    intervals.insert((start.id.clone(), key.id.clone()), interval);
                }
                keys.push(key.clone());
                previous = Some(key);
            }
            keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            rebuild_key_connections(&mut track, keys, &intervals)?;
            if let Some(i) = existing {
                clip.tracks[i] = track;
            } else {
                clip.push_curve_track(track);
            }
            Ok(())
        })
    }
}
