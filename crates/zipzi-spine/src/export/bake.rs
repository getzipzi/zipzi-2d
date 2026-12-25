use super::*;
use std::sync::Arc;
use zipzi_core::document::{MotionClipView, MotionPoint};

pub(super) fn frames(c: &MotionClipView) -> usize {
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
    scalar
        .saturating_add(workspace::extra_baked_keys(doc))
        .max(longest.saturating_mul(per_frame))
}

fn continuous(curve: &NumericCurve) -> bool {
    curve.segments.iter().any(|s| s.continuous())
}

pub(super) fn needs_baking(ch: &SkeletalChannels) -> bool {
    ch.scalars.iter().any(|t| continuous(&t.curve))
        || ch.source_deforms.values().any(|track| {
            track
                .keys
                .iter()
                .any(|key| key.interpolation.as_ref().is_some_and(continuous))
        })
}

// Keep authored endpoints, ties and all non-continuous intervals intact. Sample
// inside each frame as well, including short intervals between two frame ticks.
fn bake_curve(
    curve: &mut NumericCurve,
    clip: &MotionClipView,
    restricted: bool,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<(), Status> {
    if !continuous(curve) {
        return Ok(());
    }
    let compiled =
        zipzi_animation::CompiledCurve::compile(curve.initial, &curve.segments, clip.fps);
    let mut start = curve.initial;
    for segment in Arc::make_mut(&mut curve.segments) {
        let end = segment.end.point();
        if segment.continuous() {
            let mut interior = Vec::new();
            let mut left = start;
            let sample = |time| {
                compiled
                    .sample(time, restricted)
                    .filter(|v| v.is_finite())
                    .map(|value| MotionPoint { time, value })
                    .ok_or_else(|| Status::error("INVALID_CURVE", "Non-finite baked sample"))
            };
            let first = ((start.time * clip.fps).floor() as usize).saturating_add(1);
            for tick in (first..=frames(clip))
                .map(|frame| frame as f32 / clip.fps)
                .take_while(|&t| t < end.time)
                .chain([end.time])
            {
                if tick <= left.time {
                    continue;
                }
                check()?;
                let right = if tick == end.time { end } else { sample(tick)? };
                // Compare against the prospective linear edge, with one bounded
                // refinement pass. This does not promise a global error bound.
                let tolerance = (end.value - start.value).abs().max(1.) * 1e-4;
                let prior = interior.len();
                let mut refine = false;
                for fraction in [0.25, 0.5, 0.75] {
                    let time = left.time + (tick - left.time) * fraction;
                    if time <= interior.last().map_or(left.time, |p: &MotionPoint| p.time)
                        || time >= tick
                    {
                        continue;
                    }
                    let point = sample(time)?;
                    let linear = left.value + (right.value - left.value) * fraction;
                    refine |= (point.value - linear).abs() > tolerance;
                    interior.push(point);
                }
                if !refine {
                    interior.truncate(prior);
                }
                if tick < end.time {
                    interior.push(right);
                }
                left = right;
            }
            segment.curve = zipzi_contract::document::MotionCurve::Sampled {
                interior,
                stepped: false,
            };
        }
        start = end;
    }
    Ok(())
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
    let channels = Arc::make_mut(&mut motion.channels);
    for track in channels.source_deforms.values_mut() {
        for key in track.keys.iter_mut() {
            if let Some(curve) = &mut key.interpolation {
                bake_curve(curve, clip, false, check)?;
            }
        }
    }
    let tracks = &mut channels.scalars;
    let mut baked: Vec<BoundChannel> = Vec::new();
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
        bake_curve(&mut track.curve, clip, clip.restricted_beziers, check)?;
    }
    if last_writer.is_empty() {
        return Ok(result);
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
                baked.push(BoundChannel {
                    before_first: zipzi_contract::function::BeforeFirst::Inactive,
                    id: app.id.clone(),
                    initial_key_id: String::new(),
                    target: target.clone(),
                    channel,
                    curve: NumericCurve {
                        initial: point,
                        segments: Default::default(),
                    },
                });
            } else {
                let track = baked
                    .get_mut(index)
                    .filter(|t| t.id == app.id)
                    .ok_or_else(|| fail("Inconsistent Function sample"))?;
                Arc::make_mut(&mut track.curve.segments).push(linear_key(point));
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

fn linear_key(point: MotionPoint) -> zipzi_core::document::MotionSegment {
    use zipzi_core::document::{MotionCurve, MotionKey, MotionSegment};
    MotionSegment::new(
        MotionKey {
            id: String::new(),
            time: point.time,
            value: point.value,
        },
        MotionCurve::Linear {},
    )
}
