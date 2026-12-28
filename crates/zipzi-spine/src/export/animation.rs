use super::*;
use zipzi_animation::skeletal::{BoundDeform, BoundSource};
use zipzi_core::document::MotionClipView;

fn times(mut values: Vec<f32>) -> Vec<f32> {
    values.sort_by(f32::total_cmp);
    values.dedup();
    values
}
fn curve(segment: &zipzi_contract::document::MotionSegment) -> Option<Value> {
    if segment.stepped() {
        Some(json!("stepped"))
    } else {
        segment
            .handles()
            .map(|[a, b]| json!([a.time, a.value, b.time, b.value]))
    }
}
// With original controls the native evaluator regenerates the Spine samples.
pub(super) fn legacy_samples(
    segment: &zipzi_contract::document::MotionSegment,
) -> &[zipzi_core::document::MotionPoint] {
    if segment.stepped() || segment.handles().is_some() {
        &[]
    } else {
        segment.interior()
    }
}
fn continuous_curve(id: &str, index: usize, name: &str, start: f32, end: f32) -> EncodeError {
    let mut error =
        problem(id, &format!("{name} at {start}..{end} requires baking")).at_segment(index);
    error.suggestion = Some("Enable Spine baking for both preflight and export (use bake=True in Python). Restricting handle times still leaves a continuous curve.");
    error
}

pub(super) fn bone_timeline(ch: BoneChannel) -> Option<&'static str> {
    Some(match ch {
        BoneChannel::X => "translatex",
        BoneChannel::Y => "translatey",
        BoneChannel::Rotation => "rotate",
        BoneChannel::ScaleX => "scalex",
        BoneChannel::ScaleY => "scaley",
        BoneChannel::ShearX => "shearx",
        BoneChannel::ShearY => "sheary",
        _ => return None,
    })
}

fn scalar(t: &BoundChannel) -> Result<Value, EncodeError> {
    let mut point = t.curve.initial;
    let mut keys = Vec::new();
    for (i, s) in t.curve.segments.iter().enumerate() {
        if !s.has_basic_interpolation() && !s.continuous() {
            return Err(problem(
                &t.id,
                "Spine cannot represent this motion interpolation or frame step",
            )
            .at_segment(i));
        }
        if s.continuous() {
            return Err(continuous_curve(
                &t.id,
                i,
                "Continuous Bezier",
                point.time,
                s.end.time,
            ));
        }
        let mut key = json!({"time":point.time,"value":point.value});
        if let Some(c) = curve(s) {
            key["curve"] = c;
        }
        keys.push(key);
        if !s.interior().is_empty() && s.handles().is_none() && !s.stepped() {
            let mut prior = point.time;
            for p in s.interior() {
                if p.time <= prior || p.time >= s.end.time {
                    return Err(problem(&t.id, "Legacy curve samples reverse time").at_segment(i));
                }
                keys.push(json!({"time":p.time,"value":p.value}));
                prior = p.time;
            }
        }
        point = s.end.point();
    }
    keys.push(json!({"time":point.time,"value":point.value}));
    Ok(json!(keys))
}

struct Component<'a> {
    name: &'a str,
    track: Option<&'a BoundChannel>,
    setup: f32,
    discrete: bool,
}
#[derive(Clone, Copy)]
enum GroupKind {
    Fields,
    Rgba,
    Rgba2,
}

