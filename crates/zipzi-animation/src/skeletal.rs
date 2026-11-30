//! Sample native skeletal animation tracks against an immutable document.
pub use zipzi_contract::skeleton::{AttachmentKey, BoneChannel, SkeletalEvent};
use zipzi_core::{
    document::{MotionClip, MotionEvent, MotionTrackTarget},
    skeleton::{
        BoneLocal, Channel, DeformKey, MeshInfluenceOffset, MeshVertexOffset, RigPoseChannels,
        RigPoseInput, ScalarCurve, SkeletalChannels, Skeleton, SlotSelection,
    },
    state::DocumentState,
    DrawableFrame, FrameEvaluator, PreviewValues, Status, VertexId,
};

pub(crate) fn reset_in_range(
    keys: &[zipzi_core::skeleton::PhysicsResetKey],
    previous: Option<f32>,
    through: f32,
) -> bool {
    let start = previous.map_or(0, |time| keys.partition_point(|key| key.time <= time));
    keys.get(start).is_some_and(|key| key.time <= through)
}

/// Sample a stored skeletal scalar curve, using the caller's baseline before its first key.
pub fn sample_scalar_curve(curve: &ScalarCurve, time: f32, before_first: f32) -> f32 {
    if time < curve.initial.time {
        return before_first;
    }
    let i = curve.segments.partition_point(|s| s.end.time <= time);
    let start = i
        .checked_sub(1)
        .map_or(curve.initial, |n| curve.segments[n].end);
    let Some(segment) = curve.segments.get(i) else {
        return start.value;
    };
    if segment.stepped {
        return start.value;
    }
    let mut left = start;
    for right in segment.samples(start).chain(std::iter::once(segment.end)) {
        if right.time >= time && right.time > left.time {
            return left.value
                + (right.value - left.value) * ((time - left.time) / (right.time - left.time));
        }
        left = right;
    }
    segment.end.value
}
fn at<K>(keys: &[K], time: f32, key_time: impl Fn(&K) -> f32) -> Option<usize> {
    keys.partition_point(|k| key_time(k) <= time).checked_sub(1)
}

/// Visit the contributions of both neighboring authored Mesh keyframes. The
/// caller accumulates them by stable vertex ID, with missing offsets equal to zero.
pub fn visit_mesh_deform_offsets(
    keys: &[DeformKey],
    time: f32,
    mut visit: impl FnMut(MeshVertexOffset, f32),
) {
    for (key, weight) in mesh_key_weights(keys, time) {
        for offset in key.vertex_offsets.iter().flat_map(|offsets| offsets.iter()) {
            visit(*offset, weight);
        }
    }
}

pub fn visit_mesh_influence_offsets(
    keys: &[DeformKey],
    time: f32,
    mut visit: impl FnMut(MeshInfluenceOffset, f32),
) {
    for (key, weight) in mesh_key_weights(keys, time) {
        for offset in key
            .influence_offsets
            .iter()
            .flat_map(|offsets| offsets.iter())
        {
            visit(*offset, weight);
        }
    }
}

fn mesh_key_weights(keys: &[DeformKey], time: f32) -> impl Iterator<Item = (&DeformKey, f32)> {
    at(keys, time, |key| key.time)
        .into_iter()
        .flat_map(move |index| {
            let a = &keys[index];
            let b = keys.get(index + 1);
            let mix = b.map_or(0., |b| (time - a.time) / (b.time - a.time));
            std::iter::once((a, 1. - mix))
                .chain(b.map(|b| (b, mix)))
                .filter(|&(_, weight)| weight != 0.)
        })
}

fn sequence_frame(
    count: usize,
    keys: &[zipzi_core::skeleton::SequenceKey],
    time: f32,
) -> Option<usize> {
    let i = at(keys, time, |k| k.time)?;
    let k = &keys[i];
    use zipzi_core::skeleton::SequenceMode::*;
    let steps = if k.mode == Hold || k.delay == 0. {
        0
    } else {
        ((time - k.time) / k.delay + 0.00001).floor() as usize
    };
    let n = k.index.saturating_add(steps);
    Some(match k.mode {
        Hold | Once => n.min(count - 1),
        OnceReverse => count - 1 - n.min(count - 1),
        Loop => n % count,
        LoopReverse => count - 1 - n % count,
        Pingpong | PingpongReverse if count == 1 => 0,
        Pingpong | PingpongReverse => {
            let period = 2 * (count - 1);
            let pos = (n % period
                + if k.mode == PingpongReverse {
                    count - 1
                } else {
                    0
                })
                % period;
            pos.min(period - pos)
        }
    })
}

