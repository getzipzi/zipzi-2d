//! Native file layouts that predate motion-owned skeletal channels and bone records.
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    sync::Arc,
};
use zipzi_core::{
    document::{valid_uuid, MotionClip, MotionEvent, MotionRegistration},
    skeleton::{
        AttachmentTrack, DeformKey, DrawOrderKey, PhysicsResetKey, ScalarTrack, SequenceKey,
        SkeletalChannels, SkeletalEvent, SkeletalMotion, Skeleton,
    },
    state::{skeletal_records_from_import, OwnedDocument},
    PartId, Status,
};

#[derive(Serialize, Deserialize)]
pub(super) struct LegacyRig {
    pub id: String,
    pub part_id: PartId,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub clips: BTreeMap<String, LegacyRigClip>,
    #[serde(flatten)]
    pub skeleton: Skeleton,
}

pub(crate) struct LegacyMigration {
    // Check the retired identity against the complete admitted document.
    pub retired_rig_id: String,
    pub diagnostics: Vec<crate::ResourceDiagnostic>,
}

/// Skeletal animation stored inside the rig in v25–v27.
#[derive(Serialize, Deserialize)]
pub(super) struct LegacyRigClip {
    #[serde(default)]
    pub motion_id: Option<String>,
    pub events: Vec<SkeletalEvent>,
    #[serde(default)]
    physics_resets: BTreeMap<String, Vec<f32>>,
    pub scalars: Vec<ScalarTrack>,
    pub attachments: Vec<AttachmentTrack>,
    #[serde(default)]
    pub draw_order: Vec<DrawOrderKey>,
    #[serde(default)]
    sequences: BTreeMap<String, Vec<SequenceKey>>,
    #[serde(default)]
    pub deforms: BTreeMap<String, Vec<DeformKey>>,
}

impl LegacyRigClip {
    fn into_channels(self) -> SkeletalChannels {
        SkeletalChannels {
            warps: Default::default(),
            physics_resets: self
                .physics_resets
                .into_iter()
                .map(|(target, times)| {
                    let keys: Vec<_> = times.into_iter().map(PhysicsResetKey::from).collect();
                    (target, keys.into())
                })
                .collect(),
            scalars: self.scalars,
            attachments: self.attachments,
            draw_order: self.draw_order.into(),
            sequences: self
                .sequences
                .into_iter()
                .map(|(target, keys)| (target, keys.into()))
                .collect(),
            deforms: Default::default(),
            source_deforms: self
                .deforms
                .into_iter()
                .map(|(target, keys)| (target, keys.into()))
                .collect(),
        }
    }
}

pub(super) fn migrate(
    rig: LegacyRig,
    input: &mut OwnedDocument,
) -> Result<LegacyMigration, Status> {
    let LegacyRig {
        id,
        part_id,
        clips,
        skeleton,
    } = rig;
    if !valid_uuid(&id) {
        return Err(Status::error("INVALID_ID", id));
    }
    if skeleton
        .bones
        .iter()
        .filter(|bone| bone.parent_id.is_none())
        .count()
        != 1
    {
        return Err(Status::error(
            "INVALID_BONE_ROOT",
            "A legacy rig requires exactly one root bone",
        ));
    }
    if !input.parts.iter().any(|part| part.id == part_id.as_str()) {
        return Err(Status::error("MISSING_PART", part_id.as_str()));
    }
    input.skeletal = skeletal_records_from_import(part_id, skeleton)?;
    let mut diagnostics = Vec::new();
    if !clips.is_empty() {
        migrate_motions(clips, input, &mut diagnostics)?;
    }
    Ok(LegacyMigration {
        retired_rig_id: id,
        diagnostics,
    })
}