/// Spine stores one key grid for all components of a constraint or color.
fn grouped(
    id: &str,
    components: &[Component<'_>],
    kind: GroupKind,
    fps: f32,
) -> Result<Value, EncodeError> {
    let grid = times(
        components
            .iter()
            .filter_map(|c| c.track)
            .flat_map(|t| {
                std::iter::once(t.curve.initial.time).chain(
                    t.curve
                        .segments
                        .iter()
                        .flat_map(|s| legacy_samples(s).iter().map(|p| p.time).chain([s.end.time])),
                )
            })
            .collect(),
    );
    let compiled: Vec<_> = components
        .iter()
        .map(|c| {
            c.track
                .map(|t| zipzi_animation::CompiledCurve::from_channel(t, fps))
        })
        .collect();
    let mut keys = Vec::new();
    for (i, &time) in grid.iter().enumerate() {
        let mut key = json!({"time":time});
        let mut handles = Vec::new();
        let mut step = false;
        let mut moving = false;
        let mut bezier = false;
        let mut rgba = [1.; 4];
        let mut dark = [0.; 3];
        for (axis, c) in components.iter().enumerate() {
            let sample = |at| {
                compiled[axis]
                    .as_ref()
                    .and_then(|t| t.sample(at, false))
                    .unwrap_or(c.setup)
            };
            let value = sample(time);
            match kind {
                GroupKind::Rgba => rgba[axis] = value,
                GroupKind::Rgba2 => {
                    if axis < 4 {
                        rgba[axis] = value;
                    } else {
                        dark[axis - 4] = value;
                    }
                }
                GroupKind::Fields => {
                    key[c.name] = if c.discrete {
                        json!(value != 0.)
                    } else {
                        json!(value)
                    };
                }
            }
            let Some(&end) = grid.get(i + 1) else {
                continue;
            };
            if c.discrete {
                continue;
            }
            let to = sample(end);
            if let Some(t) = c.track {
                let n = t.curve.segments.partition_point(|s| s.end.time <= time);
                if time < t.curve.initial.time {
                    step |= to != value;
                } else if let Some(s) = t.curve.segments.get(n) {
                    if s.continuous() {
                        return Err(continuous_curve(&t.id, n, "Continuous Bezier", time, end));
                    }
                    if let Some([a, b]) = s.handles() {
                        let start = if n == 0 {
                            t.curve.initial.time
                        } else {
                            t.curve.segments[n - 1].end.time
                        };
                        if start != time || s.end.time != end {
                            return Err(problem(
                                &t.id,
                                "Bezier component spans incompatible key grids",
                            )
                            .at_segment(n));
                        }
                        handles.extend([a.time, a.value, b.time, b.value]);
                        bezier = true;
                        moving = true;
                        continue;
                    }
                    if s.stepped() {
                        step |= value != to;
                    } else {
                        moving |= value != to;
                    }
                }
            }
            handles.extend([
                time + (end - time) / 3.,
                value + (to - value) / 3.,
                end - (end - time) / 3.,
                to - (to - value) / 3.,
            ]);
        }
        match kind {
            GroupKind::Rgba => {
                key["color"] = json!(color(rgba, id)?);
            }
            GroupKind::Rgba2 => {
                key["light"] = json!(color(rgba, id)?);
                key["dark"] = json!(color_rgb(dark, id)?);
            }
            GroupKind::Fields => {}
        }
        if step && moving {
            return Err(problem(
                id,
                &format!(
                    "Continuous and stepped components disagree over {time}..{}",
                    grid[i + 1]
                ),
            ));
        }
        if step {
            key["curve"] = json!("stepped");
        } else if bezier {
            key["curve"] = json!(handles);
        }
        keys.push(key);
    }
    Ok(json!(keys))
}

fn constraint_tracks(
    c: &RigConstraint,
    tracks: &[&BoundChannel],
    fps: f32,
    out: &mut Value,
) -> Result<(), EncodeError> {
    use ConstraintChannel::*;
    let kind = constraints::kind(&c.kind);
    let mut emit =
        |key: &str, channels: &[(ConstraintChannel, &str, f32, bool)]| -> Result<(), EncodeError> {
            let fields: Vec<_> = channels
                .iter()
                .map(|&(ch, name, base, discrete)| Component {
                    name,
                    discrete,
                    setup: c.setup.get(&ch).copied().unwrap_or(base),
                    track: tracks
                        .iter()
                        .copied()
                        .find(|t| t.channel == Channel::Constraint(ch)),
                })
                .collect();
            if fields.iter().any(|c| c.track.is_some()) {
                let dest = &mut out[kind][&c.name];
                let keys = grouped(&c.id, &fields, GroupKind::Fields, fps)?;
                if key.is_empty() {
                    *dest = keys;
                } else {
                    dest[key] = keys;
                }
            }
            Ok(())
        };
    match &c.kind {
        ConstraintKind::Function { .. } => {
            return Err(problem(
                &c.id,
                "Ordered Function steps cannot be exported to Spine",
            ))
        }
        ConstraintKind::Slider { .. } | ConstraintKind::Physics(_) => {
            for t in tracks {
                let Channel::Constraint(ch) = t.channel else {
                    unreachable!()
                };
                out[kind][&c.name][constraints::field(ch)] = scalar(t)?;
            }
        }
        ConstraintKind::Path { .. } => {
            emit("position", &[(Position, "value", 0., false)])?;
            emit("spacing", &[(Spacing, "value", 0., false)])?;
            emit(
                "mix",
                &[
                    (MixRotate, "mixRotate", 1., false),
                    (MixX, "mixX", 1., false),
                    (MixY, "mixY", 1., false),
                ],
            )?;
        }
        ConstraintKind::Ik { .. } => emit(
            "",
            &[
                (Mix, "mix", 1., false),
                (Softness, "softness", 0., false),
                (BendPositive, "bendPositive", 1., true),
                (Compress, "compress", 0., true),
                (Stretch, "stretch", 0., true),
            ],
        )?,
        ConstraintKind::Transform { .. } => emit(
            "",
            &[
                (MixRotate, "mixRotate", 1., false),
                (MixX, "mixX", 1., false),
                (MixY, "mixY", 1., false),
                (MixScaleX, "mixScaleX", 1., false),
                (MixScaleY, "mixScaleY", 1., false),
                (MixShearY, "mixShearY", 1., false),
            ],
        )?,
    }
    Ok(())
}

fn deforms(
    map: &Mapping<'_>,
    id: &str,
    ch: &SkeletalChannels,
    out: &mut Value,
) -> Result<(), EncodeError> {
    let authored = ch.deforms.get(id).map_or(&[][..], |t| t.keys.as_slice());
    let source_id = map
        .doc
        .slot_member(id)
        .map_or(id, |(_, member)| member.deform_source());
    let source = ch
        .source_deforms
        .get(source_id)
        .map_or(&[][..], |t| t.keys.as_slice());
    let mut anchors: Vec<_> = authored.iter().chain(source).map(|k| k.time).collect();
    for key in source {
        if let Some(curve) = &key.interpolation {
            let mut previous = curve.initial.time;
            for (i, segment) in curve.segments.iter().enumerate() {
                if segment.continuous() {
                    return Err(continuous_curve(
                        &ch.source_deforms[source_id].id,
                        i,
                        "Continuous deform Bezier",
                        previous,
                        segment.end.time,
                    ));
                }
                for point in legacy_samples(segment) {
                    if point.time <= previous || point.time >= segment.end.time {
                        return Err(problem(id, "Legacy deform samples reverse time"));
                    }
                    anchors.push(point.time);
                    previous = point.time;
                }
                anchors.push(segment.end.time);
                previous = segment.end.time;
            }
        }
    }
    let grid = times(anchors);
    if grid.is_empty() {
        return Ok(());
    }
    let mesh = map.doc.mesh(id);
    let bound = mesh.map(BoundDeform::bind);
    let (ids, skinning, orders) = if let Some(m) = mesh {
        (
            &m.vertex_ids,
            m.skinning.as_deref(),
            map.layouts[id]
                .iter()
                .map(|l| l.order.clone())
                .collect::<Vec<_>>(),
        )
    } else {
        let s = map
            .doc
            .control_shape(id)
            .ok_or_else(|| problem(id, "Missing deform shape"))?;
        (
            &s.vertex_ids,
            s.skinning.as_ref(),
            vec![(0..s.vertices.len()).collect()],
        )
    };
    let weights_by_id: HashMap<_, _> = skinning
        .into_iter()
        .flat_map(|s| &s.vertices)
        .map(|v| (v.vertex_id, v.influences.as_slice()))
        .collect();
    let mut size = 0;
    let starts: Vec<_> = ids
        .iter()
        .map(|id| {
            let start = size;
            size += weights_by_id.get(id).map_or(1, |inf| inf.len());
            start
        })
        .collect();
    let island_slots: Vec<Vec<Vec<(usize, f64)>>> = orders
        .iter()
        .map(|order| {
            if skinning.is_some() {
                order
                    .iter()
                    .flat_map(|&i| {
                        let base = starts[i];
                        geometry::consolidate_vertex_influences(weights_by_id[&ids[i]])
                            .into_iter()
                            .map(move |inf| {
                                inf.sources
                                    .into_iter()
                                    .map(|(j, w)| (base + j, w))
                                    .collect()
                            })
                    })
                    .collect()
            } else {
                order.iter().map(|&i| vec![(i, 1.)]).collect()
            }
        })
        .collect();
    let bound_source = ch
        .source_deforms
        .get(source_id)
        .map(|track| BoundSource::bind(&track.keys))
        .transpose()?;
    let mut island_keys = vec![Vec::new(); orders.len()];
    for (i, &time) in grid.iter().enumerate() {
        let mut values = bound_source
            .as_ref()
            .map(|bound| bound.sample(time, size))
            .transpose()?
            .flatten()
            .unwrap_or_else(|| vec![0.; size * 2]);
        let authored_at = |t| bound.as_ref().and_then(|b| b.sample(authored, t));
        if let Some(add) = authored_at(time) {
            for (v, a) in values.iter_mut().zip(add) {
                *v += a;
            }
        }
        let mut key = json!({"time":time});
        let next = grid.get(i + 1).copied();
        if let Some(end) = next {
            let n = source.partition_point(|k| k.time <= time);
            let conflict = || {
                problem(id,&format!("Deform tracks {:?} and {:?} require different interpolation over {time}..{end}",ch.deforms.get(id).map(|t|&t.id),ch.source_deforms.get(source_id).map(|t|&t.id)))
            };
            if n == 0
                && source
                    .first()
                    .is_some_and(|k| k.time == end && k.values.iter().any(|v| *v != 0.))
                || authored.first().is_some_and(|k| {
                    k.time == end && authored_at(end).is_some_and(|a| a.iter().any(|v| *v != 0.))
                })
            {
                return Err(conflict());
            }
            if n > 0 && n < source.len() {
                let k = &source[n - 1];
                if let Some(c) = &k.interpolation {
                    let index = c.segments.partition_point(|s| s.end.time <= time);
                    let segment = c.segments.get(index).ok_or_else(conflict)?;
                    if c.initial.value != 0. || c.segments.last().unwrap().end.value != 1. {
                        return Err(conflict());
                    }
                    if segment.stepped() {
                        if segment.end.time == end {
                            if authored_at(time) != authored_at(end) {
                                return Err(conflict());
                            }
                            key["curve"] = json!("stepped");
                        }
                    } else if let Some(controls) = curve(segment) {
                        if c.segments.len() != 1
                            || time != k.time
                            || end != source[n].time
                            || authored_at(time) != authored_at(end)
                        {
                            return Err(conflict());
                        }
                        key["curve"] = controls;
                    }
                }
            }
        }
        for (export_slots, keys) in island_slots.iter().zip(&mut island_keys) {
            let values: Vec<_> = export_slots
                .iter()
                .flat_map(|sources| {
                    if let &[(slot, 1.)] = sources.as_slice() {
                        [values[slot * 2], values[slot * 2 + 1]]
                    } else {
                        let mut xy = [0.; 2];
                        for &(slot, weight) in sources {
                            xy[0] += f64::from(values[slot * 2]) * weight;
                            xy[1] += f64::from(values[slot * 2 + 1]) * weight;
                        }
                        [xy[0] as f32, xy[1] as f32]
                    }
                })
                .collect();
            let mut island_key = key.clone();
            if let Some(start) = values.iter().position(|v| *v != 0.) {
                let end = values.iter().rposition(|v| *v != 0.).unwrap() + 1;
                island_key["offset"] = json!(start);
                island_key["vertices"] = json!(&values[start..end]);
            }
            keys.push(island_key);
        }
    }
    let dest = map
        .destinations
        .get(id)
        .ok_or_else(|| problem(id, "Deform has no mapped skin attachment"))?;
    for (skin, slot, name, island) in dest {
        out["attachments"][skin][slot][name]["deform"] = json!(island_keys[*island]);
    }
    Ok(())
}

/// Duplicate a final continuous key so the runtime retains the native hold.
fn extend_held_timeline(out: &mut Value, duration: f32) -> bool {
    fn extend(value: &mut Value, duration: f32) -> bool {
        match value {
            Value::Array(keys) => {
                let Some(mut key) = keys.last().cloned() else {
                    return false;
                };
                key["time"] = json!(duration);
                keys.push(key);
                true
            }
            Value::Object(map) => map.values_mut().any(|v| extend(v, duration)),
            _ => false,
        }
    }
    for section in ["bones", "attachments", "ik", "path", "transform"] {
        if out.get_mut(section).is_some_and(|v| extend(v, duration)) {
            return true;
        }
    }
    for (section, discrete) in [("slots", "attachment"), ("physics", "reset")] {
        if let Some(targets) = out.get_mut(section).and_then(Value::as_object_mut) {
            for target in targets.values_mut().filter_map(Value::as_object_mut) {
                if target
                    .iter_mut()
                    .any(|(name, v)| name != discrete && extend(v, duration))
                {
                    return true;
                }
            }
        }
    }
    false
}

fn clip(
    map: &Mapping<'_>,
    clip: &MotionClipView,
    events: &mut Value,
    timing_bone: &str,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<Value, EncodeError> {
    let mut out = json!({});
    let mut last = 0f32;
    if let Some(motion) = &clip.skeletal {
        let ch = &motion.channels;
        if let Some((id, track)) = ch.warps.first_key_value() {
            return Err(problem(
                &track.id,
                &format!("Warp control points on {id} cannot be represented in Spine"),
            ));
        }
        last = ch.duration();
        let mut constraints = BTreeMap::<_, Vec<_>>::new();
        let mut slots = BTreeMap::<_, Vec<_>>::new();
        let early: BTreeMap<_, _> = ch
            .scalars
            .iter()
            .filter(|t| {
                t.before_first == zipzi_contract::function::BeforeFirst::Evaluate
                    && t.curve.initial.time > 0.
            })
            .map(|t| {
                // Spine skips channels until the first key. Add a constant edge
                // for authored tracks that contribute from the start of the clip.
                let mut active = t.clone();
                let first = active.curve.initial;
                active.curve.initial.time = 0.;
                std::sync::Arc::make_mut(&mut active.curve.segments).insert(
                    0,
                    zipzi_contract::document::MotionSegment::new(
                        zipzi_contract::document::MotionKey {
                            id: String::new(),
                            time: first.time,
                            value: first.value,
                        },
                        zipzi_contract::document::MotionCurve::Linear {},
                    ),
                );
                (&t.id, active)
            })
            .collect();
        for t in &ch.scalars {
            check()?;
            let t = early.get(&t.id).unwrap_or(t);
            match t.channel {
                Channel::Bone(ch) => {
                    let key = bone_timeline(ch).ok_or_else(|| {
                        problem(&t.id, &format!("Unsupported bone channel {ch:?}"))
                    })?;
                    out["bones"][&map.doc.bone(&t.target).unwrap().name][key] = scalar(t)?;
                }
                Channel::Constraint(_) => constraints.entry(&t.target).or_default().push(t),
                _ => slots.entry(&t.target).or_default().push(t),
            }
        }
        for (id, tracks) in constraints {
            constraint_tracks(
                map.doc.skeletal_constraint(id).unwrap(),
                &tracks,
                clip.fps,
                &mut out,
            )?;
        }
        for (id, tracks) in slots {
            let s = map.doc.slot(id).unwrap();
            if tracks.len() == 1 && tracks[0].channel == Channel::SlotAlpha {
                out["slots"][&s.name]["alpha"] = scalar(tracks[0])?;
                continue;
            }
            let has_dark = tracks.iter().any(|t| {
                matches!(
                    t.channel,
                    Channel::SlotDarkRed | Channel::SlotDarkGreen | Channel::SlotDarkBlue
                )
            });
            let mut fields: Vec<_> = [
                Channel::SlotRed,
                Channel::SlotGreen,
                Channel::SlotBlue,
                Channel::SlotAlpha,
            ]
            .iter()
            .enumerate()
            .map(|(i, c)| Component {
                name: "",
                discrete: false,
                setup: s.color[i],
                track: tracks.iter().copied().find(|t| t.channel == *c),
            })
            .collect();
            if has_dark {
                let dark_setup = s.dark_color.unwrap_or([0.; 3]);
                fields.extend(
                    [
                        Channel::SlotDarkRed,
                        Channel::SlotDarkGreen,
                        Channel::SlotDarkBlue,
                    ]
                    .iter()
                    .enumerate()
                    .map(|(i, c)| Component {
                        name: "",
                        discrete: false,
                        setup: dark_setup[i],
                        track: tracks.iter().copied().find(|t| t.channel == *c),
                    }),
                );
                out["slots"][&s.name]["rgba2"] = grouped(id, &fields, GroupKind::Rgba2, clip.fps)?;
            } else {
                out["slots"][&s.name]["rgba"] = grouped(id, &fields, GroupKind::Rgba, clip.fps)?;
            }
        }
        for t in ch.attachments.iter().filter(|t| !t.keys.is_empty()) {
            let s = map.doc.slot(&t.slot).unwrap();
            out["slots"][&s.name]["attachment"]=json!(t.keys.iter().map(|k|json!({"time":k.time,"name":k.placeholder_id.as_deref().map(|id|placeholder(s,id))})).collect::<Vec<_>>());
        }
        for slot in map.doc.slot_order() {
            let names = &map.slots[slot];
            if names.len() == 1 {
                continue;
            }
            if let Some(tracks) = out.get("slots").and_then(|s| s.get(&names[0])).cloned() {
                for name in &names[1..] {
                    let mut copy = tracks.clone();
                    if let Some(keys) = copy.get_mut("attachment").and_then(Value::as_array_mut) {
                        for key in keys {
                            if key["name"].as_str().is_some_and(|k| {
                                !map.island_placeholders
                                    .get(name)
                                    .is_some_and(|allowed| allowed.contains(k))
                            }) {
                                key["name"] = Value::Null;
                            }
                        }
                    }
                    out["slots"][name] = copy;
                }
            }
        }
        for (id, t) in ch.physics_resets.iter().filter(|(_, t)| !t.keys.is_empty()) {
            out["physics"][&map.doc.skeletal_constraint(id).unwrap().name]["reset"] = json!(t
                .keys
                .iter()
                .map(|k| json!({"time":k.time}))
                .collect::<Vec<_>>());
        }
        let mut orders = Vec::new();
        for k in &ch.draw_order.keys {
            check()?;
            let order = map.order(Some(k))?;
            let ranks: HashMap<_, _> = order
                .iter()
                .enumerate()
                .map(|(i, id)| (id, i as i64))
                .collect();
            let offsets: Vec<_> = map
                .setup
                .iter()
                .enumerate()
                .filter_map(|(i, id)| {
                    let offset = ranks[id] - i as i64;
                    (offset != 0).then(|| json!({"slot":id,"offset":offset}))
                })
                .collect();
            orders.push(json!({"time":k.time,"offsets":offsets}));
        }
        if !orders.is_empty() {
            out["drawOrder"] = json!(orders);
        }
        let mut deform_targets = ch
            .deforms
            .keys()
            .chain(ch.source_deforms.keys())
            .map(String::as_str)
            .collect::<std::collections::BTreeSet<_>>();
        for id in map.destinations.keys() {
            if map.doc.slot_member(id).is_some_and(|(_, member)| {
                member
                    .timeline_source()
                    .is_some_and(|source| ch.source_deforms.contains_key(source))
            }) {
                deform_targets.insert(id);
            }
        }
        for id in deform_targets {
            check()?;
            deforms(map, id, ch, &mut out)?;
        }
        for t in ch.sequences.values() {
            if !t.keys.is_empty() {
                return Err(problem(&t.id, "Sequence timeline needs sequence images"));
            }
        }
    }
    write_events(clip, events, &mut out, &mut last, check)?;
    let duration = if clip.looping {
        clip.duration + 1. / clip.fps
    } else if last == 0. && clip.duration == 1. / clip.fps && clip.spine_zero_source_duration() {
        0.
    } else {
        clip.duration
    };
    if !duration.is_finite() || last > duration {
        return Err(problem(
            &clip.id,
            "Final Spine key exceeds the playback period",
        ));
    }
    if last < duration && !extend_held_timeline(&mut out, duration) {
        // An event, attachment switch, or reset must not fire again to mark the end.
        out["bones"][timing_bone]["translatex"] = json!([{"time":duration,"value":0}]);
    }
    Ok(out)
}
pub(super) fn encode(
    map: &Mapping<'_>,
    bake: bool,
    data: &mut Value,
    issues: &mut Vec<SpineIssue>,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<Vec<Value>, EncodeError> {
    let mut playback = Vec::new();
    let mut events = json!({});
    let mut timing_bone = format!("timing-{}", map.doc.id());
    let bones = data["bones"].as_array().unwrap();
    let names: HashSet<_> = bones.iter().filter_map(|b| b["name"].as_str()).collect();
    while names.contains(timing_bone.as_str()) {
        timing_bone.push('_');
    }
    let mut needs_timing_bone = false;
    // Inspection reports each unsupported track, including multiple tracks in a clip.
    // Keep validating the other clips without a second, generic encoder failure.
    let unsupported: HashSet<_> = issues
        .iter()
        .filter(|i| matches!(i.code, "SPINE_BONE_CHANNEL" | "SPINE_WARP_CHANNEL"))
        .filter_map(|i| i.clip_id.clone())
        .collect();
    for id in map.doc.motion_order() {
        if unsupported.contains(id) {
            continue;
        }
        check()?;
        let c = map.doc.motion(id).unwrap();
        let result = (|| {
            let baked;
            let c = if bake
                && (map.doc.function_applications(id).next().is_some()
                    || c.skeletal
                        .as_ref()
                        .is_some_and(|m| super::bake::needs_baking(&m.channels)))
            {
                baked = super::bake::motion(map.doc, c, check)?;
                &baked
            } else {
                c
            };
            clip(map, c, &mut events, &timing_bone, check)
        })();
        match result {
            Ok(encoded) => {
                needs_timing_bone |= encoded["bones"].get(&timing_bone).is_some();
                data["animations"][&c.name] = encoded;
                playback.push(json!({
                    "animation": c.name, "loop": c.looping, "fps": c.fps,
                    "duration": c.duration, "fade_in": c.fade_in, "fade_out": c.fade_out
                }));
            }
            Err(status) => {
                check()?;
                let mut issue = SpineIssue::encoding(id, status);
                issue.stage = "animation";
                issue.clip_id = Some(id.clone());
                issue.message = format!("Animation '{}' ({id}): {}", c.name, issue.message);
                issues.push(issue);
            }
        }
    }
    if needs_timing_bone {
        let bone = json!({"name":timing_bone,"parent":data["bones"][0]["name"]});
        data["bones"].as_array_mut().unwrap().push(bone);
    }
    data["events"] = events;
    Ok(playback)
}

pub(super) fn write_events(
    clip: &MotionClipView,
    events: &mut Value,
    out: &mut Value,
    last: &mut f32,
    check: &impl Fn() -> Result<(), Status>,
) -> Result<(), EncodeError> {
    let mut keys = Vec::new();
    for event in &clip.events {
        check()?;
        let mut key = json!({"time":event.time,"name":event.value});
        let mut def = json!({});
        if let Some(p) = &event.skeletal {
            if p.legacy_direct_only || p.legacy_order.is_some() {
                return Err(problem(&event.id, "Legacy event delivery order"));
            }
            key["int"] = json!(p.int);
            key["float"] = json!(p.float);
            key["string"] = json!(p.string);
            if let Some(audio) = &p.audio {
                def["audio"] = json!(audio);
            }
            if let Some(v) = p.volume {
                key["volume"] = json!(v);
            }
            if let Some(v) = p.balance {
                key["balance"] = json!(v);
            }
        }
        if !events[&event.value].is_null() && events[&event.value] != def {
            return Err(problem(
                &event.id,
                "Event audio conflicts with another definition",
            ));
        }
        events[&event.value] = def;
        keys.push(key);
        *last = (*last).max(event.time);
    }
    if !keys.is_empty() {
        out["events"] = json!(keys);
    }
    Ok(())
}
