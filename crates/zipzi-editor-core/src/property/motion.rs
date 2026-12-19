//! Motion authoring properties. Identity, storage and editing policy live together.
use super::PreviewRefresh::Panels;
use super::{PropertyEffect, PropertySpec, PropertyType, PropertyWrite};
use crate::ObjectKind;
use crate::PanelKind::{AnimationMotions, FunctionEditor};
use zipzi_core::document::{MotionClip, MotionClipEditing};

pub const NAME: PropertySpec =
    PropertySpec::new(ObjectKind::Motion, "name", "name", PropertyType::Text);
pub const LOOPING: PropertySpec =
    PropertySpec::new(ObjectKind::Motion, "looping", "looping", PropertyType::Bool);
pub const FADE_IN: PropertySpec = PropertySpec::new(
    ObjectKind::Motion,
    "fade_in",
    "fade_in",
    PropertyType::OptionalFloat,
)
.range(0., f32::MAX as f64, 0.1)
.scalar_preview(PropertyEffect::Properties, Panels(&[AnimationMotions]));
pub const FADE_OUT: PropertySpec = PropertySpec::new(
    ObjectKind::Motion,
    "fade_out",
    "fade_out",
    PropertyType::OptionalFloat,
)
.range(0., f32::MAX as f64, 0.1)
.scalar_preview(PropertyEffect::Properties, Panels(&[AnimationMotions]));

pub const DURATION: PropertySpec = PropertySpec::new(
    ObjectKind::Motion,
    "duration",
    "duration",
    PropertyType::Float,
)
.range(0.001, 1e6, 0.01)
.preview(
    PropertyWrite::FromBaseline,
    PropertyEffect::Properties,
    Panels(&[AnimationMotions, FunctionEditor]),
);
pub const FPS: PropertySpec =
    PropertySpec::new(ObjectKind::Motion, "fps", "fps", PropertyType::Float)
        .range(0.001, 1e5, 1.)
        .scalar_preview(
            PropertyEffect::Properties,
            Panels(&[AnimationMotions, FunctionEditor]),
        );

pub const MIX_MODE: PropertySpec = PropertySpec::new(
    ObjectKind::Motion,
    "mix_mode",
    "mix_mode",
    PropertyType::Text,
);
pub const FIELDS: &[PropertySpec] = &[NAME, DURATION, FPS, LOOPING, FADE_IN, FADE_OUT, MIX_MODE];

/// Events and Spine's exported timelines need to fit inside the playback period.
pub fn minimum_duration(clip: &MotionClip) -> f32 {
    let event_end = clip
        .preview_events()
        .map(|event| event.time)
        .fold(0., f32::max);
    let skeletal_end = clip
        .skeletal
        .iter()
        .flat_map(|motion| motion.channels.tracks())
        .filter_map(|track| track.keys().next_back())
        .map(|key| key.time)
        .fold(0., f32::max);
    let loop_tail = if clip.looping { 1. / clip.fps } else { 0. };
    event_end
        .max(skeletal_end - loop_tail)
        .min(clip.duration)
        .max(DURATION.min as f32)
}

pub(crate) fn apply(
    edit: &mut zipzi_sdk::Commands<'_>,
    id: &str,
    mut payload: serde_json::Value,
) -> anyhow::Result<()> {
    let model = edit.read_document()?;
    let mut clip = model
        .motion(id)
        .cloned()
        .ok_or_else(|| anyhow::anyhow!("Motion no longer exists"))?;
    let mode = serde_json::from_value(payload["mix_mode"].take())?;
    clip.name = serde_json::from_value(payload["name"].take())?;
    let duration = serde_json::from_value(payload["duration"].take())?;
    let shorter = duration < clip.duration;
    if shorter {
        anyhow::ensure!(
            duration >= minimum_duration(&clip),
            "Motion duration must include its events and Spine timelines"
        );
    }
    clip.duration = duration;
    clip.fps = serde_json::from_value(payload["fps"].take())?;
    clip.looping = serde_json::from_value(payload["looping"].take())?;
    clip.fade_in = serde_json::from_value(payload["fade_in"].take())?;
    clip.fade_out = serde_json::from_value(payload["fade_out"].take())?;
    if shorter {
        clip.preserve_source_key_range();
    }
    let source = zipzi_core::state::PropertyHost::Motion(id);
    let previous = model.function_mix_or_default(source);
    if model.motion(id) != Some(&clip) {
        edit.replace_motion(clip)?;
    }
    if previous != mode {
        edit.set_function_mix(source, Some(mode))?;
    }
    Ok(())
}
