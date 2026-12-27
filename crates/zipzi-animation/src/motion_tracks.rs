use crate::MotionSnapshot;
use std::borrow::Cow;
use std::collections::BTreeMap;
use zipzi_contract::document::MeshAppearanceChannel;
use zipzi_core::{
    document::{MotionClipView, MotionTrack, MOTION_EFFECT_GROUPS},
    function::{PropertyKey as K, Target},
    state::DocumentState,
};
use zipzi_eval::motion_controls::{self, Input, ParameterSlot, Slots, Source, Target as Channel};

/// The editing preview shares one set of samples between parameter and
/// skeletal channels. Runtime playback owns its samples for this call only.
pub(crate) fn motion_calls<'a>(
    document: &'a DocumentState,
    clip: &str,
    time: f32,
    overrides: Option<&'a zipzi_core::function::Samples>,
) -> Result<
    Vec<(
        usize,
        &'a zipzi_core::function::Application,
        Cow<'a, zipzi_core::function::FunctionSample>,
    )>,
    zipzi_core::Status,
> {
    // Reflection is a selection. Use the leaf's clock even if the curve
    // also drives a continuous output before its first key.
    let active = |(_, app, sample): &(
        usize,
        &zipzi_core::function::Application,
        Cow<'_, zipzi_core::function::FunctionSample>,
    )| {
        if matches!(&app.target, Target::Property{key,..} if key.is_reflection()) {
            if let Some(zipzi_core::function::FunctionDef::Curve(curve)) = document
                .function_program()
                .and_then(|p| p.definition(&sample.definition))
            {
                return !sample
                    .arguments
                    .get(&curve.input_id)
                    .is_some_and(|t| *t < curve.initial.time);
            }
        }
        true
    };
    if let Some(samples) = overrides {
        return Ok(document
            .function_applications(clip)
            // Preserve the application index even when editing suppresses
            // an earlier output from the same motion.
            .enumerate()
            .filter_map(|(i, app)| Some((i, app, Cow::Borrowed(samples.get(&app.output_id)?))))
            .filter(active)
            .collect());
    }
    Ok(document
        .sample_motion_calls(clip, time)?
        .into_iter()
        .enumerate()
        .map(|(i, (app, sample))| (i, app, Cow::Owned(sample)))
        .filter(active)
        .collect())
}

pub(crate) fn apply_motion_tracks(
    document: &DocumentState,
    clip: &MotionClipView,
    time: f32,
    overrides: Option<&zipzi_core::function::Samples>,
    filter: Option<&crate::ClipFilter>,
    sample: impl Fn(&MotionTrack) -> f32,
    motion_weight: f32,
    track_weight: impl Fn(&MotionTrack) -> f32,
    snapshot: &mut MotionSnapshot,
    baseline: Option<&mut BTreeMap<String, f32>>,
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
    let mode = document.function_mix_or_default(zipzi_core::state::PropertyHost::Motion(&clip.id));
    let mut warp = |record: &str, id: &str, keys: &[zipzi_core::skeleton::WarpKey], t: f32| {
        if !motion_controls::warp(
            &mut snapshot.scene_offsets,
            id,
            keys,
            t,
            motion_weight,
            mode,
        ) {
            return;
        }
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
    };
    if let Some(s) = &clip.skeletal {
        for (id, track) in &s.channels.warps {
            if filter.is_none_or(|f| f.includes_track(&track.id)) {
                warp(&track.id, id, &track.keys, time);
            }
        }
    }
    for (_, app, sample) in &calls {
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

    for t in tracks() {
        if let Some(issue) = crate::diagnostics::motion_issue(document, clip, t) {
            snapshot.diagnostics.push(issue);
        }
    }
    let direct = tracks().filter_map(|t| {
        let property = t.target.property();
        if time < t.initial.time
            && t.before_first == zipzi_contract::function::BeforeFirst::Inactive
        {
            return None;
        }
        let target = match property {
            Some(key) => Channel::property(key)?,
            None => Channel::model(t.target.model_channel()?),
        };
        Some(Input {
            target,
            record: t.id.as_str(),
            property,
            source: Source::Track(t),
        })
    });
    let linked = calls.iter().filter_map(|(_, app, sample)| {
        let value = sample.scalar()?;
        let (target, property) = match &app.target {
            Target::ModelEffect { runtime_id } => (Channel::model(runtime_id), None),
            Target::Property { key, .. } => (Channel::property(key)?, Some(key)),
            _ => return None,
        };
        Some(Input {
            target,
            property,
            record: app.id.as_str(),
            source: Source::Linked(value, motion_weight),
        })
    });
    let mut slots = NamedSlots {
        document,
        parameters: &mut snapshot.parameters,
        parts: &mut snapshot.part_opacity_channels,
        meshes: &mut snapshot.mesh_offsets,
        baseline,
    };
    let result = motion_controls::apply(
        direct.chain(linked),
        |t| (sample(t), track_weight(t)),
        |i| {
            groups[i]
                .into_iter()
                .flat_map(|g| g.members().map(|(row, id)| (id, row)))
        },
        mode,
        motion_weight,
        &mut slots,
        &mut snapshot.scene_offsets,
        |w| {
            if let Some((observer, activation)) = &mut trace {
                use zipzi_core::function::SourceKind;
                let (kind, owner) = match w.group {
                    Some(i) => (SourceKind::MotionEffect, &groups[i].unwrap().binding.owner),
                    None => (SourceKind::Motion, &clip.id),
                };
                observer.write(
                    kind,
                    owner,
                    w.record,
                    crate::Contribution {
                        activation: Some(*activation),
                        before: w.before,
                        value: Some(w.value),
                        weight: w.weight,
                        after: w.after,
                        ..Default::default()
                    },
                );
            }
        },
    )
    .map_err(|s| crate::AnimationError::Evaluation(s.message))?;
    if let Some(opacity) = result.opacity {
        snapshot.model_opacity = opacity;
    }
    Ok(result.opacity.is_some())
}

struct NamedSlots<'d, 's, 'b> {
    document: &'d DocumentState,
    parameters: &'s mut BTreeMap<String, f32>,
    parts: &'s mut BTreeMap<String, f32>,
    meshes: &'s mut BTreeMap<String, [f32; 7]>,
    baseline: Option<&'b mut BTreeMap<String, f32>>,
}
impl<'d> Slots<&'d str> for NamedSlots<'d, '_, '_> {
    fn parameter(&mut self, id: &'d str) -> ParameterSlot<'_> {
        ParameterSlot {
            parameter: self.document.parameter(id).expect("resolved parameter"),
            current: self.parameters.get_mut(id).expect("initial parameter"),
            baseline: self.baseline.as_deref_mut().and_then(|b| b.get_mut(id)),
        }
    }
    fn part_parameter(&self, id: &'d str) -> Option<&'d str> {
        self.document
            .real_parameter_for_part(id)
            .map(|p| p.id.as_str())
    }
    fn set_part(&mut self, id: &'d str, value: f32) -> Option<f32> {
        if let Some(old) = self.parts.get_mut(id) {
            Some(std::mem::replace(old, value))
        } else {
            self.parts.insert(id.into(), value);
            None
        }
    }
    fn mesh(&mut self, id: &'d str, ch: MeshAppearanceChannel) -> (&mut f32, f32) {
        (
            &mut self.meshes.entry(id.into()).or_default()[ch as usize],
            0.,
        )
    }
}