fn migrate_motions(
    clips: BTreeMap<String, LegacyRigClip>,
    input: &mut OwnedDocument,
    diagnostics: &mut Vec<crate::ResourceDiagnostic>,
) -> Result<(), Status> {
    let targets: HashMap<_, _> = input
        .motions
        .iter()
        .enumerate()
        .map(|(index, motion)| (motion.id.clone(), index))
        .collect();
    for (binding_name, mut legacy) in clips {
        let target = legacy
            .motion_id
            .take()
            .and_then(|id| targets.get(&id).copied());
        let legacy_events = std::mem::take(&mut legacy.events);
        let channels = legacy.into_channels();
        if let Some(index) = target.filter(|&index| input.motions[index].skeletal.is_none()) {
            let motion = &mut input.motions[index];
            migrate_skeletal_events(&mut motion.events, legacy_events, true, |status| {
                diagnostics.push(crate::ResourceDiagnostic {
                    asset_id: motion.id.clone(),
                    code: status.code,
                    message: format!("Motion {}: {}", motion.id, status.message),
                });
            })?;
            motion.skeletal = Some(SkeletalMotion {
                binding_name,
                channels: Arc::new(channels),
            });
        } else {
            let name = available_motion_name(&input.motions, &binding_name);
            let duration = channels
                .duration()
                .max(legacy_events.last().map_or(0., |event| event.time));
            let fps = 30.;
            let mut events = Default::default();
            migrate_skeletal_events(&mut events, legacy_events, false, |_| {})?;
            let id = uuid::Uuid::new_v4().to_string();
            input.motion_roots.push(MotionRegistration {
                id: uuid::Uuid::new_v4().to_string(),
                clip_id: id.clone(),
                fade_in: None,
                fade_out: None,
                sound: None,
                extensions: Default::default(),
            });
            input.motions.push(MotionClip {
                id,
                name,
                duration: duration.max(1. / fps),
                fps,
                looping: false,
                restricted_beziers: false,
                fade_in: Some(0.),
                fade_out: Some(0.),
                track_order: vec![],
                tracks: Default::default(),
                events,
                extensions: Default::default(),
                meta_extensions: Default::default(),
                opaque_source_ids: None,
                opaque_source_content_hash: None,
                skeletal: Some(SkeletalMotion {
                    binding_name,
                    channels: Arc::new(channels),
                }),
            });
        }
    }
    Ok(())
}

fn available_motion_name(motions: &[MotionClip], binding_name: &str) -> String {
    let name = if binding_name.is_empty() || binding_name.contains('\0') {
        "Skeletal motion"
    } else {
        binding_name
    };
    let used = |name: &str| motions.iter().any(|motion| motion.name == name);
    if !used(name) {
        return name.into();
    }
    (2..)
        .map(|n| format!("{name} ({n})"))
        .find(|name| !used(name))
        .unwrap()
}

fn migrate_skeletal_events(
    events: &mut zipzi_core::SharedVec<MotionEvent>,
    legacy: Vec<SkeletalEvent>,
    registered: bool,
    mut report: impl FnMut(Status),
) -> Result<(), Status> {
    if legacy.is_empty() {
        return Ok(());
    }
    // Old ordinary keys have IDs, but old skeletal payloads only have a time and name.
    let key =
        |time: f32, name: &str| (if time == 0. { 0 } else { time.to_bits() }, name.to_owned());
    let mut ordinary = BTreeMap::new();
    for (index, event) in events.iter().enumerate() {
        ordinary
            .entry(key(event.time, &event.value))
            .and_modify(|index| *index = None)
            .or_insert(Some(index));
    }
    let mut counts = HashMap::<_, usize>::new();
    for event in &legacy {
        *counts.entry(key(event.time, &event.name)).or_default() += 1;
    }
    let unmatched_ordinary = ordinary.keys().any(|key| !counts.contains_key(key));
    let unmatched_legacy = counts.keys().any(|key| !ordinary.contains_key(key));
    // Merge only unique pairs. Preserve each stream's order and delivery when ambiguous.
    ordinary.retain(|key, index| match counts.get(key) {
        None => false,
        Some(1) if index.is_some() => true,
        Some(_) => {
            let (time, name) = key;
            report(Status::error(
                "AMBIGUOUS_LEGACY_MOTION_EVENT",
                format!("Repeated event '{name}' at {}s has no unique match. Original motion keys and skeletal payloads were retained separately.", f32::from_bits(*time)),
            ));
            false
        }
    });
    let mut previous_time = 0.;
    for (order, event) in legacy.into_iter().enumerate() {
        if !event.time.is_finite() || event.time < previous_time {
            return Err(Status::error(
                "INVALID_SKELETAL_CLIP",
                "Legacy event times must be ordered",
            ));
        }
        previous_time = event.time;
        let matched = ordinary.remove(&key(event.time, &event.name)).flatten();
        let mut record = event.into_motion_event(String::new(), registered && matched.is_none());
        record.skeletal.as_mut().unwrap().legacy_order = Some(order);
        if let Some(index) = matched {
            events[index].skeletal = record.skeletal;
        } else {
            record.id = uuid::Uuid::new_v4().to_string();
            events.push(record);
        }
    }
    if registered && unmatched_ordinary && unmatched_legacy {
        report(Status::error(
            "UNMATCHED_LEGACY_MOTION_EVENTS",
            "The ordinary and skeletal event lists both contain unmatched keys. Their original values and delivery paths were preserved.",
        ));
    }
    Ok(())
}
