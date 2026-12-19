//! Sample native skeletal animation tracks against an immutable document.
mod deform;
pub use deform::{sample_packed_deform, BoundDeform};
pub use deform::{visit_mesh_deform_offsets, visit_mesh_influence_offsets};
pub use zipzi_contract::skeleton::{AttachmentKey, BoneChannel, SkeletalEvent};
use zipzi_core::{
    document::{MotionClip, MotionEvent, MotionTrackTarget, MotionTrackView},
    function::{
        FunctionDef, MixMode, PropertyKey, SampleValue, StepTarget, Target, Timeline,
        TimelineTarget,
    },
    skeleton::{
        BoneLocal, Channel, RigPoseChannels, RigPoseInput, SkeletalChannels, Skeleton,
        SlotSelection,
    },
    state::DocumentState,
    DrawableFrame, FrameEvaluator, PreviewValues, Status,
};

pub(crate) fn reset_in_range(
    keys: &[zipzi_core::skeleton::PhysicsResetKey],
    previous: Option<f32>,
    through: f32,
) -> bool {
    let start = previous.map_or(0, |time| keys.partition_point(|key| key.time <= time));
    keys.get(start).is_some_and(|key| key.time <= through)
}

pub use zipzi_core::curve::{sample_scalar_curve, sample_scalar_edge};
fn at<K>(keys: &[K], time: f32, key_time: impl Fn(&K) -> f32) -> Option<usize> {
    keys.partition_point(|k| key_time(k) <= time).checked_sub(1)
}

use zipzi_core::curve::sequence_frame;

/// Sample only the imported geometry channels used by the Timeline's rigid Mesh input.
pub fn sample_rigid_mesh_channels(
    doc: &DocumentState,
    motion: &MotionClip,
    mesh: &str,
    vertex_count: usize,
    time: f32,
) -> Result<Option<RigPoseChannels>, Status> {
    let id = doc
        .slot_member(mesh)
        .map_or(mesh, |(_, m)| m.deform_source());
    let data = motion.skeletal.as_ref().map(|motion| &motion.channels);
    let sequence = data.and_then(|tracks| tracks.sequences.get(id));
    let deform = data.and_then(|tracks| tracks.source_deforms.get(id));
    if doc.mesh_sequence(mesh).is_none() && deform.is_none() {
        return Ok(None);
    }
    let mut channels = RigPoseChannels::default();
    // A rigid frame may change the local vertex basis through Character, a
    // nested call or a slider. Resolve those through the same pose as the
    // viewport. Direct tracks need only the packed samples below.
    let drives_frame = |owner: &str| {
        doc.function_applications(owner).any(|app| {
            matches!(app.target.selection(),Some(StepTarget::Sequence{mesh:attachment}) if attachment == id)
        })
    };
    let composed = doc.mesh(mesh).is_some_and(|m| m.has_frame_positions())
        && (drives_frame(zipzi_core::function::CHARACTER_INSTANCE)
            || drives_frame(&motion.id)
            || doc.rig().is_some_and(|r| {
                r.constraints.iter().any(|c| {
                    matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Slider { .. })
                        && drives_frame(&zipzi_core::function::slider_instance(&c.id))
                })
            }));
    if composed {
        let mut preview = crate::MotionEditingPreview::new(doc);
        let error = |e: crate::AnimationError| Status::error("MOTION_SAMPLE_FAILED", e.to_string());
        preview.sample_clip(Some(motion), time).map_err(error)?;
        let (_, pose) = preview.evaluate_drawables_with_pose().map_err(error)?;
        channels.sequences = pose.sequences;
    } else if let Some(frame) = sequence.and_then(|track| {
        sequence_frame(
            doc.mesh_sequence(id).map_or(1, |s| s.frames.len()),
            &track.keys,
            time,
        )
    }) {
        channels.sequences.insert(id.to_owned(), frame);
    }
    if let Some(keys) = deform.map(|track| &track.keys) {
        if let Some(offsets) = sample_packed_deform(keys, time, vertex_count)? {
            channels.source_deforms.insert(id.to_owned(), offsets);
        }
    }
    Ok(Some(channels))
}