fn sample_packed_deform(
    a: &DeformKey,
    next: Option<&DeformKey>,
    time: f32,
    offsets: &mut [f32],
) -> Result<(), Status> {
    // Each key stores only a contiguous range of the complete offset array.
    let mut add = |key: &DeformKey, weight: f32| {
        let range = key.offset..key.offset.saturating_add(key.values.len());
        let out = offsets
            .get_mut(range)
            .ok_or_else(|| Status::error("INVALID_DEFORM", &key.id))?;
        for (dst, value) in out.iter_mut().zip(&key.values) {
            *dst += value * weight;
        }
        Ok::<_, Status>(())
    };
    if let Some(b) = next {
        let mix = a.interpolation.as_ref().map_or_else(
            || (time - a.time) / (b.time - a.time),
            |curve| sample_scalar_curve(curve, time, curve.initial.value),
        );
        add(a, 1. - mix)?;
        add(b, mix)
    } else {
        add(a, 1.)
    }
}

/// Sample only the imported geometry channels used by the Timeline's rigid Mesh input.
pub fn sample_rigid_mesh_channels(
    rig: &Skeleton,
    motion: &MotionClip,
    member: &zipzi_core::skeleton::SlotMember,
    vertex_count: usize,
    time: f32,
) -> Result<Option<RigPoseChannels>, Status> {
    let id = member.deform_source();
    let data = motion.skeletal.as_ref().map(|motion| &motion.channels);
    let sequence = data.and_then(|tracks| tracks.sequences.get(id));
    let deform = data.and_then(|tracks| tracks.source_deforms.get(id));
    if member.sequence().is_none() && deform.is_none() {
        return Ok(None);
    }
    let mut channels = RigPoseChannels::default();
    if let Some(frame) = sequence.and_then(|track| {
        sequence_frame(
            rig.slot_member(id)
                .and_then(|(_, m)| m.sequence())
                .map_or(1, |s| s.frames.len()),
            &track.keys,
            time,
        )
    }) {
        channels.sequences.insert(id.to_owned(), frame);
    }
    if let Some(keys) = deform.map(|track| &track.keys) {
        if let Some(i) = at(keys, time, |key| key.time) {
            let mut offsets = vec![0.; vertex_count * 2];
            sample_packed_deform(&keys[i], keys.get(i + 1), time, &mut offsets)?;
            channels.source_deforms.insert(id.to_owned(), offsets);
        }
    }
    Ok(Some(channels))
}

#[derive(Debug, Clone)]
enum DeformLayout {
    Vertex(std::collections::HashMap<VertexId, usize>),
    Influence(std::collections::HashMap<(VertexId, u32), usize>),
}

