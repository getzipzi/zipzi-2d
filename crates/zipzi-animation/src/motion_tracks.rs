use crate::parameter_values::{repeat_value, set_value};
use crate::MotionSnapshot;
use std::borrow::Cow;
use std::collections::BTreeMap;
use zipzi_contract::function::MixMode;
use zipzi_core::{
    document::{MotionClip, MotionTrack, MotionTrackTarget, MOTION_EFFECT_GROUPS},
    function::{PropertyKey as K, Target},
    state::DocumentState,
    Parameter,
};

/// The editing preview shares one set of samples between parameter and
/// skeletal channels. Runtime playback owns its samples for this call only.
pub(crate) fn motion_calls<'a>(
    document: &'a DocumentState,
    clip: &str,
    time: f32,
    overrides: Option<&'a zipzi_core::function::Samples>,
) -> Result<
    Vec<(
        &'a zipzi_core::function::Application,
        Cow<'a, zipzi_core::function::FunctionSample>,
    )>,
    zipzi_core::Status,
> {
    if let Some(samples) = overrides {
        return Ok(document
            .function_applications(clip)
            .filter_map(|app| Some((app, Cow::Borrowed(samples.get(&app.output_id)?))))
            .collect());
    }
    Ok(document
        .sample_motion_calls(clip, time)?
        .into_iter()
        .map(|(app, sample)| (app, Cow::Owned(sample)))
        .collect())
}