#[derive(Debug, Clone)]
pub struct SkeletalClip {
    document: DocumentState,
    motion_id: String,
    pub(crate) filter: Option<std::sync::Arc<crate::ClipFilter>>,
    pub(crate) editing_samples: Option<std::sync::Arc<zipzi_core::function::Samples>>,
    channels: std::sync::Arc<SkeletalChannels>,
    source_events: zipzi_core::SharedVec<MotionEvent>,
    targets: Vec<usize>,
    call_targets: std::collections::HashMap<String, usize>,
    deforms: std::collections::HashMap<String, BoundDeform>,
    sequence_lengths: std::collections::HashMap<String, usize>,
    source_point_counts: std::collections::HashMap<String, usize>,
    events: std::sync::Arc<std::sync::OnceLock<Vec<SkeletalEvent>>>,
    last_event_time: f32,
    duration: f32,
    pub(crate) physics: bool,
}
pub struct SkeletalSample<'a> {
    // Presence is independent of value: a key may explicitly restore setup.
    written: Vec<(usize, BoneChannel, f32)>,
    // Draw order is one stepped channel. An empty key restores setup.
    draw_order_written: bool,
    pub locals: Vec<BoneLocal>,
    pub slots: Vec<SlotSelection<'a>>,
    pub channels: RigPoseChannels,
}
impl SkeletalSample<'_> {
    pub fn pose<'a>(&'a self, skin_id: Option<&'a str>) -> RigPoseInput<'a> {
        RigPoseInput {
            scene_offsets: None,
            separate_model_opacity: false,
            mesh_offsets: None,
            controls: None,
            character_inputs: None,
            locals: (!self.locals.is_empty()).then_some(&self.locals),
            skin_id,
            slots: &self.slots,
            channels: Some(&self.channels),
        }
    }
}
#[derive(PartialEq, Eq)]
enum TrackTarget<'a> {
    Motion(&'a MotionTrackTarget),
    Scalar(&'a str, Channel),
    Attachment(&'a str),
    PhysicsReset(&'a str),
    Sequence(&'a str),
    Warp(&'a str),
    MeshDeform(&'a str),
    SourceDeform(&'a str),
    DrawOrder {
        slots: std::collections::BTreeSet<&'a str>,
        meshes: std::collections::BTreeSet<&'a str>,
    },
}

impl TrackTarget<'_> {
    fn exists(&self, document: &DocumentState) -> bool {
        match self {
            Self::Motion(MotionTrackTarget::Property {
                key:
                    zipzi_core::function::PropertyKey::Parameter {
                        parameter: parameter_id,
                    },
            }) => document.parameter(parameter_id).is_some(),
            Self::Motion(MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::PartOpacity { part: part_id },
            }) => document.part(part_id).is_some(),
            Self::Motion(MotionTrackTarget::Property {
                key: zipzi_core::function::PropertyKey::MeshAppearance { mesh: mesh_id, .. },
            }) => document.mesh(mesh_id).is_some(),
            Self::Motion(MotionTrackTarget::Property { key }) if key.scene_scalar().is_some() => {
                match key {
                    PropertyKey::Rotation { deformer, .. } => document
                        .transform(deformer)
                        .is_some_and(|t| t.rotation().is_some()),
                    PropertyKey::DeformerAppearance { deformer, .. } => {
                        document.transform(deformer).is_some()
                    }
                    PropertyKey::GlueIntensity { glue } => document.glue(glue).is_some(),
                    PropertyKey::PartOrder { part } => document.part(part).is_some(),
                    _ => false,
                }
            }
            Self::Motion(_) => true,
            Self::Scalar(id, Channel::Bone(_)) => document.bone(id).is_some(),
            Self::Scalar(id, Channel::Constraint(_)) | Self::PhysicsReset(id) => {
                document.skeletal_constraint(id).is_some()
            }
            Self::Scalar(id, _) | Self::Attachment(id) => document.slot(id).is_some(),
            Self::Warp(id) => document.transform(id).is_some_and(|t| t.warp().is_some()),
            Self::MeshDeform(id) => document.mesh(id).is_some(),
            Self::Sequence(id) => {
                document.mesh_sequence(id).is_some() || document.slot_member(id).is_some()
            }
            Self::SourceDeform(id) => document.slot_member(id).is_some(),
            Self::DrawOrder { slots, meshes } => {
                slots.iter().all(|id| document.slot(id).is_some())
                    && meshes.iter().all(|id| {
                        document.mesh(id).is_some() && document.slot_for_mesh(id).is_none()
                    })
            }
        }
    }
}

fn track_targets(motion: &MotionClip) -> impl Iterator<Item = (&str, TrackTarget<'_>)> {
    motion.all_tracks().map(|track| {
        let target = match track {
            MotionTrackView::Curve(t) => TrackTarget::Motion(&t.target),
            MotionTrackView::Scalar(t) => TrackTarget::Scalar(&t.target, t.channel),
            MotionTrackView::Attachment(t) => TrackTarget::Attachment(&t.slot),
            MotionTrackView::PhysicsReset(id, _) => TrackTarget::PhysicsReset(id),
            MotionTrackView::Sequence(id, _) => TrackTarget::Sequence(id),
            MotionTrackView::Warp(id, _) => TrackTarget::Warp(id),
            MotionTrackView::MeshDeform(id, _) => TrackTarget::MeshDeform(id),
            MotionTrackView::SourceDeform(id, _) => TrackTarget::SourceDeform(id),
            MotionTrackView::DrawOrder(t) => TrackTarget::DrawOrder {
                slots: t
                    .keys
                    .iter()
                    .flat_map(|key| key.values.keys().map(String::as_str))
                    .collect(),
                meshes: t
                    .keys
                    .iter()
                    .flat_map(|key| key.mesh_values.keys().map(String::as_str))
                    .collect(),
            },
        };
        (track.id(), target)
    })
}

pub(crate) fn has_rig_calls(document: &DocumentState, motion: &str) -> bool {
    document.function_applications(motion).any(|a| {
        a.target.selection().is_some()
            || a.target.skeletal_channel().is_some()
            || a.mesh_deform().is_some()
            || matches!(a.target, Target::Timeline { .. })
    })
}

impl SkeletalClip {
    /// Resolve authoring IDs on a validated snapshot, including one reopened from disk.
    pub fn bind(document: &DocumentState, name: &str) -> Result<Self, Status> {
        let motion = document
            .skeletal_motion_by_name(name)
            .ok_or_else(|| Status::error("MISSING_CLIP", name))?;
        Self::bind_clip(document, motion)
    }

    pub fn bind_motion(document: &DocumentState, id: &str) -> Result<Self, Status> {
        let motion = document
            .motion(id)
            .ok_or_else(|| Status::error("MISSING_CLIP", id))?;
        Self::bind_clip(document, motion)
    }

    pub(crate) fn bind_clip(document: &DocumentState, motion: &MotionClip) -> Result<Self, Status> {
        let rig = document.rig();
        let calls = has_rig_calls(document, &motion.id);
        let clip = match &motion.skeletal {
            Some(m) => m.channels.clone(),
            None if calls => Default::default(),
            None => return Err(Status::error("MISSING_CLIP", &motion.id)),
        };
        let bones: std::collections::HashMap<_, _> = rig
            .into_iter()
            .flat_map(|rig| &rig.bones)
            .enumerate()
            .map(|(i, b)| (&b.id, i))
            .collect();
        let slots: std::collections::HashMap<_, _> = rig
            .into_iter()
            .flat_map(|rig| &rig.slots)
            .enumerate()
            .map(|(i, s)| (&s.id, i))
            .collect();
        let constraints: std::collections::HashMap<_, _> = rig
            .into_iter()
            .flat_map(|rig| &rig.constraints)
            .enumerate()
            .map(|(i, c)| (&c.id, i))
            .collect();
        let index = |channel, target: &String| {
            match channel {
                Channel::Bone(_) => bones.get(target),
                Channel::Constraint(_) => constraints.get(target),
                _ => slots.get(target),
            }
            .copied()
            .ok_or_else(|| Status::error("INVALID_SKELETAL_CLIP", target))
        };
        let targets = clip
            .scalars
            .iter()
            .map(|t| index(t.channel, &t.target))
            .collect::<Result<_, _>>()?;
        let mut call_targets = std::collections::HashMap::new();
        let mut sources: std::collections::HashSet<_> = clip.source_deforms.keys().collect();
        let mut meshes: std::collections::HashSet<_> = clip.deforms.keys().collect();
        for a in document.function_applications(&motion.id) {
            match &a.target {
                t if let Some((target, channel)) = t.skeletal_channel() => {
                    call_targets.insert(a.id.clone(), index(channel, target)?);
                }
                Target::Property {
                    key: PropertyKey::MeshGeometry { mesh },
                    ..
                } => {
                    meshes.insert(mesh);
                }
                Target::Timeline {
                    channel: TimelineTarget::SourceDeform { attachment },
                } => {
                    sources.insert(attachment);
                }
                _ => {}
            }
        }
        let members: std::collections::HashMap<_, _> = rig
            .into_iter()
            .flat_map(Skeleton::members)
            .filter(|member| sources.iter().any(|id| id.as_str() == member.target_id()))
            .map(|m| (m.target_id(), m))
            .collect();
        let sequence_lengths = document
            .mesh_order()
            .iter()
            .filter_map(|id| Some((id.clone(), document.mesh_sequence(id)?.frames.len())))
            .collect();
        let deforms = meshes
            .into_iter()
            .map(|id| {
                let mesh = document
                    .mesh(id)
                    .ok_or_else(|| Status::error("MISSING_DEFORM_TARGET", id))?;
                Ok((id.clone(), BoundDeform::bind(mesh)))
            })
            .collect::<Result<_, Status>>()?;
        let source_point_counts = sources
            .into_iter()
            .map(|id| {
                let a = members
                    .get(id.as_str())
                    .ok_or_else(|| Status::error("MISSING_DEFORM_TARGET", id))?;
                let mesh = document.mesh(id);
                let n = if let Some(skinning) = mesh.and_then(|mesh| mesh.skinning.as_deref()) {
                    skinning.influence_count()
                } else if let Some(control) = a.control() {
                    control.deform_point_count()
                } else {
                    mesh.expect("validated mesh").vertex_ids.len()
                };
                Ok((id.clone(), n))
            })
            .collect::<Result<_, Status>>()?;
        let last_event_time = motion
            .events
            .iter()
            .filter(|event| event.skeletal.is_some())
            .map(|event| event.time)
            .fold(0., f32::max);
        let duration = if calls {
            motion.duration
        } else {
            clip.duration()
        }
        .max(last_event_time);
        let physics = rig
            .into_iter()
            .flat_map(|rig| &rig.constraints)
            .any(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_)));
        Ok(Self {
            physics,
            document: document.clone(),
            motion_id: motion.id.clone(),
            filter: None,
            editing_samples: None,
            channels: clip,
            call_targets,
            source_events: motion.events.clone(),
            targets,
            deforms,
            source_point_counts,
            sequence_lengths,
            events: Default::default(),
            last_event_time,
            duration,
        })
    }
    /// Adopt new curve data if the cached rig indices, deform layouts and events
    /// still describe this clip. On a mismatch the caller binds it from scratch.
    pub(crate) fn update_clip(&mut self, document: &DocumentState, motion: &MotionClip) -> bool {
        if document.content_id() != self.document.content_id()
            || motion.id != self.motion_id
            || !std::ptr::eq(motion.events.as_slice(), self.source_events.as_slice())
        {
            return false;
        }
        let Some(skeletal) = &motion.skeletal else {
            return self
                .document
                .motion(&motion.id)
                .is_some_and(|m| m.skeletal.is_none())
                && has_rig_calls(document, &motion.id);
        };
        let next = &skeletal.channels;
        if std::sync::Arc::ptr_eq(next, &self.channels) {
            return true;
        }
        if self.channels.scalars.len() != next.scalars.len()
            || self
                .channels
                .scalars
                .iter()
                .zip(&next.scalars)
                .any(|(old, new)| old.target != new.target || old.channel != new.channel)
            || !self
                .channels
                .source_deforms
                .keys()
                .eq(next.source_deforms.keys())
            || !self.channels.deforms.keys().eq(next.deforms.keys())
        {
            return false;
        }
        self.duration = if has_rig_calls(document, &motion.id) {
            motion.duration
        } else {
            next.duration()
        }
        .max(self.last_event_time);
        self.channels = next.clone();
        true
    }
    pub fn document(&self) -> &DocumentState {
        &self.document
    }
    pub fn duration(&self) -> f32 {
        self.duration
    }
    pub fn events_between(
        &self,
        previous: Option<f32>,
        current: f32,
    ) -> Result<&[SkeletalEvent], Status> {
        if !current.is_finite()
            || current < 0.
            || previous.is_some_and(|v| !v.is_finite() || v < 0. || v > current)
        {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected an increasing clip-local interval",
            ));
        }
        let events = self.events.get_or_init(|| {
            let mut events: Vec<_> = self
                .source_events
                .iter()
                .filter(|event| event.skeletal.is_some())
                .collect();
            events.sort_by(|a, b| {
                a.time.total_cmp(&b.time).then_with(|| {
                    let order = |event: &zipzi_core::document::MotionEvent| {
                        event
                            .skeletal
                            .as_ref()
                            .and_then(|payload| payload.legacy_order)
                            .unwrap_or(usize::MAX)
                    };
                    order(a).cmp(&order(b))
                })
            });
            events
                .into_iter()
                .filter_map(SkeletalEvent::from_motion_event)
                .collect()
        });
        Ok(
            &events[previous.map_or(0, |v| events.partition_point(|e| e.time <= v))
                ..events.partition_point(|e| e.time <= current)],
        )
    }
    pub fn sample(&self, time: f32) -> Result<SkeletalSample<'_>, Status> {
        self.player().advance_to(time, None)
    }
    fn sample_rig(
        &self,
        rig: Option<&Skeleton>,
        time: f32,
        base: &[BoneLocal],
        mut observation: Option<(&mut crate::FunctionTrace, usize, f32)>,
    ) -> Result<SkeletalSample<'_>, Status> {
        if !time.is_finite() || time < 0. {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected nonnegative clip-local seconds",
            ));
        }
        let data = &self.channels;
        let mut locals = base.to_vec();
        let mut written = Vec::new();
        let mut channels = RigPoseChannels::default();
        let mut observe = |record: &str, value, before, after| {
            if let Some((t, slot, weight)) = &mut observation {
                t.write(
                    zipzi_core::function::SourceKind::Motion,
                    &self.motion_id,
                    record,
                    crate::Contribution {
                        activation: t.pose_activations.get(*slot).copied(),
                        value: Some(value),
                        weight: Some(*weight),
                        before,
                        after: Some(after),
                        ..Default::default()
                    },
                );
            }
        };
        let mut apply_scalar =
            |record: &str, channel: Channel, target: &String, index: usize, v: f32| match channel {
                Channel::Bone(c) => {
                    written.push((index, c, v));
                    let before = c.value(locals[index]);
                    let after = c.compose(c.value(base[index]), v);
                    c.set(&mut locals[index], after);
                    observe(record, v, Some(before), after);
                }
                Channel::Constraint(p) => {
                    let before = channels
                        .constraints
                        .entry(target.clone())
                        .or_default()
                        .insert(p, v);
                    observe(record, v, before, v);
                }
                c => {
                    let slot = &rig.expect("validated slot channel").slots[index];
                    let i =
                        zipzi_core::skeleton::SlotColorChannel::from_channel(c).unwrap() as usize;
                    channels.color_weights.entry(slot.id.clone()).or_default()[i] = 1.;
                    let component = if i < 4 {
                        &mut channels.colors.entry(slot.id.clone()).or_insert(slot.color)[i]
                    } else {
                        &mut channels
                            .dark_colors
                            .entry(slot.id.clone())
                            .or_insert(slot.dark_color.unwrap_or_default())[i - 4]
                    };
                    let before = *component;
                    *component = v.clamp(0., 1.);
                    observe(record, v, Some(before), *component);
                }
            };
        for (t, &index) in data.scalars.iter().zip(&self.targets) {
            if time < t.curve.initial.time
                || self
                    .filter
                    .as_ref()
                    .is_some_and(|f| !f.includes_track(&t.id))
            {
                continue;
            }
            let v = sample_scalar_curve(&t.curve, time, t.curve.initial.value);
            apply_scalar(&t.id, t.channel, &t.target, index, v);
        }
        let calls = if has_rig_calls(&self.document, &self.motion_id) {
            crate::motion_tracks::motion_calls(
                &self.document,
                &self.motion_id,
                time,
                self.editing_samples.as_deref(),
            )?
        } else {
            Vec::new()
        };
        for (a, s) in &calls {
            if let (Some((target, channel)), Some(v)) = (a.target.skeletal_channel(), s.scalar()) {
                apply_scalar(&a.id, channel, target, self.call_targets[&a.id], v);
            }
        }
        use zipzi_core::skeleton::DiscreteWrite;
        let discrete_start = observation
            .as_ref()
            .map_or(0, |(t, ..)| t.contributions.len());
        let tracing = observation.is_some();
        let mut record = |make: &dyn Fn() -> DiscreteWrite| {
            if let Some((t, slot, weight)) = &mut observation {
                t.discrete_write(
                    zipzi_core::function::SourceKind::Motion,
                    &self.motion_id,
                    make(),
                    t.pose_activations.get(*slot).copied(),
                    *weight,
                );
            }
        };
        let mut slots: Vec<_> = data
            .attachments
            .iter()
            .filter(|t| self.filter.as_ref().is_none_or(|f| f.includes_track(&t.id)))
            .filter_map(|t| {
                let key = t.key_at(time)?;
                record(&|| DiscreteWrite::attachment(&t.id, &t.slot, time, key));
                Some(SlotSelection {
                    slot_id: &t.slot,
                    placeholder_id: key.placeholder_id.as_deref(),
                })
            })
            .collect();
        let mut draw_order_written = false;
        let mut apply_order =
            |record: &mut dyn FnMut(&dyn Fn() -> DiscreteWrite),
             app: &str,
             seconds: f32,
             key: &zipzi_core::skeleton::DrawOrderKey| {
                use zipzi_core::skeleton::{DiscretePosition, DiscreteValue};
                draw_order_written = true;
                channels.draw_order.clone_from(&key.values);
                channels.mesh_draw_order.clone_from(&key.mesh_values);
                if !tracing {
                    return;
                }
                for (target, value) in key
                    .values
                    .iter()
                    .map(|(id, &value)| (id, DiscreteValue::SlotOrder { value }))
                    .chain(
                        key.mesh_values
                            .iter()
                            .map(|(id, &value)| (id, DiscreteValue::MeshOrder { value })),
                    )
                {
                    record(&|| DiscreteWrite {
                        application: app.into(),
                        target: target.clone(),
                        position: DiscretePosition::Time {
                            seconds,
                            key_time: key.time,
                        },
                        key: key.id.clone(),
                        value: value.clone(),
                        overridden: false,
                    });
                }
            };
        let order = &data.draw_order.keys;
        if let Some(i) = at(order, time, |k| k.time).filter(|_| {
            self.filter
                .as_ref()
                .is_none_or(|f| f.includes_track(&data.draw_order.id))
        }) {
            apply_order(&mut record, &data.draw_order.id, time, &order[i]);
        }
        for (id, track) in &data.sequences {
            if self
                .filter
                .as_ref()
                .is_some_and(|f| !f.includes_track(&track.id))
            {
                continue;
            }
            if let Some(index) = sequence_frame(
                self.sequence_lengths.get(id).copied().unwrap_or(1),
                &track.keys,
                time,
            ) {
                record(&|| DiscreteWrite::sequence(&track.id, id, time, &track.keys, index));
                channels.sequences.insert(id.clone(), index);
            }
        }
        for (id, track) in &data.source_deforms {
            if let Some(offsets) =
                sample_packed_deform(&track.keys, time, self.source_point_counts[id])?
            {
                channels.source_deforms.insert(id.clone(), offsets);
            }
        }
        for (id, track) in &data.deforms {
            if let Some(offsets) = self.deforms[id].sample(&track.keys, time) {
                channels.deforms.insert(id.clone(), offsets);
            }
        }
        for (a, sample) in calls {
            let SampleValue::Timeline { seconds: t } = sample.value else {
                continue;
            };
            let body = self
                .document
                .function_program()
                .expect("bound application")
                .definition(&sample.definition);
            let Some(FunctionDef::Timeline(body)) = body else {
                unreachable!()
            };
            use TimelineTarget as T;
            match (&a.target, body) {
                (
                    Target::Property {
                        key:
                            PropertyKey::Selection {
                                member: StepTarget::Attachment { slot },
                            },
                        ..
                    },
                    Timeline::Attachment(keys),
                ) => {
                    if let Some(i) = at(keys, t, |k| k.time) {
                        record(&|| DiscreteWrite::attachment(&a.id, slot, t, &keys[i]));
                        slots.retain(|v| v.slot_id != slot);
                        slots.push(SlotSelection {
                            slot_id: slot,
                            placeholder_id: keys[i].placeholder_id.as_deref(),
                        });
                    }
                }
                (
                    Target::Timeline {
                        channel: T::DrawOrder,
                    },
                    Timeline::DrawOrder(keys),
                ) => {
                    if let Some(i) = at(keys, t, |k| k.time) {
                        apply_order(&mut record, &a.id, t, &keys[i]);
                    }
                }
                (
                    Target::Property {
                        key:
                            PropertyKey::Selection {
                                member: StepTarget::Sequence { mesh: id },
                            },
                        ..
                    },
                    Timeline::Sequence(keys),
                ) => {
                    if let Some(index) =
                        sequence_frame(self.sequence_lengths.get(id).copied().unwrap_or(1), keys, t)
                    {
                        record(&|| DiscreteWrite::sequence(&a.id, id, t, keys, index));
                        channels.sequences.insert(id.clone(), index);
                    }
                }
                (
                    Target::Timeline {
                        channel: T::SourceDeform { attachment: id },
                    },
                    Timeline::SourceDeform(keys),
                ) => {
                    if let Some(offsets) =
                        sample_packed_deform(keys, t, self.source_point_counts[id])?
                    {
                        channels.source_deforms.insert(id.clone(), offsets);
                    }
                }
                (
                    Target::Property {
                        key: PropertyKey::MeshGeometry { mesh: id },
                        ..
                    },
                    Timeline::MeshDeform(keys),
                ) => {
                    if let Some(offsets) = self.deforms[id].sample(keys, t) {
                        channels.deforms.insert(id.clone(), offsets);
                    }
                }
                // The motion host has already mixed local Warp displacements.
                (
                    Target::Property {
                        key: PropertyKey::WarpPoints { .. },
                        ..
                    },
                    Timeline::Warp(_),
                ) => {}
                _ => return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", &a.id)),
            }
        }
        if let Some((trace, ..)) = observation {
            trace.finish_motion_discrete(discrete_start);
        }
        // Keep the last write per channel, including an explicit neutral.
        written.reverse();
        written.sort_by_key(|&(i, c, _)| (i, c as u8));
        written.dedup_by_key(|&mut (i, c, _)| (i, c as u8));
        Ok(SkeletalSample {
            written,
            draw_order_written,
            locals,
            slots,
            channels,
        })
    }
    pub fn evaluate(
        &self,
        time: f32,
        skin_id: Option<&str>,
        preview: &PreviewValues,
        evaluator: &mut FrameEvaluator,
        out: &mut DrawableFrame,
    ) -> Result<(), Status> {
        self.evaluate_on(&self.document, time, skin_id, preview, evaluator, out)
    }
    pub fn evaluate_on(
        &self,
        document: &DocumentState,
        time: f32,
        skin_id: Option<&str>,
        preview: &PreviewValues,
        evaluator: &mut FrameEvaluator,
        out: &mut DrawableFrame,
    ) -> Result<(), Status> {
        if self.document.content_id() != document.content_id() {
            if self.document.id() != document.id() {
                return Err(Status::error(
                    "STALE_CLIP_BINDING",
                    "Document identity changed",
                ));
            }
            let motion = document
                .motion(&self.motion_id)
                .ok_or_else(|| Status::error("MISSING_CLIP", &self.motion_id))?;
            let new_targets: std::collections::HashMap<_, _> = track_targets(motion).collect();
            let bound = self
                .document
                .motion(&self.motion_id)
                .expect("bound skeletal motion");
            for (id, target) in track_targets(bound) {
                if !target.exists(document) || new_targets.get(id).is_some_and(|new| *new != target)
                {
                    return Err(Status::error("STALE_CLIP_BINDING", id));
                }
            }
            return Self::bind_clip(document, motion)?
                .evaluate(time, skin_id, preview, evaluator, out);
        }
        let rig = document.rig();
        let base =
            zipzi_core::evaluation::sample_bone_base(document, |id| preview.get(id).copied())?;
        let sample = if self.physics {
            SkeletalPlayer::new(self, document).advance_on_base(
                time,
                skin_id,
                &base,
                |id| preview.get(id).copied(),
                None,
            )?
        } else {
            self.sample_rig(rig, time, &base, None)?
        };
        let status = evaluator.evaluate_rig(document, preview, sample.pose(skin_id), out);
        if status.is_ok() {
            Ok(())
        } else {
            Err(status)
        }
    }
}

