use super::*;
use std::sync::Arc;
use zipzi_core::document::{MotionClipView, MotionPoint};

fn frames(c: &MotionClipView) -> usize {
    (f64::from(c.duration) * f64::from(c.fps)).ceil() as usize
}

pub fn bake_workspace(doc: &DocumentState) -> usize {
    let scalar = doc.motion_order().iter().fold(0usize, |total, id| {
        let n = doc.function_applications(id).count();
        total.saturating_add(
            frames(doc.motion(id).unwrap())
                .saturating_add(1)
                .saturating_mul(n)
                .saturating_mul(4096),
        )
    });
    // Only one expanded pose clip and the encoded clips coexist. Include
    // dense bone keys, slot switches and geometry scratch for the longest clip.
    let longest = doc
        .motion_order()
        .iter()
        .filter_map(|id| doc.motion(id))
        .map(frames)
        .max()
        .unwrap_or(30)
        .saturating_add(1);
    let per_frame = doc
        .bone_order()
        .len()
        .saturating_mul(6 * 1024)
        .saturating_add(doc.mesh_order().len().saturating_mul(2048));
    scalar.max(longest.saturating_mul(per_frame))
}

// The motion evaluator applies scalar calls after direct keys, in application order.
// Keep all unrelated timelines and replace only the channels written by calls.
pub(super) fn motion(
    doc: &DocumentState,
    clip: &MotionClipView,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<MotionClipView, Status> {
    let fail = |why: &str| {
        Status::error(
            "FUNCTION_EXPORT_UNSUPPORTED",
            format!("{}: {why}", clip.name),
        )
    };
    let count = frames(clip);
    if !clip.fps.is_finite() || clip.fps <= 0. || count > 1_000_000 {
        return Err(fail("Invalid or excessive frame count"));
    }
    let mut result = clip.clone();
    let motion = result.skeletal.get_or_insert_with(|| SkeletalMotion {
        binding_name: clip.name.clone(),
        channels: Default::default(),
    });
    let tracks = &mut Arc::make_mut(&mut motion.channels).scalars;
    let mut baked: Vec<ScalarTrack> = Vec::new();
    let mut last_writer = HashMap::new();
    for app in doc.function_applications(&clip.id) {
        let (target, channel) = app
            .target
            .skeletal_channel()
            .ok_or_else(|| fail("Unsupported Function target"))?;
        last_writer.insert((target.as_str(), channel), app.id.as_str());
    }
    tracks.retain(|t| !last_writer.contains_key(&(t.target.as_str(), t.channel)));
    for track in tracks.iter_mut() {
        if !track.curve.segments.iter().any(|s| s.continuous) {
            continue;
        }
        let mut start = track.curve.initial;
        let mut output = Vec::new();
        for seg in track.curve.segments.iter() {
            if seg.continuous {
                for frame in ((start.time * clip.fps).floor() as usize).saturating_add(1)..=count {
                    let time = frame as f32 / clip.fps;
                    if time >= seg.end.time {
                        break;
                    }
                    if time <= start.time {
                        continue;
                    }
                    check()?;
                    let value =
                        zipzi_animation::skeletal::sample_scalar_curve(&track.curve, time, 0.);
                    output.push(ScalarSegment {
                        key_id: String::new(),
                        end: MotionPoint { time, value },
                        stepped: false,
                        interior: vec![],
                        spine_bezier: None,
                        continuous: false,
                    });
                }
                output.push(ScalarSegment {
                    spine_bezier: None,
                    continuous: false,
                    ..seg.clone()
                });
            } else {
                output.push(seg.clone());
            }
            start = seg.end;
        }
        track.curve.segments = Arc::new(output);
    }
    for frame in 0..=count {
        check()?;
        let time = if frame == count {
            clip.duration
        } else {
            frame as f32 / clip.fps
        };
        if frame < count && time >= clip.duration {
            continue;
        }
        let mut index = 0;
        for (app, sample) in doc.sample_motion_calls(&clip.id, time)? {
            let (target, channel) = app
                .target
                .skeletal_channel()
                .ok_or_else(|| fail("Unsupported Function target"))?;
            if last_writer[&(target.as_str(), channel)] != app.id {
                continue;
            }
            let value = sample
                .scalar()
                .filter(|v| v.is_finite())
                .ok_or_else(|| fail("Missing or invalid scalar sample"))?;
            let point = MotionPoint { time, value };
            if frame == 0 {
                baked.push(ScalarTrack {
                    id: app.id.clone(),
                    initial_key_id: String::new(),
                    target: target.clone(),
                    channel,
                    curve: ScalarCurve {
                        initial: point,
                        segments: Default::default(),
                    },
                });
            } else {
                let track = baked
                    .get_mut(index)
                    .filter(|t| t.id == app.id)
                    .ok_or_else(|| fail("Inconsistent Function sample"))?;
                Arc::make_mut(&mut track.curve.segments).push(ScalarSegment {
                    key_id: String::new(),
                    end: point,
                    stepped: false,
                    interior: vec![],
                    continuous: false,
                    spine_bezier: None,
                });
            }
            index += 1;
        }
        if index != last_writer.len() {
            return Err(fail("Incomplete Function sample"));
        }
    }
    tracks.extend(baked);
    Ok(result)
}
