//! Compile normalized 4.3 skeletal timelines against the imported setup.
use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Deserialize;
use zipzi_animation::skeletal::{AttachmentKey, BoneChannel, SkeletalClip, SkeletalEvent};
use zipzi_core::{document::MotionPoint, state::DocumentBuilder, PartId, Status};

use super::{regions::build_normalized_setup, regions::invalid, ResolvedRegion};
use zipzi_core::skeleton::{
    AttachmentTrack, BoundChannel, Channel, ConstraintKind, DeformKey, DrawOrderKey,
    LegacyInterval, NumericCurve, PhysicsResetKey, SkeletalChannels, SkeletalMotion, Skeleton,
    SliderSource,
};

#[derive(Deserialize)]
struct Source {
    skeleton: serde_json::Value,
    #[serde(default)]
    animations: BTreeMap<String, Clip>,
    #[serde(default)]
    events: HashMap<String, EventValues>,
}

type Timelines<K> = BTreeMap<String, Vec<K>>;
// Skin → slot → attachment → timeline name → keyframes.
type SkinAttachmentTimelines = BTreeMap<String, BTreeMap<String, Timelines<serde_json::Value>>>;

#[derive(Default, Deserialize)]
struct Clip {
    #[serde(default)]
    bones: BTreeMap<String, Timelines<NumericKey>>,
    #[serde(default)]
    slots: BTreeMap<String, Timelines<serde_json::Value>>,
    #[serde(default)]
    events: Vec<EventKey>,
    #[serde(default)]
    slider: BTreeMap<String, Timelines<serde_json::Map<String, serde_json::Value>>>,
    #[serde(default)]
    physics: BTreeMap<String, Timelines<serde_json::Map<String, serde_json::Value>>>,
    #[serde(default)]
    path: BTreeMap<String, Timelines<serde_json::Map<String, serde_json::Value>>>,
    #[serde(default)]
    ik: BTreeMap<String, Vec<serde_json::Map<String, serde_json::Value>>>,
    #[serde(default)]
    transform: BTreeMap<String, Vec<serde_json::Map<String, serde_json::Value>>>,
    #[serde(default, rename = "drawOrder")]
    draw_order: Vec<OrderKey>,
    #[serde(default)]
    attachments: BTreeMap<String, SkinAttachmentTimelines>,
    #[serde(flatten)]
    other: BTreeMap<String, serde::de::IgnoredAny>,
}