/// Sequential playback lands exactly on requested checkpoints. A backward seek resets
/// the constraint history and replays from setup in at most 1/60-second steps.
pub struct SkeletalPlayer<'a> {
    clip: &'a SkeletalClip,
    document: &'a DocumentState,
    skin: Option<String>,
    pub(crate) state: SkeletalState,
}

#[derive(Clone, Default)]
pub(crate) struct SkeletalState {
    pub(crate) time: Option<f64>,
    clock: f64,
    history: zipzi_core::skeleton::SkeletalPhysics,
    output: std::collections::HashMap<String, zipzi_core::skeleton::BonePhysicsOffset>,
}

impl SkeletalState {
    pub(crate) fn estimated_bytes(&self) -> usize {
        size_of::<Self>()
            + self.history.heap_bytes()
            + self.output.capacity()
                * size_of::<(String, zipzi_core::skeleton::BonePhysicsOffset)>()
            + self.output.keys().map(String::capacity).sum::<usize>()
            + 128
    }

    pub(crate) fn next_tick(&self) -> f64 {
        self.time.map_or(0., |t| t + 1. / 60.)
    }

    pub(crate) fn step(
        &mut self,
        clip: &SkeletalClip,
        next: f64,
        base: &[BoneLocal],
        skin: Option<&str>,
        drivers: Option<&zipzi_core::skeleton::CharacterInputs>,
    ) -> Result<(), Status> {
        let sample = clip.sample_rig(clip.document.rig(), next as f32, base, None)?;
        self.step_sample(clip, next, &sample, skin, drivers)
    }

