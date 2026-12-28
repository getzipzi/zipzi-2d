//! Sample native skeletal animation tracks against an immutable document.
use zipzi_contract::document::NumericBinding;
pub use zipzi_contract::skeleton::{AttachmentKey, BoneChannel, SkeletalEvent};
use zipzi_core::{
    document::{MotionClipView, MotionEvent, MotionTrackTarget, MotionTrackView},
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
pub use zipzi_eval::deformation::{sample_packed_deform, BoundDeform, BoundSource};
pub use zipzi_eval::deformation::{visit_mesh_deform_offsets, visit_mesh_influence_offsets};
use zipzi_eval::mixing::{BoneFades, Envelope};

use zipzi_core::curve::sequence_frame;
pub use zipzi_core::curve::{sample_scalar_curve, sample_scalar_edge};
use zipzi_eval::curve::at;
use zipzi_eval::model::{CallTarget, GeometryTargets, GeometryTracks};
pub(crate) use zipzi_eval::physics::reset_in_range;

/// Sample native and linked offsets together for a pose whose bone worlds
/// have already been evaluated. Do not replay physics a second time.
pub fn sample_mesh_deform_channels(
    doc: &DocumentState,
    motion: &MotionClipView,
    time: f32,
) -> Result<RigPoseChannels, Status> {
    if motion
        .skeletal
        .as_ref()
        .is_none_or(|s| s.channels.deforms.is_empty() && s.channels.source_deforms.is_empty())
        && !has_rig_calls(doc, &motion.id)
    {
        return Ok(RigPoseChannels::default());
    }
    let clip = SkeletalClip::bind_clip(doc, motion)?;
    let base = zipzi_core::evaluation::sample_bone_base(doc, |_| None)?;
    Ok(clip.sample_rig(doc.rig(), time, &base, None)?.channels)
}

/// Sample only the imported geometry channels used by the Timeline's rigid Mesh input.
pub fn sample_rigid_mesh_channels(
    doc: &DocumentState,
    motion: &MotionClipView,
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
    scalars: zipzi_eval::model::ScalarPlan,
    fades: BoneFades,
    fps: f32,
    restricted: bool,
    call_targets: Vec<Option<CallTarget>>,
    geometry: GeometryTracks,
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
                    PropertyKey::WarpAppearance { deformer, .. } => {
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
            Self::Warp(id) => document.transform(id).is_some(),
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

fn track_targets(motion: &MotionClipView) -> impl Iterator<Item = (&str, TrackTarget<'_>)> {
    motion.all_tracks().map(|track| {
        let target = match track {
            MotionTrackView::Numeric(NumericBinding::Motion(t)) => TrackTarget::Motion(&t.target),
            MotionTrackView::Numeric(NumericBinding::Rig(t)) => {
                TrackTarget::Scalar(&t.target, t.channel)
            }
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

    pub(crate) fn bind_clip(
        document: &DocumentState,
        motion: &MotionClipView,
    ) -> Result<Self, Status> {
        let rig = document.rig();
        let calls = has_rig_calls(document, &motion.id);
        let clip = match &motion.skeletal {
            Some(m) => m.channels.clone(),
            None if calls => Default::default(),
            None => return Err(Status::error("MISSING_CLIP", &motion.id)),
        };
        let prepared = document.prepared_rig().map_err(Clone::clone)?;
        let scalars = zipzi_eval::model::ScalarPlan::for_clip(
            prepared.map(|r| r.binding()),
            &motion.id,
            &clip,
            motion.fps,
        )?;
        let evaluation = document.prepared_evaluation().map_err(Clone::clone)?;
        let mesh = |i: usize| document.mesh(&document.mesh_order()[i]).unwrap();
        let geometry = if GeometryTargets::needed(&clip) {
            evaluation.geometry_targets(document).bind(&clip, mesh)?
        } else {
            GeometryTracks::default()
        };
        let call_targets = if calls {
            document
                .function_applications(&motion.id)
                .map(|a| {
                    CallTarget::bind(
                        &a.target,
                        || {
                            let program = document.function_program().expect("bound application");
                            let instance = &program.instances()[&motion.id];
                            let (id, _) =
                                program.output_leaf(&instance.function_id, &a.output_id)?;
                            let Some(FunctionDef::Timeline(Timeline::SourceDeform(keys))) =
                                program.definition(id)
                            else {
                                return Err(Status::error("INVALID_DEFORM", id));
                            };
                            BoundSource::bind(keys)
                        },
                        prepared.map(|r| r.binding()),
                        || evaluation.geometry_targets(document),
                        mesh,
                    )
                })
                .collect::<Result<_, _>>()?
        } else {
            Vec::new()
        };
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
            fades: crate::playback::bone_fades(document, &motion.id),
            call_targets,
            source_events: motion.events.clone(),
            scalars,
            fps: motion.fps,
            restricted: motion.restricted_beziers,
            geometry,
            events: Default::default(),
            last_event_time,
            duration,
        })
    }
    /// Adopt new curve data if the cached rig indices, deform layouts and events
    /// still describe this clip. On a mismatch the caller binds it from scratch.
    pub(crate) fn update_clip(
        &mut self,
        document: &DocumentState,
        motion: &MotionClipView,
    ) -> bool {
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
        self.restricted = motion.restricted_beziers;
        let next = &skeletal.channels;
        if self.fps == motion.fps && std::sync::Arc::ptr_eq(next, &self.channels) {
            return true;
        }
        if self.channels.scalars.len() != next.scalars.len()
            || self
                .channels
                .scalars
                .iter()
                .zip(&next.scalars)
                .any(|(old, new)| old.target != new.target || old.channel != new.channel)
        {
            return false;
        }
        let Ok(rig) = document.prepared_rig() else {
            return false;
        };
        let Ok(scalars) = zipzi_eval::model::ScalarPlan::for_clip(
            rig.map(|r| r.binding()),
            &motion.id,
            next,
            motion.fps,
        ) else {
            return false;
        };
        self.geometry = if GeometryTargets::needed(next) {
            let Ok(evaluation) = document.prepared_evaluation() else {
                return false;
            };
            let Ok(binding) = evaluation
                .geometry_targets(document)
                .bind(next, |i| document.mesh(&document.mesh_order()[i]).unwrap())
            else {
                return false;
            };
            binding
        } else {
            GeometryTracks::default()
        };
        self.fps = motion.fps;
        self.scalars = scalars;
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
        observation: Option<(&mut crate::FunctionTrace, usize, f32)>,
    ) -> Result<SkeletalSample<'_>, Status> {
        let mut sample = self.sample_layer(rig, time, base, observation)?;
        sample.finish_direct(rig, base);
        Ok(sample)
    }
    fn sample_layer(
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
        for (ordinal, channel, index, v) in self.scalars.samples(time, self.restricted, |i| {
            self.filter
                .as_ref()
                .is_none_or(|f| f.includes_track(&data.scalars[i].id))
        }) {
            let t = &data.scalars[ordinal];
            apply_scalar(&t.id, channel, &t.target, index, v);
        }
        let calls = if !self.call_targets.is_empty() {
            crate::motion_tracks::motion_calls(
                &self.document,
                &self.motion_id,
                time,
                self.editing_samples.as_deref(),
            )?
        } else {
            Vec::new()
        };
        for (ordinal, a, s) in &calls {
            if let (Some((target, channel)), Some(v)) = (a.target.skeletal_channel(), s.scalar()) {
                let Some(CallTarget::Scalar(index)) = self.call_targets[*ordinal] else {
                    unreachable!()
                };
                apply_scalar(&a.id, channel, target, index, v);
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
        let mut slots = Vec::new();
        let order = zipzi_eval::model::sample_discrete(
            data,
            time,
            |id| self.filter.as_ref().is_none_or(|f| f.includes_track(id)),
            |t, key| {
                record(&|| DiscreteWrite::attachment(&t.id, &t.slot, time, key));
                slots.push(SlotSelection {
                    slot_id: &t.slot,
                    placeholder_id: key.placeholder_id.as_deref(),
                });
            },
        );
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
        if let Some(key) = order {
            apply_order(&mut record, &data.draw_order.id, time, key);
        }
        for ((id, track), &len) in data.sequences.iter().zip(self.geometry.lengths()) {
            if self
                .filter
                .as_ref()
                .is_some_and(|f| !f.includes_track(&track.id))
            {
                continue;
            }
            if let Some(index) = sequence_frame(len, &track.keys, time) {
                record(&|| DiscreteWrite::sequence(&track.id, id, time, &track.keys, index));
                channels.sequences.insert(id.clone(), index);
            }
        }
        for (id, (n, source)) in data.source_deforms.keys().zip(self.geometry.points()) {
            if let Some(offsets) = source.sample(time, *n)? {
                channels.source_deforms.insert(id.clone(), offsets);
            }
        }
        for ((id, track), bound) in data.deforms.iter().zip(self.geometry.native()) {
            if let Some(offsets) = bound.sample(&track.keys, time) {
                channels.deforms.insert(id.clone(), offsets);
            }
        }
        for (ordinal, a, sample) in calls {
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
                    let Some(CallTarget::Sequence(len)) = self.call_targets[ordinal] else {
                        unreachable!()
                    };
                    if let Some(index) = sequence_frame(len, keys, t) {
                        record(&|| DiscreteWrite::sequence(&a.id, id, t, keys, index));
                        channels.sequences.insert(id.clone(), index);
                    }
                }
                (
                    Target::Timeline {
                        channel: T::SourceDeform { attachment: id },
                    },
                    Timeline::SourceDeform(_),
                ) => {
                    let Some(CallTarget::Source(n, source)) = &self.call_targets[ordinal] else {
                        unreachable!()
                    };
                    if let Some(offsets) = source.sample(t, *n)? {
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
                    let Some(CallTarget::Native(bound)) = &self.call_targets[ordinal] else {
                        unreachable!()
                    };
                    if let Some(offsets) = bound.sample(keys, t) {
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
        zipzi_eval::time::editing_tick(self.time)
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
        let clock = zipzi_eval::time::integration_clock(self.clock, self.time, next);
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
        crate::replay::steps(end as f32)
            .map_err(|e| Status::error("SKELETAL_SEEK", e.to_string()))?;
        if self.state.time.is_some_and(|t| t > end) || self.skin.as_deref() != skin {
            self.reset();
            self.skin = skin.map(str::to_owned);
        }
        // The final integration and display read the same authored channels.
        // A display past the clip end still samples its own unclamped time.
        use zipzi_eval::time::{editing_steps, EditingTail};
        for (_, next) in editing_steps(self.state.time, end, EditingTail::Include) {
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
    /// A sample with stepped slot selections borrows the bound clip.
    /// Otherwise the geometry workspace can retain the pose without copying it.
    pub(crate) fn into_unborrowed(self) -> Option<SkeletalSample<'static>> {
        self.slots.is_empty().then(|| SkeletalSample {
            locals: self.locals,
            written: self.written,
            draw_order_written: self.draw_order_written,
            slots: vec![],
            channels: self.channels,
        })
    }
    pub(crate) fn from_base(locals: Vec<BoneLocal>) -> Self {
        Self {
            locals,
            written: vec![],
            draw_order_written: false,
            slots: vec![],
            channels: Default::default(),
        }
    }
    fn finish_direct(&mut self, rig: Option<&Skeleton>, base: &[BoneLocal]) {
        if let Some(rig) = rig {
            for &(i, _, _) in &self.written {
                zipzi_eval::shape::finish_motion(&rig.bones[i], &mut self.locals[i], || base[i]);
            }
        }
    }
    fn blend(
        &mut self,
        rig: Option<&Skeleton>,
        other: Self,
        envelope: Envelope,
        fades: &BoneFades,
        mode: MixMode,
    ) {
        let w = envelope.contribution();
        let mix = zipzi_eval::mixing::Blend { weight: w, mode };
        for &(i, c, raw) in &other.written {
            let x = c.value(self.locals[i]);
            let y = c.value(other.locals[i]);
            let weight = envelope.bone(fades, i, c, w);
            let value = zipzi_eval::mixing::Blend { weight, mode }.bone(c, x, y, raw);
            c.set(&mut self.locals[i], value);
        }
        self.written.extend(other.written);
        if w == 0. {
            return;
        }
        let a = &mut self.channels;
        let b = other.channels;
        if mix.discrete() {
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
                old[i] = mix.scalar(old[i], weight);
                if i < 4 {
                    let color = a.colors.entry(slot.id.clone()).or_insert(slot.color);
                    color[i] = mix.scalar(color[i], b.colors[&slot.id][i]);
                } else {
                    let color = a
                        .dark_colors
                        .entry(slot.id.clone())
                        .or_insert(slot.dark_color.unwrap_or_default());
                    color[i - 4] = mix.scalar(color[i - 4], b.dark_colors[&slot.id][i - 4]);
                }
            }
        }
        for (left, right) in [
            (&mut a.deforms, b.deforms),
            (&mut a.source_deforms, b.source_deforms),
        ] {
            for (id, values) in right {
                mix.offsets(left.entry(id).or_default(), &values);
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
                old.insert(*key, mix.constraint(*key, x, y));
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
        envelopes: &[Envelope],
        base: &[BoneLocal],
        mut trace: Option<&mut crate::FunctionTrace>,
    ) -> Result<Option<SkeletalSample<'a>>, Status> {
        if envelopes.len() < positions.len() {
            return Err(Status::error(
                "INVALID_MOTION_FADE",
                "Missing motion envelope",
            ));
        }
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
            let weight = envelopes[i].contribution();
            if weight > 0. || !self.clips[id].fades.is_empty() {
                selected.push((id, p.local_time, weight, i));
            }
        }
        if selected.is_empty() {
            return Ok(None);
        }
        if let [(id, time, 1., slot)] = selected.as_slice() {
            let clip = &self.clips[*id];
            if clip.fades.is_empty() || !envelopes[*slot].enabled {
                return clip
                    .sample_rig(rig, *time, base, trace.map(|t| (t, *slot, 1.)))
                    .map(Some);
            }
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
            let sample = self.clips[id].sample_layer(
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
            let fades = &self.clips[id].fades;
            result.blend(rig, sample, envelopes[slot], fades, mode);
            if let Some(t) = trace.as_deref_mut() {
                for c in &mut t.contributions[start..] {
                    let source = &t.sources[c.source];
                    if let (Some(target), Some(Channel::Bone(ch))) =
                        (&source.target, source.channel)
                    {
                        if let Some(&i) = bone_indices
                            .as_ref()
                            .and_then(|indices| indices.get(target.as_str()))
                        {
                            c.weight = Some(envelopes[slot].bone(fades, i, ch, w));
                        }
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
        result.finish_direct(rig, base);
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
            lower.blend(
                None,
                upper,
                Envelope::fixed(weight),
                &Default::default(),
                MixMode::Override,
            );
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
            lower.blend(
                None,
                upper,
                Envelope::fixed(weight),
                &Default::default(),
                MixMode::Override,
            );
            assert_eq!(lower.locals[0].x, 7.);
            assert_eq!(lower.locals[0].y, f64::from(4. - 4. * weight));
            assert_eq!(lower.channels.deforms["mesh"], [3., 4.]);
            assert_eq!(lower.channels.sequences["eye"], 0);
            assert_eq!(lower.channels.sequences.contains_key("eye2"), weight >= 0.5);
            assert_eq!(lower.slots.len(), 1);
        }
    }
}