#[derive(Deserialize)]
struct OrderKey {
    #[serde(default)]
    time: f32,
    #[serde(default)]
    offsets: Vec<OrderOffset>,
}
#[derive(Deserialize)]
struct OrderOffset {
    slot: String,
    offset: i64,
}
#[derive(Deserialize)]
struct DeformSource {
    #[serde(default)]
    time: f32,
    #[serde(default)]
    offset: usize,
    #[serde(default)]
    vertices: Vec<f32>,
    curve: Option<Curve>,
}
#[derive(Deserialize)]
struct ColorKey {
    #[serde(default)]
    time: f32,
    color: Option<String>,
    light: Option<String>,
    dark: Option<String>,
    value: Option<f32>,
    curve: Option<Curve>,
}
fn order_key(rig: &Skeleton, k: OrderKey) -> Result<DrawOrderKey, Status> {
    if k.offsets.is_empty() {
        return Ok(DrawOrderKey {
            mesh_values: Default::default(),
            id: String::new(),
            time: k.time,
            values: BTreeMap::new(),
        });
    }
    let mut moved = vec![false; rig.slots.len()];
    let mut ranks = vec![None; rig.slots.len()];
    for o in k.offsets {
        let i = rig
            .slots
            .iter()
            .position(|s| s.name == o.slot)
            .ok_or_else(|| invalid("drawOrder", &o.slot))?;
        let j = i
            .checked_add_signed(
                o.offset
                    .try_into()
                    .map_err(|_| invalid("drawOrder", "invalid offset"))?,
            )
            .filter(|j| *j < ranks.len())
            .ok_or_else(|| invalid("drawOrder", "offset out of range"))?;
        if moved[i] || ranks[j].is_some() {
            return Err(invalid("drawOrder", "duplicate source or destination"));
        }
        moved[i] = true;
        ranks[j] = Some(i);
    }
    let mut others = (0..rig.slots.len()).filter(|i| !moved[*i]);
    Ok(DrawOrderKey {
        mesh_values: Default::default(),
        id: String::new(),
        time: k.time,
        values: ranks
            .into_iter()
            .enumerate()
            .map(|(rank, i)| {
                let slot =
                    &rig.slots[i.unwrap_or_else(|| others.next().expect("complete permutation"))];
                (slot.id.clone(), rank as i32)
            })
            .collect(),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NumericKey {
    #[serde(default)]
    time: f32,
    value: Option<f32>,
    x: Option<f32>,
    y: Option<f32>,
    curve: Option<Curve>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Curve {
    Mode(String),
    Handles(Vec<f32>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SlotKey {
    #[serde(default)]
    time: f32,
    name: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct EventValues {
    audio: Option<String>,
    volume: Option<f32>,
    balance: Option<f32>,
    int: Option<i32>,
    float: Option<f32>,
    string: Option<String>,
}

#[derive(Deserialize)]
struct EventKey {
    name: String,
    #[serde(default)]
    time: f32,
    #[serde(flatten)]
    values: EventValues,
}

fn unsupported(path: &str) -> Status {
    Status::error("UNSUPPORTED_SPINE_FEATURE", path)
}

fn channels(name: &str) -> Option<&'static [BoneChannel]> {
    use BoneChannel::*;
    Some(match name {
        "rotate" => &[Rotation],
        "translate" => &[X, Y],
        "translatex" => &[X],
        "translatey" => &[Y],
        "scale" => &[ScaleX, ScaleY],
        "scalex" => &[ScaleX],
        "scaley" => &[ScaleY],
        "shear" => &[ShearX, ShearY],
        "shearx" => &[ShearX],
        "sheary" => &[ShearY],
        _ => return None,
    })
}

fn numeric_curve(
    path: &str,
    keys: &[NumericKey],
    channels: &[BoneChannel],
    axis: usize,
    manual_slider_target: bool,
) -> Result<NumericCurve, Status> {
    let point = |key: &NumericKey| {
        let value = if channels.len() == 1 {
            if key.x.is_some() || key.y.is_some() {
                return Err(invalid(path, "expected a value key"));
            }
            key.value
        } else {
            if key.value.is_some() {
                return Err(invalid(path, "expected x/y key values"));
            }
            if axis == 0 {
                key.x
            } else {
                key.y
            }
        };
        let default = if matches!(channels[axis], BoneChannel::ScaleX | BoneChannel::ScaleY) {
            1.
        } else {
            0.
        };
        Ok(MotionPoint {
            time: key.time,
            value: value.unwrap_or(default),
        })
    };
    let keys = keys
        .iter()
        .map(|k| Ok((point(k)?, k.curve.as_ref())))
        .collect::<Result<Vec<_>, Status>>()?;
    // A manual slider can read negative time from setup, a timeline or another
    // slider. Native curves cannot represent the keys needed for those samples.
    let start = keys.iter().take_while(|(p, _)| p.time < 0.).count();
    if start > 0 && manual_slider_target {
        return Err(unsupported(&format!(
            "{path}: a manual slider can sample negative key times"
        )));
    }
    // For nonnegative playback only an ordered prefix ending at zero is redundant.
    let keys = if start > 0
        && keys.get(start).is_some_and(|(p, _)| p.time == 0.)
        && keys[..start].windows(2).all(|w| w[0].0.time <= w[1].0.time)
    {
        &keys[start..]
    } else {
        &keys[..]
    };
    compile_points(path, keys, channels.len(), axis)
}

fn compile_points(
    path: &str,
    keys: &[(MotionPoint, Option<&Curve>)],
    axes: usize,
    axis: usize,
) -> Result<NumericCurve, Status> {
    let initial = keys
        .first()
        .ok_or_else(|| invalid(path, "empty timeline"))?
        .0;
    let mut segments = Vec::new();
    for pair in keys.windows(2) {
        let end = pair[1].0;
        let mut segment = LegacyInterval {
            key_id: String::new(),
            end,
            stepped: false,
            continuous: false,
            spine_bezier: None,
            interior: vec![],
        };
        match pair[0].1 {
            None => {}
            Some(Curve::Mode(mode)) if mode == "stepped" => segment.stepped = true,
            Some(Curve::Mode(_)) => return Err(unsupported(path)),
            Some(Curve::Handles(h)) => {
                if h.len() != 4 * axes {
                    return Err(invalid(
                        path,
                        "expected two time/value controls per channel",
                    ));
                }
                let h = &h[axis * 4..];
                segment.spine_bezier = Some([
                    MotionPoint {
                        time: h[0],
                        value: h[1],
                    },
                    MotionPoint {
                        time: h[2],
                        value: h[3],
                    },
                ]);
            }
        }
        segments.push(segment.try_into().map_err(|why| invalid(path, why))?);
    }
    Ok(NumericCurve {
        initial,
        segments: segments.into(),
    })
}

/// Atomically import a setup and its FK clips. Each clip retains the frozen setup
/// used for binding. Region paths must resolve to assets already in the draft.
pub fn import_animation(
    builder: &mut DocumentBuilder,
    part_id: PartId,
    data: impl AsRef<[u8]>,
    regions: &HashMap<String, ResolvedRegion>,
) -> Result<BTreeMap<String, SkeletalClip>, Status> {
    import_animation_with_options(builder, part_id, data, regions, false)
}

/// Fold eligible single-mesh slots into bone children and retarget their stepped draw orders.
pub fn import_animation_with_options(
    builder: &mut DocumentBuilder,
    part_id: PartId,
    data: impl AsRef<[u8]>,
    regions: &HashMap<String, ResolvedRegion>,
    merge_single_mesh_slots: bool,
) -> Result<BTreeMap<String, SkeletalClip>, Status> {
    import_animation_with_region_visitor(
        builder,
        part_id,
        data,
        regions,
        merge_single_mesh_slots,
        |_, _, _| {},
    )
}

/// Reports each mesh ID with its setup region (None) and indexed sequence regions (Some).
/// The project importer uses these mappings to extract packed artwork after a successful import.
pub fn import_animation_with_region_visitor(
    builder: &mut DocumentBuilder,
    part_id: PartId,
    data: impl AsRef<[u8]>,
    regions: &HashMap<String, ResolvedRegion>,
    merge_single_mesh_slots: bool,
    mut visit: impl FnMut(&str, Option<usize>, &ResolvedRegion),
) -> Result<BTreeMap<String, SkeletalClip>, Status> {
    let normalized = super::compat::normalize_data(data.as_ref())?;
    let json = normalized.as_ref();
    let source: Source =
        serde_json::from_str(json).map_err(|e| invalid("animations", &e.to_string()))?;
    let definitions: BTreeMap<_, _> = source
        .animations
        .keys()
        .map(|name| (name.clone(), uuid::Uuid::new_v4().to_string()))
        .collect();
    let (mut draft, mut rig) =
        build_normalized_setup(builder, &part_id, json, regions, &definitions, &mut visit)?;
    let manual_slider_targets: HashSet<_> = rig
        .constraints
        .iter()
        .filter_map(|constraint| match constraint.kind {
            ConstraintKind::Slider {
                source: SliderSource::Manual,
                ..
            } => Some(constraint.target.as_str()),
            _ => None,
        })
        .collect();
    let fps = source
        .skeleton
        .get("fps")
        .and_then(|v| v.as_f64())
        .unwrap_or(30.) as f32;
    if !fps.is_finite() || fps <= 0. {
        return Err(invalid("skeleton.fps", "expected positive fps"));
    }
    let mut motions = Vec::new();
    for (name, clip) in source.animations {
        let path = format!("animations.{name}");
        let motion_id = &definitions[&name];
        let manual_slider_target = manual_slider_targets.contains(motion_id.as_str());
        if let Some(key) = clip.other.keys().next() {
            return Err(unsupported(&format!("{path}.{key}")));
        }
        let mut tracks = SkeletalChannels::default();
        for (name, groups) in clip.slider {
            for (kind, keys) in groups {
                constraint_tracks(
                    &rig,
                    &format!("slider.{kind}"),
                    BTreeMap::from([(name.clone(), keys)]),
                    &mut tracks,
                )?;
            }
        }
        for (id, groups) in clip.physics {
            for (kind, keys) in groups {
                let channel = if kind == "reset" {
                    None
                } else {
                    Some(
                        serde_json::from_value::<zipzi_core::skeleton::ConstraintChannel>(
                            serde_json::Value::String(kind.clone()),
                        )
                        .map_err(|_| unsupported(&kind))?,
                    )
                };
                let targets = rig.constraints.iter().filter(|c| {
                    matches!(c.kind, ConstraintKind::Physics(_))
                        && if id.is_empty() {
                            channel.is_none_or(|k| c.globals.contains(&k))
                        } else {
                            c.name == id
                        }
                });
                if !id.is_empty() && targets.clone().next().is_none() {
                    return Err(invalid("physics", &id));
                }
                for c in targets {
                    if let Some(ch) = channel {
                        let curves = keys
                            .iter()
                            .map(|k| {
                                k.get("curve")
                                    .map(|v| serde_json::from_value::<Curve>(v.clone()))
                                    .transpose()
                            })
                            .collect::<Result<Vec<_>, _>>()
                            .map_err(|e| invalid(&id, &e.to_string()))?;
                        let points = keys
                            .iter()
                            .zip(&curves)
                            .map(|(k, curve)| {
                                Ok((
                                    MotionPoint {
                                        time: super::constraints::number(k, "time", 0.)?,
                                        value: super::constraints::number(
                                            k,
                                            "value",
                                            if kind == "mix" { 1. } else { 0. },
                                        )?,
                                    },
                                    curve.as_ref(),
                                ))
                            })
                            .collect::<Result<Vec<_>, Status>>()?;
                        tracks.scalars.push(BoundChannel {
                            before_first: zipzi_contract::function::BeforeFirst::Inactive,
                            id: String::new(),
                            initial_key_id: String::new(),
                            target: c.id.clone(),
                            channel: Channel::Constraint(ch),
                            curve: compile_points(&id, &points, 1, 0)?,
                        });
                    } else {
                        let times = keys
                            .iter()
                            .map(|k| super::constraints::number(k, "time", 0.))
                            .collect::<Result<Vec<_>, _>>()?;
                        tracks
                            .physics_resets
                            .entry(c.id.clone())
                            .or_default()
                            .keys
                            .extend(times.into_iter().map(PhysicsResetKey::from));
                    }
                }
            }
        }
        for track in tracks.physics_resets.values_mut() {
            track.keys.sort_by(|a, b| a.time.total_cmp(&b.time));
            track.keys.dedup_by(|a, b| a.time == b.time);
        }
        for (id, groups) in clip.path {
            for (kind, keys) in groups {
                constraint_tracks(
                    &rig,
                    &format!("path.{kind}"),
                    BTreeMap::from([(id.clone(), keys)]),
                    &mut tracks,
                )?;
            }
        }
        constraint_tracks(&rig, "ik", clip.ik, &mut tracks)?;
        constraint_tracks(&rig, "transform", clip.transform, &mut tracks)?;
        for (bone, timelines) in clip.bones {
            let index = rig
                .bones
                .iter()
                .position(|b| b.name == bone)
                .ok_or_else(|| invalid(&path, &format!("unknown bone {bone}")))?;
            for (kind, keys) in timelines {
                let path = format!("{path}.bones.{bone}.{kind}");
                let targets = channels(&kind).ok_or_else(|| unsupported(&path))?;
                for (axis, &channel) in targets.iter().enumerate() {
                    tracks.scalars.push(BoundChannel {
                        before_first: zipzi_contract::function::BeforeFirst::Inactive,
                        id: String::new(),
                        initial_key_id: String::new(),
                        target: rig.bones[index].id.clone(),
                        channel: Channel::Bone(channel),
                        curve: numeric_curve(&path, &keys, targets, axis, manual_slider_target)?,
                    });
                }
            }
        }

        for (slot, timelines) in clip.slots {
            let slot = rig
                .slots
                .iter_mut()
                .find(|record| record.name == slot)
                .ok_or_else(|| invalid(&path, &format!("unknown slot {slot}")))?;
            for (kind, keys) in timelines {
                let path = format!("{path}.slots.{}.{kind}", slot.name);
                if kind != "attachment" {
                    tracks.scalars.extend(color_tracks(
                        &path,
                        &kind,
                        &slot.id,
                        slot.dark_color.is_some(),
                        keys,
                    )?);
                    continue;
                }
                let mut timeline = Vec::with_capacity(keys.len());
                for key in keys {
                    let key: SlotKey =
                        serde_json::from_value(key).map_err(|e| invalid(&path, &e.to_string()))?;
                    let id = key.name.filter(|name| !name.is_empty()).map(|name| {
                        if let Some(placeholder) = slot.placeholders.iter().find(|p| p.name == name)
                        {
                            return placeholder.id.clone();
                        }
                        // An unbound placeholder clears this slot until a skin supplies an attachment.
                        super::regions::add_placeholder(slot, name)
                    });
                    timeline.push(AttachmentKey {
                        id: String::new(),
                        time: key.time,
                        placeholder_id: id,
                    });
                }
                tracks.attachments.push(AttachmentTrack {
                    id: String::new(),
                    slot: slot.id.clone(),
                    keys: timeline,
                });
            }
        }
        tracks.draw_order.keys = clip
            .draw_order
            .into_iter()
            .map(|k| order_key(&rig, k))
            .collect::<Result<_, _>>()?;
        for (skin, slots) in clip.attachments {
            let skin = rig
                .skins
                .iter()
                .find(|s| s.name == skin)
                .ok_or_else(|| invalid(&path, &skin))?;
            for (s, entries) in slots {
                let slot = rig
                    .slots
                    .iter()
                    .find(|sl| sl.name == s)
                    .ok_or_else(|| invalid(&path, &s))?;
                for (key, timelines) in entries {
                    let p = slot
                        .placeholders
                        .iter()
                        .find(|p| p.name == key)
                        .ok_or_else(|| invalid(&path, &key))?;
                    let entry = skin
                        .entries
                        .iter()
                        .find(|e| e.placeholder_id == p.id && e.slot_id == slot.id)
                        .ok_or_else(|| invalid(&path, "missing skin attachment"))?;
                    for (kind, keys) in timelines {
                        if kind == "sequence" {
                            #[derive(Deserialize)]
                            struct Frame {
                                #[serde(default)]
                                time: f32,
                                #[serde(default)]
                                mode: zipzi_core::skeleton::SequenceMode,
                                #[serde(default)]
                                index: usize,
                                delay: Option<f32>,
                            }
                            let mut delay = 0.;
                            let mut frames = Vec::new();
                            for k in keys {
                                let k: Frame = serde_json::from_value(k)
                                    .map_err(|e| invalid(&path, &e.to_string()))?;
                                delay = k.delay.unwrap_or(delay);
                                frames.push(zipzi_core::skeleton::SequenceKey {
                                    id: String::new(),
                                    time: k.time,
                                    mode: k.mode,
                                    index: k.index,
                                    delay,
                                });
                            }
                            tracks
                                .sequences
                                .insert(entry.target_id.clone(), frames.into());
                            continue;
                        }
                        if kind != "deform" {
                            return Err(unsupported(&format!("{path}.attachments.{kind}")));
                        }
                        let keys = keys
                            .into_iter()
                            .map(serde_json::from_value::<DeformSource>)
                            .collect::<Result<Vec<_>, _>>()
                            .map_err(|e| invalid(&path, &e.to_string()))?;
                        let mut frames = Vec::with_capacity(keys.len());
                        let mut keys = keys.into_iter().peekable();
                        while let Some(k) = keys.next() {
                            let interpolation = match (k.curve.as_ref(), keys.peek()) {
                                (Some(c), Some(next)) => Some(compile_points(
                                    &path,
                                    &[
                                        (
                                            MotionPoint {
                                                time: k.time,
                                                value: 0.,
                                            },
                                            Some(c),
                                        ),
                                        (
                                            MotionPoint {
                                                time: next.time,
                                                value: 1.,
                                            },
                                            None,
                                        ),
                                    ],
                                    1,
                                    0,
                                )?),
                                _ => None,
                            };
                            frames.push(DeformKey {
                                id: String::new(),
                                time: k.time,
                                offset: k.offset,
                                values: k.vertices.into(),
                                interpolation,
                                vertex_offsets: None,
                                influence_offsets: None,
                            });
                        }
                        tracks
                            .source_deforms
                            .insert(entry.target_id.clone(), frames.into());
                    }
                }
            }
        }
        let mut events = Vec::with_capacity(clip.events.len());
        for key in clip.events {
            let base = source
                .events
                .get(&key.name)
                .ok_or_else(|| invalid(&path, &format!("unknown event {}", key.name)))?;
            events.push(
                SkeletalEvent {
                    time: key.time,
                    name: key.name,
                    audio: key.values.audio.or_else(|| base.audio.clone()),
                    volume: key.values.volume.or(base.volume),
                    balance: key.values.balance.or(base.balance),
                    int: key.values.int.or(base.int).unwrap_or_default(),
                    float: key.values.float.or(base.float).unwrap_or_default(),
                    string: key
                        .values
                        .string
                        .or_else(|| base.string.clone())
                        .unwrap_or_default(),
                }
                .into_motion_event(uuid::Uuid::new_v4().to_string(), false),
            );
        }
        let event_duration = events.iter().map(|event| event.time).fold(0., f32::max);
        let source_duration = tracks.duration().max(event_duration);
        let mut motion = zipzi_core::document::MotionClipView {
            id: motion_id.clone(),
            name: name.clone(),
            duration: if source_duration == 0. {
                1. / fps
            } else {
                source_duration
            },
            fps,
            looping: false,
            restricted_beziers: false,
            fade_in: Some(0.),
            fade_out: Some(0.),
            execution_order: Vec::new(),
            track_order: vec![],
            tracks: Default::default(),
            events: events.into(),
            extensions: Default::default(),
            meta_extensions: Default::default(),
            opaque_source_ids: None,
            opaque_source_content_hash: None,
            skeletal: Some(SkeletalMotion {
                binding_name: name.clone(),
                channels: tracks.into(),
            }),
        };
        if source_duration == 0. {
            motion.preserve_spine_zero_source_duration();
        }
        motions.push(motion);
    }
    if merge_single_mesh_slots {
        super::merge_slots::merge(&mut draft, &mut rig, &mut motions)?;
    }
    draft.admit_imported_skeleton(part_id, rig)?;
    for motion in motions {
        draft.create_authored_motion(motion)?;
    }
    let document = draft.preview()?;
    let result = definitions
        .into_iter()
        .map(|(name, id)| Ok((name, SkeletalClip::bind_motion(&document, &id)?)))
        .collect::<Result<_, Status>>()?;
    *builder = draft;
    Ok(result)
}

fn color_tracks(
    path: &str,
    kind: &str,
    id: &str,
    slot_has_dark: bool,
    keys: Vec<serde_json::Value>,
) -> Result<Vec<BoundChannel>, Status> {
    const RGBA: [Channel; 4] = [
        Channel::SlotRed,
        Channel::SlotGreen,
        Channel::SlotBlue,
        Channel::SlotAlpha,
    ];
    const RGBA2: [Channel; 7] = [
        Channel::SlotRed,
        Channel::SlotGreen,
        Channel::SlotBlue,
        Channel::SlotAlpha,
        Channel::SlotDarkRed,
        Channel::SlotDarkGreen,
        Channel::SlotDarkBlue,
    ];
    const RGB2: [Channel; 6] = [
        Channel::SlotRed,
        Channel::SlotGreen,
        Channel::SlotBlue,
        Channel::SlotDarkRed,
        Channel::SlotDarkGreen,
        Channel::SlotDarkBlue,
    ];
    let (channels, light_axes): (&[Channel], usize) = match kind {
        "rgba" => (&RGBA[..], 4),
        "rgb" => (&RGBA[..3], 3),
        "alpha" => (&RGBA[3..], 1),
        "rgba2" => (&RGBA2[..], 4),
        "rgb2" => (&RGB2[..], 3),
        _ => return Err(unsupported(path)),
    };
    let two_color = matches!(kind, "rgb2" | "rgba2");
    let keys = keys
        .into_iter()
        .map(serde_json::from_value::<ColorKey>)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| invalid(path, &e.to_string()))?;
    let emit_dark = two_color
        && (slot_has_dark
            || keys.iter().any(|k| {
                k.dark.as_deref().is_some_and(|d| d != "000000")
                    || matches!(&k.curve, Some(Curve::Handles(h)) if h.len() == channels.len() * 4
                        && h[light_axes * 4..]
                            .as_chunks::<4>()
                            .0
                            .iter()
                            .any(|[_, y1, _, y2]| *y1 != 0. || *y2 != 0.))
            }));
    let active_channels = if two_color && !emit_dark {
        &channels[..light_axes]
    } else {
        channels
    };
    active_channels
        .iter()
        .enumerate()
        .map(|(axis, &channel)| {
            let points = keys
                .iter()
                .map(|k| {
                    let v = if kind == "alpha" {
                        k.value.unwrap_or(0.)
                    } else {
                        let (hex, component, expected_len) = if two_color {
                            if axis < light_axes {
                                let default = if light_axes == 4 {
                                    "ffffffff"
                                } else {
                                    "ffffff"
                                };
                                (k.light.as_deref().unwrap_or(default), axis, 2 * light_axes)
                            } else {
                                (k.dark.as_deref().unwrap_or("000000"), axis - light_axes, 6)
                            }
                        } else {
                            let color = k
                                .color
                                .as_deref()
                                .ok_or_else(|| invalid(path, "missing color"))?;
                            (color, axis, 2 * channels.len())
                        };
                        if !hex.is_ascii() || hex.len() != expected_len {
                            return Err(invalid(path, "invalid color length"));
                        }
                        u8::from_str_radix(&hex[component * 2..component * 2 + 2], 16)
                            .map_err(|_| invalid(path, "invalid hex color"))?
                            as f32
                            / 255.
                    };
                    Ok((
                        MotionPoint {
                            time: k.time,
                            value: v,
                        },
                        k.curve.as_ref(),
                    ))
                })
                .collect::<Result<Vec<_>, Status>>()?;
            Ok(BoundChannel {
                before_first: zipzi_contract::function::BeforeFirst::Inactive,
                id: String::new(),
                initial_key_id: String::new(),
                target: id.to_owned(),
                channel,
                curve: compile_points(path, &points, channels.len(), axis)?,
            })
        })
        .collect()
}

fn constraint_tracks(
    rig: &Skeleton,
    kind: &str,
    timelines: BTreeMap<String, Vec<serde_json::Map<String, serde_json::Value>>>,
    out: &mut SkeletalChannels,
) -> Result<(), Status> {
    use zipzi_core::skeleton::ConstraintChannel as C;
    for (name, keys) in timelines {
        let group = kind.split('.').next().unwrap_or(kind);
        let c = super::constraints::find_named(rig, group, &name)
            .ok_or_else(|| invalid(kind, &name))?;
        let channels: &[(C, &str, f32)] = match kind {
            "slider.time" => &[(C::Time, "value", 1.)],
            "slider.mix" => &[(C::Mix, "value", 1.)],
            "path.position" => &[(C::Position, "value", 0.)],
            "path.spacing" => &[(C::Spacing, "value", 0.)],
            "path.mix" => &[
                (C::MixRotate, "mixRotate", 1.),
                (C::MixX, "mixX", 1.),
                (C::MixY, "mixY", 1.),
            ],
            "ik" => &[
                (C::Mix, "mix", 1.),
                (C::Softness, "softness", 0.),
                (C::BendPositive, "bendPositive", 1.),
                (C::Compress, "compress", 0.),
                (C::Stretch, "stretch", 0.),
            ],
            "transform" => &[
                (C::MixRotate, "mixRotate", 1.),
                (C::MixX, "mixX", 1.),
                (C::MixY, "mixY", 1.),
                (C::MixScaleX, "mixScaleX", 1.),
                (C::MixScaleY, "mixScaleY", 1.),
                (C::MixShearY, "mixShearY", 1.),
            ],
            _ => return Err(unsupported(kind)),
        };
        let axes = if kind == "ik" { 2 } else { channels.len() };
        let stepped = Curve::Mode("stepped".into());
        let curves = keys
            .iter()
            .map(|k| {
                k.get("curve")
                    .map(|v| serde_json::from_value::<Curve>(v.clone()))
                    .transpose()
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| invalid(&name, &e.to_string()))?;
        for (i, &(ch, key, default)) in channels.iter().enumerate() {
            let points = keys
                .iter()
                .zip(&curves)
                .map(|(k, curve)| {
                    let fallback = match ch {
                        C::MixY => super::constraints::number(k, "mixX", default)?,
                        C::MixScaleY => super::constraints::number(k, "mixScaleX", default)?,
                        _ => default,
                    };
                    Ok((
                        MotionPoint {
                            time: super::constraints::number(k, "time", 0.)?,
                            value: super::constraints::number(k, key, fallback)?,
                        },
                        if i >= axes {
                            Some(&stepped)
                        } else {
                            curve.as_ref()
                        },
                    ))
                })
                .collect::<Result<Vec<_>, Status>>()?;
            out.scalars.push(BoundChannel {
                before_first: zipzi_contract::function::BeforeFirst::Inactive,
                id: String::new(),
                initial_key_id: String::new(),
                target: c.id.clone(),
                channel: Channel::Constraint(ch),
                curve: compile_points(&name, &points, axes, i)?,
            });
        }
    }
    Ok(())
}