    fn step_sample(
        &mut self,
        clip: &SkeletalClip,
        next: f64,
        sample: &SkeletalSample<'_>,
        skin: Option<&str>,
        drivers: Option<&zipzi_core::skeleton::CharacterInputs>,
    ) -> Result<(), Status> {
        let prepared = clip
            .document
            .prepared_rig()
            .map_err(Clone::clone)?
            .expect("bound rig");
        for (id, track) in &clip.channels.physics_resets {
            if reset_in_range(&track.keys, self.time.map(|t| t as f32), next as f32) {
                self.history.reset_constraint(id);
            }
        }
        let clock = self.clock + f64::from((next - self.time.unwrap_or(0.)) as f32);
        self.output = prepared.advance_physics(
            RigPoseInput {
                mesh_offsets: None,
                character_inputs: drivers,
                ..sample.pose(skin)
            },
            clock,
            &mut self.history,
        )?;
        self.clock = clock;
        self.time = Some(next);
        Ok(())
    }
}

impl SkeletalClip {
    pub fn player(&self) -> SkeletalPlayer<'_> {
        SkeletalPlayer::new(self, &self.document)
    }
}
impl<'a> SkeletalPlayer<'a> {
    fn new(clip: &'a SkeletalClip, document: &'a DocumentState) -> Self {
        Self {
            clip,
            document,
            skin: None,
            state: SkeletalState::default(),
        }
    }
    pub fn reset(&mut self) {
        self.state = SkeletalState::default();
    }
    pub fn advance_to(
        &mut self,
        time: f32,
        skin: Option<&str>,
    ) -> Result<SkeletalSample<'a>, Status> {
        let base = zipzi_core::evaluation::sample_bone_base(self.document, |_| None)?;
        self.advance_on_base(time, skin, &base, |_| None, None)
    }

    pub(crate) fn advance_on_base(
        &mut self,
        time: f32,
        skin: Option<&str>,
        base: &[BoneLocal],
        value: impl Fn(&str) -> Option<f32>,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<SkeletalSample<'a>, Status> {
        if !time.is_finite() || time < 0. {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected nonnegative seconds",
            ));
        }
        let rig = self.document.rig();
        if !self.clip.physics {
            return self
                .clip
                .sample_rig(rig, time, base, trace.map(|t| (t, 0, 1.)));
        }
        let drivers = zipzi_core::evaluation::sample_character_inputs(self.document, value, None)?;
        self.advance_physics(time, skin, base, drivers.as_ref(), trace)
    }

    pub(crate) fn advance_physics(
        &mut self,
        time: f32,
        skin: Option<&str>,
        base: &[BoneLocal],
        drivers: Option<&zipzi_core::skeleton::CharacterInputs>,
        trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<SkeletalSample<'a>, Status> {
        let rig = self.document.rig();
        let end = f64::from(time.min(self.clip.duration()));
        crate::replay::ReplaySteps::new(end as f32)
            .map_err(|e| Status::error("SKELETAL_SEEK", e.to_string()))?;
        if self.state.time.is_some_and(|t| t > end) || self.skin.as_deref() != skin {
            self.reset();
            self.skin = skin.map(str::to_owned);
        }
        // The final integration and display read the same authored channels.
        // A display past the clip end still samples its own unclamped time.
        while self.state.time != Some(end) {
            let next = self.state.next_tick().min(end);
            if next == f64::from(time) {
                break;
            }
            self.state.step(self.clip, next, base, skin, drivers)?;
        }
        let mut sample = self
            .clip
            .sample_rig(rig, time, base, trace.map(|t| (t, 0, 1.)))?;
        if self.state.time != Some(end) {
            self.state
                .step_sample(self.clip, end, &sample, skin, drivers)?;
        }
        sample.channels.physics.clone_from(&self.state.output);
        Ok(sample)
    }
}