pub(crate) fn apply_motion_tracks(
    document: &DocumentState,
    clip: &MotionClip,
    time: f32,
    overrides: Option<&zipzi_core::function::Samples>,
    filter: Option<&crate::ClipFilter>,
    sample: impl Fn(&MotionTrack) -> f32,
    motion_weight: f32,
    track_weight: impl Fn(&MotionTrack) -> f32,
    snapshot: &mut MotionSnapshot,
    mut baseline: Option<&mut BTreeMap<String, f32>>,
    mut trace: Option<(&mut crate::FunctionTrace, usize)>,
) -> Result<bool, crate::AnimationError> {
    // Only the root host mixes effects. Model outputs from either source
    // must be available before any parameter is applied.
    let calls = motion_calls(document, &clip.id, time, overrides)
        .map_err(|s| crate::AnimationError::Evaluation(s.message))?;
    let tracks = || {
        clip.tracks
            .iter()
            .filter(|t| filter.is_none_or(|f| f.includes_track(&t.id)))
    };
    let called = || {
        calls
            .iter()
            .filter_map(|(app, sample)| Some((&app.target, sample.scalar()?)))
    };
    let mode = document.function_mix_or_default(zipzi_core::state::PropertyHost::Motion(&clip.id));
    let offset = mode.for_delta(zipzi_core::function::Contribution::Offset);
    let mut warp = |record: &str, id: &str, keys: &[zipzi_core::skeleton::WarpKey], t: f32| {
        let Some(mut points) = zipzi_core::skeleton::WarpKey::sample(keys, t) else {
            return;
        };
        if let Some((observer, activation)) = &mut trace {
            observer.write(
                zipzi_core::function::SourceKind::Motion,
                &clip.id,
                record,
                crate::Contribution {
                    activation: Some(*activation),
                    elapsed: Some(t),
                    weight: Some(motion_weight),
                    ..Default::default()
                },
            );
        }
        let current = &mut snapshot
            .scene_offsets
            .entry(id.to_owned())
            .or_default()
            .warp;
        if current.is_empty() {
            if motion_weight != 1. {
                for p in &mut points {
                    p.x *= motion_weight;
                    p.y *= motion_weight;
                }
            }
            *current = points;
        } else {
            for (a, b) in current.iter_mut().zip(points) {
                a.x = offset.apply(a.x, b.x, motion_weight);
                a.y = offset.apply(a.y, b.y, motion_weight);
            }
        }
    };
    if let Some(s) = &clip.skeletal {
        for (id, track) in &s.channels.warps {
            if filter.is_none_or(|f| f.includes_track(&track.id)) {
                warp(&track.id, id, &track.keys, time);
            }
        }
    }
    for (app, sample) in &calls {
        if let (
            Target::Property {
                key: K::WarpPoints { deformer },
                ..
            },
            zipzi_core::function::SampleValue::Timeline { seconds },
        ) = (&app.target, &sample.value)
        {
            if let Some(zipzi_core::function::FunctionDef::Timeline(
                zipzi_core::function::Timeline::Warp(keys),
            )) = document
                .function_program()
                .and_then(|p| p.definition(&sample.definition))
            {
                warp(&app.id, deformer, keys, *seconds);
            }
        }
    }
    let groups = MOTION_EFFECT_GROUPS.map(|name| document.motion_effect(name));
    let mut effects = [None, None];
    let mut model_written = false;
    let mut model = |record: &str, runtime_id: &str, value: f32| {
        if runtime_id == "Opacity" {
            if let Some((observer, activation)) = &mut trace {
                observer.write(
                    zipzi_core::function::SourceKind::Motion,
                    &clip.id,
                    record,
                    crate::Contribution {
                        activation: Some(*activation),
                        value: Some(value),
                        after: Some(value),
                        weight: Some(1.),
                        ..Default::default()
                    },
                );
            }
            model_written = true;
            snapshot.model_opacity = value;
        } else if let Some(index) = MOTION_EFFECT_GROUPS.iter().position(|&id| id == runtime_id) {
            if groups[index].is_some_and(|g| g.members().next().is_some()) {
                if let Some((observer, activation)) = &mut trace {
                    observer.write(
                        zipzi_core::function::SourceKind::Motion,
                        &clip.id,
                        record,
                        crate::Contribution {
                            activation: Some(*activation),
                            before: effects[index],
                            value: Some(value),
                            after: Some(value),
                            ..Default::default()
                        },
                    );
                }
                effects[index] = Some(value);
            }
        }
    };
    for track in tracks() {
        if let Some(runtime_id) = track.target.model_channel() {
            model(&track.id, runtime_id, sample(track));
        }
    }
    for (app, sample) in &calls {
        let Some(value) = sample.scalar() else {
            continue;
        };
        match &app.target {
            Target::ModelEffect { runtime_id } => model(&app.id, runtime_id, value),
            Target::Property {
                key: K::ModelOpacity,
                ..
            } => model(&app.id, "Opacity", value),
            _ => {}
        }
    }
    let [blink, lip_sync] = effects;
    let has_effects = blink.is_some() || lip_sync.is_some();
    let parameter_value = |baseline: Option<&mut BTreeMap<String, f32>>,
                           trace: &mut Option<(&mut crate::FunctionTrace, usize)>,
                           snapshot: &mut MotionSnapshot,
                           record: &str,
                           parameter_id: &str,
                           mut value: f32,
                           weight: f32| {
        let parameter = document
            .parameter(parameter_id)
            .expect("resolved parameter");
        let mut driven = false;
        for (group, effect) in groups.into_iter().zip(effects) {
            let (Some(group), Some(effect)) = (group, effect) else {
                continue;
            };
            let Some((row, _)) = group.members().find(|(_, id)| *id == parameter_id) else {
                continue;
            };
            let before = value;
            value = group.apply(value, effect);
            driven = true;
            if let Some((observer, activation)) = trace {
                observer.write(
                    zipzi_core::function::SourceKind::MotionEffect,
                    &group.binding.owner,
                    row,
                    crate::Contribution {
                        activation: Some(*activation),
                        before: Some(before),
                        value: Some(effect),
                        after: Some(value),
                        ..Default::default()
                    },
                );
            }
        }
        if driven {
            value = repeat_value(parameter, value);
        }
        let before = trace.as_ref().map(|_| snapshot.parameters[parameter_id]);
        apply_value(snapshot, parameter, value, weight, driven, mode, baseline);
        if let Some((t, activation)) = trace {
            t.write(
                zipzi_core::function::SourceKind::Motion,
                &clip.id,
                record,
                crate::Contribution {
                    activation: Some(*activation),
                    before,
                    value: Some(value),
                    weight: Some(weight),
                    after: Some(snapshot.parameters[parameter_id]),
                    ..Default::default()
                },
            );
        }
    };
    let scene = |trace: &mut Option<(&mut crate::FunctionTrace, usize)>,
                 snapshot: &mut MotionSnapshot,
                 record: &str,
                 key: &K,
                 value: f32,
                 weight: f32| {
        let delta = snapshot
            .scene_offsets
            .entry(key.object().unwrap().into())
            .or_default();
        if let Some((before, after)) = delta.mix(key, value, weight, mode) {
            if let Some((observer, activation)) = trace {
                observer.write(
                    zipzi_core::function::SourceKind::Motion,
                    &clip.id,
                    record,
                    crate::Contribution {
                        activation: Some(*activation),
                        before,
                        after,
                        value: Some(value),
                        weight: Some(weight),
                        ..Default::default()
                    },
                );
            }
        }
    };
    let mesh_offset = |trace: &mut Option<(&mut crate::FunctionTrace, usize)>,
                       snapshot: &mut MotionSnapshot,
                       record: &str,
                       mesh: &str,
                       index: usize,
                       value: f32,
                       weight: f32| {
        let current = &mut snapshot.mesh_offsets.entry(mesh.to_owned()).or_default()[index];
        let before = *current;
        *current = offset.apply(before, value, weight);
        if let Some((observer, activation)) = trace {
            observer.write(
                zipzi_core::function::SourceKind::Motion,
                &clip.id,
                record,
                crate::Contribution {
                    activation: Some(*activation),
                    before: Some(before),
                    value: Some(value),
                    weight: Some(weight),
                    after: Some(*current),
                    ..Default::default()
                },
            );
        }
    };
    for track in tracks() {
        if let Some(issue) = crate::diagnostics::motion_issue(document, clip, track) {
            snapshot.diagnostics.push(issue);
        }
        match &track.target {
            MotionTrackTarget::Property { key } if key.scene_scalar().is_some() => {
                if !key.is_reflection() || time >= track.initial.time {
                    scene(
                        &mut trace,
                        snapshot,
                        &track.id,
                        key,
                        sample(track),
                        track_weight(track),
                    );
                }
            }
            MotionTrackTarget::Property {
                key:
                    zipzi_core::function::PropertyKey::Parameter {
                        parameter: parameter_id,
                    },
            } => {
                parameter_value(
                    baseline.as_deref_mut(),
                    &mut trace,
                    snapshot,
                    &track.id,
                    parameter_id,
                    sample(track),
                    track_weight(track),
                );
            }
            MotionTrackTarget::Property {
                key:
                    zipzi_core::function::PropertyKey::MeshAppearance {
                        mesh: mesh_id,
                        channel,
                    },
            } => mesh_offset(
                &mut trace,
                snapshot,
                &track.id,
                mesh_id,
                *channel as usize,
                sample(track),
                track_weight(track),
            ),
            MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::PartOpacity { part: part_id },
            } if !has_effects => {
                apply_part_opacity(
                    baseline.as_deref_mut(),
                    document,
                    part_id,
                    sample(track),
                    snapshot,
                    &clip.id,
                    &track.id,
                    &mut trace,
                );
            }
            MotionTrackTarget::Model { .. } | MotionTrackTarget::Property { .. } => {}
            MotionTrackTarget::Unspecified | MotionTrackTarget::Unresolved { .. } => {}
        }
    }
    for (app, sample) in &calls {
        let Some(value) = sample.scalar() else {
            continue;
        };
        match &app.target {
            Target::Property {
                key:
                    K::MeshAppearance {
                        mesh: mesh_id,
                        channel,
                    },
                ..
            } => mesh_offset(
                &mut trace,
                snapshot,
                &app.id,
                mesh_id,
                *channel as usize,
                value,
                motion_weight,
            ),
            Target::Property { key, .. } if key.scene_scalar().is_some() => {
                // The curve also serves continuous readers, which hold its
                // first value. Only a reflection waits for the first key,
                // using the leaf's mapped time even in an editing override.
                if key.is_reflection() {
                    if let Some(zipzi_core::function::FunctionDef::Curve(curve)) = document
                        .function_program()
                        .and_then(|p| p.definition(&sample.definition))
                    {
                        if sample
                            .arguments
                            .get(&curve.input_id)
                            .is_some_and(|t| *t < curve.initial.time)
                        {
                            continue;
                        }
                    }
                }
                scene(&mut trace, snapshot, &app.id, key, value, motion_weight)
            }
            t if let Some(input_id) = t.control_id() => parameter_value(
                baseline.as_deref_mut(),
                &mut trace,
                snapshot,
                &app.id,
                input_id,
                value,
                motion_weight,
            ),
            Target::Property {
                key: K::PartOpacity { part: part_id },
                ..
            } if !has_effects => {
                apply_part_opacity(
                    baseline.as_deref_mut(),
                    document,
                    part_id,
                    value,
                    snapshot,
                    &clip.id,
                    &app.id,
                    &mut trace,
                );
            }
            _ => {}
        }
    }
    if has_effects {
        // Native SDK applies unkeyed members in EyeBlink, LipSync order, then Parts.
        for (group, effect) in groups.into_iter().zip(effects) {
            if let (Some(group), Some(value)) = (group, effect) {
                for (row, id) in group.members() {
                    let keyed = tracks().any(|track| {
                        matches!(track.target.property(), Some(K::Parameter{parameter}) if parameter==id)
                    }) || called().any(|(target, _)| target.control_id().is_some_and(|parameter|parameter==id));
                    if !keyed {
                        let parameter = document.parameter(id).expect("resolved effect member");
                        let before = trace.as_ref().map(|_| snapshot.parameters[id]);
                        apply_value(
                            snapshot,
                            parameter,
                            value,
                            motion_weight,
                            true,
                            MixMode::Override,
                            baseline.as_deref_mut(),
                        );
                        if let Some((observer, activation)) = &mut trace {
                            observer.write(
                                zipzi_core::function::SourceKind::MotionEffect,
                                &group.binding.owner,
                                row,
                                crate::Contribution {
                                    activation: Some(*activation),
                                    before,
                                    value: Some(value),
                                    weight: Some(motion_weight),
                                    after: Some(snapshot.parameters[id]),
                                    ..Default::default()
                                },
                            );
                        }
                    }
                }
            }
        }
        for track in tracks() {
            if let MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::PartOpacity { part: part_id },
            } = &track.target
            {
                apply_part_opacity(
                    baseline.as_deref_mut(),
                    document,
                    part_id,
                    sample(track),
                    snapshot,
                    &clip.id,
                    &track.id,
                    &mut trace,
                );
            }
        }
        for (app, sample) in &calls {
            let Some(value) = sample.scalar() else {
                continue;
            };
            if let Target::Property {
                key: K::PartOpacity { part: part_id },
                ..
            } = &app.target
            {
                apply_part_opacity(
                    baseline.as_deref_mut(),
                    document,
                    part_id,
                    value,
                    snapshot,
                    &clip.id,
                    &app.id,
                    &mut trace,
                );
            }
        }
    }
    Ok(model_written)
}