#[derive(Debug, Clone)]
struct BoundDeform {
    size: usize,
    layout: DeformLayout,
}
#[derive(Debug, Clone)]
pub struct SkeletalClip {
    document: DocumentState,
    motion_id: String,
    channels: std::sync::Arc<SkeletalChannels>,
    source_events: zipzi_core::SharedVec<MotionEvent>,
    targets: Vec<usize>,
    deforms: std::collections::HashMap<String, BoundDeform>,
    sequence_lengths: std::collections::HashMap<String, usize>,
    source_sizes: std::collections::HashMap<String, usize>,
    events: std::sync::Arc<std::sync::OnceLock<Vec<SkeletalEvent>>>,
    last_event_time: f32,
    duration: f32,
    physics: bool,
}
pub struct SkeletalSample<'a> {
    pub locals: Vec<BoneLocal>,
    pub slots: Vec<SlotSelection<'a>>,
    pub channels: RigPoseChannels,
}
impl SkeletalSample<'_> {
    pub fn pose<'a>(&'a self, skin_id: Option<&'a str>) -> RigPoseInput<'a> {
        RigPoseInput {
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
    Bone(&'a str),
    Slot(&'a str),
    Constraint(&'a str),
    Mesh(&'a str),
    Member(&'a str),
    DrawOrder {
        slots: std::collections::BTreeSet<&'a str>,
        meshes: std::collections::BTreeSet<&'a str>,
    },
}

impl TrackTarget<'_> {
    fn exists(&self, document: &DocumentState) -> bool {
        match self {
            Self::Motion(MotionTrackTarget::Parameter { parameter_id }) => {
                document.parameter(parameter_id).is_some()
            }
            Self::Motion(MotionTrackTarget::PartOpacity { part_id }) => {
                document.part(part_id).is_some()
            }
            Self::Motion(_) => true,
            Self::Bone(id) => document.bone(id).is_some(),
            Self::Slot(id) => document.slot(id).is_some(),
            Self::Constraint(id) => document.skeletal_constraint(id).is_some(),
            Self::Mesh(id) => document.mesh(id).is_some(),
            Self::Member(id) => document.slot_member(id).is_some(),
            Self::DrawOrder { slots, meshes } => {
                slots.iter().all(|id| document.slot(id).is_some())
                    && meshes.iter().all(|id| {
                        document.mesh(id).is_some() && document.slot_for_mesh(id).is_none()
                    })
            }
        }
    }
}

fn track_targets<'a>(
    document: &'a DocumentState,
    motion: &'a MotionClip,
) -> impl Iterator<Item = (&'a str, TrackTarget<'a>)> {
    motion
        .tracks
        .iter()
        .map(|track| (track.id.as_str(), TrackTarget::Motion(&track.target)))
        .chain(
            motion
                .skeletal
                .iter()
                .flat_map(|s| skeletal_track_targets(document, &s.channels)),
        )
}

fn skeletal_track_targets<'a>(
    document: &'a DocumentState,
    channels: &'a SkeletalChannels,
) -> impl Iterator<Item = (&'a str, TrackTarget<'a>)> {
    channels
        .scalars
        .iter()
        .map(|track| {
            let target = match track.channel {
                Channel::Bone(_) => TrackTarget::Bone(&track.target),
                Channel::Constraint(_) => TrackTarget::Constraint(&track.target),
                _ => TrackTarget::Slot(&track.target),
            };
            (track.id.as_str(), target)
        })
        .chain(
            channels
                .attachments
                .iter()
                .map(|track| (track.id.as_str(), TrackTarget::Slot(&track.slot))),
        )
        .chain(
            channels
                .physics_resets
                .iter()
                .map(|(id, track)| (track.id.as_str(), TrackTarget::Constraint(id))),
        )
        .chain(
            channels
                .sequences
                .iter()
                .map(|(id, track)| (track.id.as_str(), TrackTarget::Member(id))),
        )
        .chain(
            channels
                .source_deforms
                .iter()
                .map(|(id, track)| (track.id.as_str(), TrackTarget::Member(id))),
        )
        .chain(channels.deforms.iter().map(|(id, track)| {
            let target = if document.mesh(id).is_some() {
                TrackTarget::Mesh(id)
            } else {
                TrackTarget::Member(id)
            };
            (track.id.as_str(), target)
        }))
        .chain((!channels.draw_order.id.is_empty()).then(|| {
            (
                channels.draw_order.id.as_str(),
                TrackTarget::DrawOrder {
                    slots: channels
                        .draw_order
                        .keys
                        .iter()
                        .flat_map(|key| key.values.keys().map(String::as_str))
                        .collect(),
                    meshes: channels
                        .draw_order
                        .keys
                        .iter()
                        .flat_map(|key| key.mesh_values.keys().map(String::as_str))
                        .collect(),
                },
            )
        }))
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
        let clip = &motion
            .skeletal
            .as_ref()
            .ok_or_else(|| Status::error("MISSING_CLIP", &motion.id))?
            .channels;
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
        let targets = clip
            .scalars
            .iter()
            .map(|t| {
                match t.channel {
                    Channel::Bone(_) => bones.get(&t.target),
                    Channel::Constraint(_) => constraints.get(&t.target),
                    _ => slots.get(&t.target),
                }
                .copied()
                .ok_or_else(|| Status::error("INVALID_SKELETAL_CLIP", &t.target))
            })
            .collect::<Result<_, _>>()?;
        let members: std::collections::HashMap<_, _> = rig
            .into_iter()
            .flat_map(Skeleton::members)
            .filter(|member| clip.source_deforms.contains_key(member.target_id()))
            .map(|m| (m.target_id(), m))
            .collect();
        let sequence_lengths = rig
            .into_iter()
            .flat_map(Skeleton::members)
            .filter_map(|m| Some((m.target_id().to_owned(), m.sequence()?.frames.len())))
            .collect();
        let deforms = clip
            .deforms
            .keys()
            .map(|id| {
                if let Some(mesh) = document.mesh(id) {
                    let (size, layout) = if let Some(skinning) = &mesh.skinning {
                        let vertices: std::collections::HashMap<_, _> = skinning
                            .vertices
                            .iter()
                            .map(|vertex| (vertex.vertex_id, &vertex.influences))
                            .collect();
                        let slots: std::collections::HashMap<_, _> = mesh
                            .vertex_ids
                            .iter()
                            .flat_map(|id| {
                                vertices[id]
                                    .iter()
                                    .map(move |influence| (*id, influence.id))
                            })
                            .enumerate()
                            .map(|(index, key)| (key, index))
                            .collect();
                        (slots.len(), DeformLayout::Influence(slots))
                    } else {
                        let slots = mesh
                            .vertex_ids
                            .iter()
                            .enumerate()
                            .map(|(index, &id)| (id, index))
                            .collect();
                        (mesh.vertex_ids.len(), DeformLayout::Vertex(slots))
                    };
                    return Ok((
                        id.clone(),
                        BoundDeform {
                            size: 2 * size,
                            layout,
                        },
                    ));
                }
                Err(Status::error("MISSING_DEFORM_TARGET", id))
            })
            .collect::<Result<_, Status>>()?;
        let source_sizes = clip
            .source_deforms
            .keys()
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
                Ok((id.clone(), 2 * n))
            })
            .collect::<Result<_, Status>>()?;
        let last_event_time = motion
            .events
            .iter()
            .filter(|event| event.skeletal.is_some())
            .map(|event| event.time)
            .fold(0., f32::max);
        let duration = clip.duration().max(last_event_time);
        let physics = rig
            .into_iter()
            .flat_map(|rig| &rig.constraints)
            .any(|c| matches!(c.kind, zipzi_core::skeleton::ConstraintKind::Physics(_)));
        Ok(Self {
            physics,
            document: document.clone(),
            motion_id: motion.id.clone(),
            channels: clip.clone(),
            source_events: motion.events.clone(),
            targets,
            deforms,
            source_sizes,
            sequence_lengths,
            events: Default::default(),
            last_event_time,
            duration,
        })
    }
    /// Adopt new curve data if the cached rig indices, deform layouts and events
    /// still describe this clip. On a mismatch the caller binds it from scratch.
    pub(crate) fn update_clip(&mut self, document: &DocumentState, motion: &MotionClip) -> bool {
        let Some(skeletal) = &motion.skeletal else {
            return false;
        };
        if document.content_id() != self.document.content_id()
            || motion.id != self.motion_id
            || !std::ptr::eq(motion.events.as_slice(), self.source_events.as_slice())
        {
            return false;
        }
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
        self.duration = next.duration().max(self.last_event_time);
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
    pub(crate) fn sample_on_base(
        &self,
        time: f32,
        base: &[BoneLocal],
    ) -> Result<SkeletalSample<'_>, Status> {
        self.player().advance_on_base(time, None, base)
    }

    fn sample_rig(
        &self,
        rig: Option<&Skeleton>,
        time: f32,
        base: &[BoneLocal],
    ) -> Result<SkeletalSample<'_>, Status> {
        if !time.is_finite() || time < 0. {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected nonnegative clip-local seconds",
            ));
        }
        let data = &self.channels;
        let mut locals = base.to_vec();
        let mut channels = RigPoseChannels::default();
        for (t, &index) in data.scalars.iter().zip(&self.targets) {
            if time < t.curve.initial.time {
                continue;
            }
            let v = sample_scalar_curve(&t.curve, time, t.curve.initial.value);
            match t.channel {
                Channel::Bone(c) => c.apply(&mut locals[index], v),
                Channel::Constraint(p) => {
                    channels
                        .constraints
                        .entry(t.target.clone())
                        .or_default()
                        .insert(p, v);
                }
                c => {
                    let slot = &rig.expect("validated slot channel").slots[index];
                    let component = match c {
                        Channel::SlotRed => 0,
                        Channel::SlotGreen => 1,
                        Channel::SlotBlue => 2,
                        Channel::SlotAlpha => 3,
                        _ => unreachable!(),
                    };
                    channels.colors.entry(slot.id.clone()).or_insert(slot.color)[component] =
                        v.clamp(0., 1.);
                }
            }
        }
        let slots = data
            .attachments
            .iter()
            .filter_map(|t| {
                let i = at(&t.keys, time, |k| k.time)?;
                Some(SlotSelection {
                    slot_id: &t.slot,
                    placeholder_id: t.keys[i].placeholder_id.as_deref(),
                })
            })
            .collect();
        let order = &data.draw_order.keys;
        if let Some(i) = at(order, time, |k| k.time) {
            channels.draw_order.clone_from(&order[i].values);
            channels.mesh_draw_order.clone_from(&order[i].mesh_values);
        }
        for (id, track) in &data.sequences {
            if let Some(index) = sequence_frame(
                self.sequence_lengths.get(id).copied().unwrap_or(1),
                &track.keys,
                time,
            ) {
                channels.sequences.insert(id.clone(), index);
            }
        }
        for (id, track) in &data.source_deforms {
            let keys = &track.keys;
            if let Some(i) = at(keys, time, |key| key.time) {
                let mut offsets = vec![0.; self.source_sizes[id]];
                sample_packed_deform(&keys[i], keys.get(i + 1), time, &mut offsets)?;
                channels.source_deforms.insert(id.clone(), offsets);
            }
        }
        for (id, track) in &data.deforms {
            let keys = &track.keys;
            if at(keys, time, |k| k.time).is_none() {
                continue;
            }
            let target = &self.deforms[id];
            let mut offsets = vec![0.; target.size];
            let mut add = |index: usize, offset: zipzi_core::Vec2, weight: f32| {
                offsets[index * 2] += offset.x * weight;
                offsets[index * 2 + 1] += offset.y * weight;
            };
            match &target.layout {
                DeformLayout::Vertex(slots) => {
                    visit_mesh_deform_offsets(keys, time, |point, weight| {
                        add(slots[&point.vertex_id], point.offset, weight);
                    })
                }
                DeformLayout::Influence(slots) => {
                    visit_mesh_influence_offsets(keys, time, |point, weight| {
                        add(
                            slots[&(point.vertex_id, point.influence_id)],
                            point.offset,
                            weight,
                        );
                    })
                }
            }
            channels.deforms.insert(id.clone(), offsets);
        }
        Ok(SkeletalSample {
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
            let new_targets: std::collections::HashMap<_, _> =
                track_targets(document, motion).collect();
            let bound = self
                .document
                .motion(&self.motion_id)
                .expect("bound skeletal motion");
            for (id, target) in track_targets(&self.document, bound) {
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
            SkeletalPlayer::new(self, document).advance_on_base(time, skin_id, &base)?
        } else {
            self.sample_rig(rig, time, &base)?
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
    time: Option<f64>,
    clock: f64,
    skin: Option<String>,
    history: zipzi_core::skeleton::SkeletalPhysics,
    output: std::collections::HashMap<String, zipzi_core::skeleton::BoneWorld>,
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
            time: None,
            clock: 0.,
            skin: None,
            history: Default::default(),
            output: Default::default(),
        }
    }
    pub fn reset(&mut self) {
        self.time = None;
        self.clock = 0.;
        self.history = Default::default();
        self.output.clear();
    }
    pub fn advance_to(
        &mut self,
        time: f32,
        skin: Option<&str>,
    ) -> Result<SkeletalSample<'a>, Status> {
        let base = zipzi_core::evaluation::sample_bone_base(self.document, |_| None)?;
        self.advance_on_base(time, skin, &base)
    }

    fn advance_on_base(
        &mut self,
        time: f32,
        skin: Option<&str>,
        base: &[BoneLocal],
    ) -> Result<SkeletalSample<'a>, Status> {
        if !time.is_finite() || time < 0. {
            return Err(Status::error(
                "INVALID_TIME",
                "Expected nonnegative seconds",
            ));
        }
        let rig = self.document.rig();
        if !self.clip.physics {
            return self.clip.sample_rig(rig, time, base);
        }
        let end = f64::from(time.min(self.clip.duration()));
        crate::replay::ReplaySteps::new(end as f32)
            .map_err(|e| Status::error("SKELETAL_SEEK", e.to_string()))?;
        if self.time.is_some_and(|t| t > end) || self.skin.as_deref() != skin {
            self.reset();
            self.skin = skin.map(str::to_owned);
        }
        let prepared = self
            .document
            .prepared_rig()
            .map_err(Clone::clone)?
            .expect("bound rig");
        while self.time != Some(end) {
            let next = self.time.map_or(0., |t| (t + 1. / 60.).min(end));
            for (id, track) in &self.clip.channels.physics_resets {
                if reset_in_range(&track.keys, self.time.map(|t| t as f32), next as f32) {
                    self.history.reset_constraint(id);
                }
            }
            let clock = self.clock + f64::from((next - self.time.unwrap_or(0.)) as f32);
            let sample = self.clip.sample_rig(rig, next as f32, base)?;
            self.output = prepared.advance_physics(sample.pose(skin), clock, &mut self.history)?;
            self.clock = clock;
            self.time = Some(next);
        }
        let mut sample = self.clip.sample_rig(rig, time, base)?;
        sample.channels.physics.clone_from(&self.output);
        Ok(sample)
    }
}