/// Blend only authored channels before solving constraints and skinning.
/// Angles take the shorter arc, and discrete state changes at the midpoint.
impl<'a> SkeletalSample<'a> {
    pub(crate) fn from_base(locals: Vec<BoneLocal>) -> Self {
        Self {
            locals,
            written: vec![],
            draw_order_written: false,
            slots: vec![],
            channels: Default::default(),
        }
    }
    fn blend(&mut self, rig: Option<&Skeleton>, other: Self, w: f32, mode: MixMode) {
        if w == 0. {
            return;
        }
        let lerp = |a: f32, b: f32| {
            if w == 1. {
                b
            } else {
                MixMode::Override.apply(a, b, w)
            }
        };
        use zipzi_core::function::Contribution;
        for (i, c, raw) in other.written {
            let x = c.value(self.locals[i]);
            let y = c.value(other.locals[i]);
            let value = match c {
                _ if mode.for_delta(Contribution::bone(c)) != MixMode::Override => {
                    c.compose_weighted(x, raw, w)
                }
                BoneChannel::Rotation | BoneChannel::ShearX | BoneChannel::ShearY if w != 1. => {
                    x + ((y - x + 180.).rem_euclid(360.) - 180.) * w
                }
                _ => lerp(x, y),
            };
            c.set(&mut self.locals[i], value);
        }
        let a = &mut self.channels;
        let b = other.channels;
        if w >= 0.5 {
            for selection in other.slots {
                self.slots.retain(|old| old.slot_id != selection.slot_id);
                self.slots.push(selection);
            }
            if other.draw_order_written {
                self.draw_order_written = true;
                a.draw_order = b.draw_order;
                a.mesh_draw_order = b.mesh_draw_order;
            }
            a.sequences.extend(b.sequences);
            if !b.skins.is_empty() {
                a.skins = b.skins;
            }
        }
        for slot in rig.into_iter().flat_map(|rig| &rig.slots) {
            let Some(weights) = b.color_weights.get(&slot.id) else {
                continue;
            };
            let old = a.color_weights.entry(slot.id.clone()).or_default();
            for (i, &weight) in weights.iter().enumerate() {
                if weight == 0. {
                    continue;
                }
                old[i] = lerp(old[i], weight);
                if i < 4 {
                    let color = a.colors.entry(slot.id.clone()).or_insert(slot.color);
                    color[i] = lerp(color[i], b.colors[&slot.id][i]);
                } else {
                    let color = a
                        .dark_colors
                        .entry(slot.id.clone())
                        .or_insert(slot.dark_color.unwrap_or_default());
                    color[i - 4] = lerp(color[i - 4], b.dark_colors[&slot.id][i - 4]);
                }
            }
        }
        for (left, right) in [
            (&mut a.deforms, b.deforms),
            (&mut a.source_deforms, b.source_deforms),
        ] {
            for (id, values) in right {
                let old = left.entry(id).or_insert_with(|| vec![0.; values.len()]);
                for (x, y) in old.iter_mut().zip(values) {
                    *x = mode.for_delta(Contribution::Offset).apply(*x, y, w);
                }
            }
        }
        for c in rig.into_iter().flat_map(|rig| &rig.constraints) {
            let Some(next) = b.constraints.get(&c.id) else {
                continue;
            };
            let old = a.constraints.entry(c.id.clone()).or_default();
            for (key, &base) in &c.setup {
                let Some(&y) = next.get(key) else {
                    continue;
                };
                let x = *old.get(key).unwrap_or(&base);
                use zipzi_core::skeleton::ConstraintChannel::*;
                old.insert(
                    *key,
                    if matches!(key, BendPositive | Stretch | Compress) {
                        if w >= 0.5 {
                            y
                        } else {
                            x
                        }
                    } else {
                        lerp(x, y)
                    },
                );
            }
        }
        a.physics.extend(b.physics);
    }
}