fn apply_value(
    snapshot: &mut MotionSnapshot,
    parameter: &Parameter,
    value: f32,
    weight: f32,
    effect: bool,
    mode: MixMode,
    baseline: Option<&mut BTreeMap<String, f32>>,
) {
    let current = snapshot.parameters[&parameter.id];
    let mix = |base| {
        let mixed = if weight == 0. {
            base
        } else {
            mode.apply(base, value, weight)
        };
        if effect && parameter.repeat {
            repeat_value(parameter, mixed)
        } else {
            mixed.clamp(parameter.minimum, parameter.maximum)
        }
    };
    // Only absolute writes carry over. Advance their fades independently
    // from this frame's relative layers, including unkeyed motion effects.
    let after = mix(current);
    if mode == MixMode::Override {
        if let Some(base) = baseline.and_then(|values| values.get_mut(&parameter.id)) {
            *base = if *base == current { after } else { mix(*base) };
        }
    }
    set_value(&mut snapshot.parameters, &parameter.id, after);
}

fn apply_part_opacity(
    baseline: Option<&mut BTreeMap<String, f32>>,
    document: &DocumentState,
    part_id: &str,
    value: f32,
    snapshot: &mut MotionSnapshot,
    clip: &str,
    record: &str,
    trace: &mut Option<(&mut crate::FunctionTrace, usize)>,
) {
    let (values, id, after) = if let Some(parameter) = document.real_parameter_for_part(part_id) {
        let after = value.clamp(parameter.minimum, parameter.maximum);
        if let Some(baseline) = baseline {
            set_value(baseline, &parameter.id, after);
        }
        (&mut snapshot.parameters, parameter.id.as_str(), after)
    } else {
        (&mut snapshot.part_opacity_channels, part_id, value)
    };
    if let Some((t, activation)) = trace {
        t.write(
            zipzi_core::function::SourceKind::Motion,
            clip,
            record,
            crate::Contribution {
                activation: Some(*activation),
                before: values.get(id).copied(),
                value: Some(value),
                after: Some(after),
                ..Default::default()
            },
        );
    }
    set_value(values, id, after);
}