/// Blend complete sampled local poses before solving constraints and skinning.
/// Angles take the shorter arc, and discrete state changes at the midpoint.
impl<'a> SkeletalSample<'a> {
    pub(crate) fn from_base(locals: Vec<BoneLocal>) -> Self {
        Self {
            locals,
            slots: vec![],
            channels: Default::default(),
        }
    }
    fn blend(&mut self, rig: Option<&Skeleton>, other: Self, w: f32) {
        if w == 0. {
            return;
        }
        if w == 1. {
            *self = other;
            return;
        }
        let lerp = |a: f32, b: f32| a + (b - a) * w;
        let angle = |a: f32, b: f32| a + ((b - a + 180.).rem_euclid(360.) - 180.) * w;
        for (a, b) in self.locals.iter_mut().zip(other.locals) {
            a.x = lerp(a.x, b.x);
            a.y = lerp(a.y, b.y);
            a.scale_x = lerp(a.scale_x, b.scale_x);
            a.scale_y = lerp(a.scale_y, b.scale_y);
            a.rotation = angle(a.rotation, b.rotation);
            a.shear_x = angle(a.shear_x, b.shear_x);
            a.shear_y = angle(a.shear_y, b.shear_y);
        }
        let a = &mut self.channels;
        let b = other.channels;
        if w >= 0.5 {
            self.slots = other.slots;
            a.draw_order = b.draw_order;
            a.mesh_draw_order = b.mesh_draw_order;
            a.sequences = b.sequences;
            a.skins = b.skins;
        }
        for slot in rig.into_iter().flat_map(|rig| &rig.slots) {
            let next = b.colors.get(&slot.id);
            if next.is_some() || a.colors.contains_key(&slot.id) {
                let old = a.colors.entry(slot.id.clone()).or_insert(slot.color);
                let new = next.unwrap_or(&slot.color);
                for j in 0..4 {
                    old[j] = lerp(old[j], new[j]);
                }
            }
        }
        for (left, right) in [
            (&mut a.deforms, b.deforms),
            (&mut a.source_deforms, b.source_deforms),
        ] {
            for (id, values) in left.iter_mut() {
                if !right.contains_key(id) {
                    for v in values {
                        *v *= 1. - w;
                    }
                }
            }
            for (id, values) in right {
                let old = left.entry(id).or_insert_with(|| vec![0.; values.len()]);
                for (x, y) in old.iter_mut().zip(values) {
                    *x = lerp(*x, y);
                }
            }
        }
        for c in rig.into_iter().flat_map(|rig| &rig.constraints) {
            let next = b.constraints.get(&c.id);
            if next.is_none() && !a.constraints.contains_key(&c.id) {
                continue;
            }
            let old = a.constraints.entry(c.id.clone()).or_default();
            for (key, &base) in &c.setup {
                let x = *old.get(key).unwrap_or(&base);
                let y = *next.and_then(|m| m.get(key)).unwrap_or(&base);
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
        a.physics.clear();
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
    ) -> Result<Option<SkeletalSample<'a>>, Status> {
        let rig = document.rig();
        let mut selected = Vec::new();
        for (i, p) in positions.iter().enumerate() {
            let id = &p.motion_id;
            if !self.clips.contains_key(id) {
                if document
                    .motion(id)
                    .is_none_or(|clip| clip.skeletal.is_none())
                {
                    continue;
                }
                self.clips
                    .insert(id.clone(), SkeletalClip::bind_motion(document, id)?);
            }
            let weight = weights.get(i).copied().unwrap_or(1.);
            if weight > 0. {
                selected.push((id, p.local_time, weight));
            }
        }
        if selected.is_empty() {
            return Ok(None);
        }
        if let [(id, time, 1.)] = selected.as_slice() {
            let clip = &self.clips[*id];
            return clip.sample_rig(rig, *time, base).map(Some);
        }
        let mut result = SkeletalSample::from_base(base.to_vec());
        for (id, time, w) in selected {
            result.blend(rig, self.clips[id].sample_rig(rig, time, base)?, w);
        }
        Ok(Some(result))
    }
}