#[derive(Default)]
pub(crate) struct SkeletalLibrary {
    clips: std::collections::HashMap<String, SkeletalClip>,
}
impl SkeletalLibrary {
    /// Bind only registered motions that occur in this queue. Ordinary motion-only
    /// documents take the existing frame path without allocating a rig pose.
    pub(crate) fn sample<'a>(
        &'a mut self,
        document: &DocumentState,
        positions: &[crate::MotionPlaybackPosition],
        weights: &[f32],
        base: &[BoneLocal],
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<Option<SkeletalSample<'a>>, Status> {
        let rig = document.rig();
        let mut selected = Vec::new();
        for (i, p) in positions.iter().enumerate() {
            let id = &p.motion_id;
            if !self.clips.contains_key(id) {
                if document
                    .motion(id)
                    .is_none_or(|clip| clip.skeletal.is_none() && !has_rig_calls(document, id))
                {
                    continue;
                }
                self.clips
                    .insert(id.clone(), SkeletalClip::bind_motion(document, id)?);
            }
            let weight = weights.get(i).copied().unwrap_or(1.);
            if weight > 0. {
                selected.push((id, p.local_time, weight, i));
            }
        }
        if selected.is_empty() {
            return Ok(None);
        }
        if let [(id, time, 1., slot)] = selected.as_slice() {
            let clip = &self.clips[*id];
            return clip
                .sample_rig(rig, *time, base, trace.map(|t| (t, *slot, 1.)))
                .map(Some);
        }
        // For blended clips report the actual incoming and outgoing pose,
        // including shortest-angle interpolation and earlier activations.
        let bone_indices = trace.as_ref().map(|_| {
            rig.into_iter()
                .flat_map(|r| &r.bones)
                .enumerate()
                .map(|(i, bone)| (bone.id.as_str(), i))
                .collect::<std::collections::HashMap<_, _>>()
        });
        let mut result = SkeletalSample::from_base(base.to_vec());
        for (id, time, w, slot) in selected {
            let start = trace.as_ref().map_or(0, |t| t.contributions.len());
            let sample = self.clips[id].sample_rig(
                rig,
                time,
                base,
                trace.as_deref_mut().map(|t| (t, slot, w)),
            )?;
            if let Some(t) = trace.as_deref_mut() {
                for c in &mut t.contributions[start..] {
                    let source = &t.sources[c.source];
                    if let (Some(target), Some(Channel::Bone(ch))) =
                        (&source.target, source.channel)
                    {
                        c.before = bone_indices
                            .as_ref()
                            .and_then(|indices| indices.get(target.as_str()))
                            .map(|&i| ch.value(result.locals[i]));
                    } else if let (Some(target), Some(Channel::Constraint(ch))) =
                        (&source.target, source.channel)
                    {
                        c.before = result
                            .channels
                            .constraints
                            .get(target)
                            .and_then(|v| v.get(&ch))
                            .copied()
                            .or_else(|| {
                                document
                                    .skeletal_constraint(target)?
                                    .setup
                                    .get(&ch)
                                    .copied()
                            });
                    }
                }
            }
            let mode =
                document.function_mix_or_default(zipzi_core::state::PropertyHost::Motion(id));
            result.blend(rig, sample, w, mode);
            if let Some(t) = trace.as_deref_mut() {
                for c in &mut t.contributions[start..] {
                    let source = &t.sources[c.source];
                    if let (Some(target), Some(Channel::Bone(ch))) =
                        (&source.target, source.channel)
                    {
                        c.after = bone_indices
                            .as_ref()
                            .and_then(|indices| indices.get(target.as_str()))
                            .map(|&i| ch.value(result.locals[i]));
                    } else if let (Some(target), Some(Channel::Constraint(ch))) =
                        (&source.target, source.channel)
                    {
                        c.after = result
                            .channels
                            .constraints
                            .get(target)
                            .and_then(|v| v.get(&ch))
                            .copied();
                    }
                }
            }
        }
        Ok(Some(result))
    }
}

#[cfg(test)]
mod discrete_blend {
    use super::*;
    #[test]
    fn draw_order_switches_as_one_track_even_when_the_key_restores_setup() {
        for (written, weight, reset) in [(false, 1., false), (true, 0.49, false), (true, 0.5, true)]
        {
            let mut lower = SkeletalSample::from_base(vec![]);
            lower.draw_order_written = true;
            lower.channels.draw_order.insert("slot".into(), 2);
            lower.channels.mesh_draw_order.insert("mesh".into(), 3);
            let mut upper = SkeletalSample::from_base(vec![]);
            upper.draw_order_written = written;
            lower.blend(None, upper, weight, MixMode::Override);
            assert_eq!(lower.channels.draw_order.is_empty(), reset);
            assert_eq!(lower.channels.mesh_draw_order.is_empty(), reset);
        }
    }

    #[test]
    fn sparse_motion_preserves_unwritten_channels() {
        for weight in [0.49, 0.5, 1.] {
            let mut lower = SkeletalSample::from_base(vec![BoneLocal::default()]);
            lower.locals[0].x = 7.;
            lower.locals[0].y = 4.;
            lower.channels.deforms.insert("mesh".into(), vec![3., 4.]);
            lower.channels.sequences.insert("eye".into(), 0);
            lower.slots.push(SlotSelection {
                slot_id: "eyes",
                placeholder_id: None,
            });
            let mut upper = SkeletalSample::from_base(vec![BoneLocal::default()]);
            upper.written.push((0, BoneChannel::Y, 0.));
            upper.channels.sequences.insert("eye2".into(), 1);
            lower.blend(None, upper, weight, MixMode::Override);
            assert_eq!(lower.locals[0].x, 7.);
            assert_eq!(lower.locals[0].y, 4. - 4. * weight);
            assert_eq!(lower.channels.deforms["mesh"], [3., 4.]);
            assert_eq!(lower.channels.sequences["eye"], 0);
            assert_eq!(lower.channels.sequences.contains_key("eye2"), weight >= 0.5);
            assert_eq!(lower.slots.len(), 1);
        }
    }
}
