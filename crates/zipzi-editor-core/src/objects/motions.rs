//! Payload refreshes for Motion library fields with unchanged relationships.
use super::*;
use serde_json::{Value, json};
use zipzi_core::document::{MotionClip, MotionKeyView, MotionTrack, MotionTrackView};
use zipzi_core::skeleton::SkeletalChannels;

pub(super) fn motion_properties(clip: &MotionClip) -> Value {
    json!({"name":clip.name,"duration":clip.duration,"fps":clip.fps,"looping":clip.looping,
        "fade_in":clip.fade_in,"fade_out":clip.fade_out,"events":clip.events,"extensions":clip.extensions})
}

fn motion_track_properties(track: &MotionTrack) -> Value {
    json!({"target":track.target,"initial":track.initial,"segments":track.segments.len(),
        "fade_in":track.fade_in,"fade_out":track.fade_out,"extensions":track.extensions})
}

fn indexed_track_properties(track: MotionTrackView<'_>) -> Value {
    use MotionTrackView::*;
    let (kind, target) = match track {
        Curve(curve) => return motion_track_properties(curve),
        Scalar(t) => {
            return json!({"kind":"scalar","target":t.target,"channel":t.channel,"keys":track.keys().len()});
        }
        Attachment(t) => ("attachment", Some(t.slot.as_str())),
        DrawOrder(_) => ("draw_order", None),
        PhysicsReset(id, _) => ("physics_reset", Some(id)),
        Sequence(id, _) => ("sequence", Some(id)),
        MeshDeform(id, _) => ("mesh_deform", Some(id)),
        SourceDeform(id, _) => ("source_deform", Some(id)),
    };
    json!({"kind":kind,"target":target,"keys":track.keys().len()})
}

fn key_properties(key: MotionKeyView<'_>) -> Value {
    json!({"id":key.id,"time":key.time,"value":key.value})
}

#[derive(Clone, Debug)]
pub(super) struct TrackLocation {
    clip: Arc<str>,
    position: TrackPosition,
}

#[derive(Clone, Debug)]
enum TrackPosition {
    Curve(usize),
    Scalar(usize),
    Attachment(usize),
    DrawOrder,
    PhysicsReset(String),
    Sequence(String),
    MeshDeform(String),
    SourceDeform(String),
}

#[derive(Default)]
pub(super) struct TrackOrdinals {
    curve: usize,
    scalar: usize,
    attachment: usize,
}

impl TrackOrdinals {
    pub(super) fn location(&mut self, clip: Arc<str>, track: MotionTrackView<'_>) -> TrackLocation {
        fn advance(ordinal: &mut usize) -> usize {
            let index = *ordinal;
            *ordinal += 1;
            index
        }

        use MotionTrackView::*;
        let position = match track {
            Curve(_) => TrackPosition::Curve(advance(&mut self.curve)),
            Scalar(_) => TrackPosition::Scalar(advance(&mut self.scalar)),
            Attachment(_) => TrackPosition::Attachment(advance(&mut self.attachment)),
            DrawOrder(_) => TrackPosition::DrawOrder,
            PhysicsReset(target, _) => TrackPosition::PhysicsReset(target.into()),
            Sequence(target, _) => TrackPosition::Sequence(target.into()),
            MeshDeform(target, _) => TrackPosition::MeshDeform(target.into()),
            SourceDeform(target, _) => TrackPosition::SourceDeform(target.into()),
        };
        TrackLocation { clip, position }
    }
}

impl TrackLocation {
    fn read<'a>(&self, model: &'a Model) -> Option<MotionTrackView<'a>> {
        use MotionTrackView as View;
        use TrackPosition::*;
        let clip = model.motion(&self.clip)?;
        let channels = || clip.skeletal.as_ref().map(|motion| &motion.channels);
        Some(match &self.position {
            Curve(index) => View::Curve(clip.tracks.get(*index)?),
            Scalar(index) => View::Scalar(channels()?.scalars.get(*index)?),
            Attachment(index) => View::Attachment(channels()?.attachments.get(*index)?),
            DrawOrder => View::DrawOrder(&channels()?.draw_order),
            PhysicsReset(target) => {
                let (id, track) = channels()?.physics_resets.get_key_value(target)?;
                View::PhysicsReset(id, track)
            }
            Sequence(target) => {
                let (id, track) = channels()?.sequences.get_key_value(target)?;
                View::Sequence(id, track)
            }
            MeshDeform(target) => {
                let (id, track) = channels()?.deforms.get_key_value(target)?;
                View::MeshDeform(id, track)
            }
            SourceDeform(target) => {
                let (id, track) = channels()?.source_deforms.get_key_value(target)?;
                View::SourceDeform(id, track)
            }
        })
    }
}

impl ObjectIndex {
    pub(crate) fn motion_child_details(&self, model: &Model, object: &ObjectRef) -> Option<Value> {
        let key_slot = *self.structure.slots.get(object)?;
        let track = if object.kind == ObjectKind::MotionKey {
            &self
                .incoming(object)
                .find(|edge| {
                    edge.kind == RelationKind::Contains
                        && edge.source.kind == ObjectKind::MotionTrack
                })?
                .source
        } else {
            object
        };
        let track_slot = *self.structure.slots.get(track)?;
        let view = self.structure.motion_tracks.get(&track_slot)?.read(model)?;
        if view.id() != track.id {
            return None;
        }
        if object.kind == ObjectKind::MotionTrack {
            return Some(indexed_track_properties(view));
        }
        // Each track's key rows immediately follow it in authored key order.
        let ordinal = key_slot.checked_sub(track_slot + 1)?;
        let key = view.keys().nth(ordinal)?;
        (key.id == object.id).then(|| key_properties(key))
    }

    /// Preserve the index only while all indexed children and endpoints keep their slots.
    pub(crate) fn refresh_motion_clip(&mut self, model: &Model, before: &MotionClip) -> bool {
        let Some(after) = model.motion(&before.id) else {
            return false;
        };
        match (&before.skeletal, &after.skeletal) {
            (Some(old), Some(new))
                if Arc::ptr_eq(&old.channels, &new.channels)
                    || self.refresh_skeletal_tracks(&old.channels, &new.channels) => {}
            (None, None) => {}
            _ => return false,
        }
        if !std::ptr::eq(&*before.tracks, &*after.tracks) {
            if before.tracks.len() != after.tracks.len() {
                return false;
            }
            for (old, new) in before.tracks.iter().zip(&after.tracks) {
                if old.id != new.id || old.target != new.target || old.initial.id != new.initial.id
                {
                    return false;
                }
                let same_segments = Arc::ptr_eq(&old.segments, &new.segments);
                if !same_segments
                    && (old.segments.len() != new.segments.len()
                        || !old
                            .segments
                            .iter()
                            .zip(new.segments.iter())
                            .all(|(a, b)| a.end.id == b.end.id))
                {
                    return false;
                }
                if !self.refresh_motion_key_label(
                    &new.initial.id,
                    old.initial.time,
                    new.initial.time,
                ) {
                    return false;
                }
                if !same_segments
                    && !old.segments.iter().zip(new.segments.iter()).all(|(a, b)| {
                        self.refresh_motion_key_label(&b.end.id, a.end.time, b.end.time)
                    })
                {
                    return false;
                }
            }
        }
        if !std::ptr::eq(&*before.events, &*after.events) {
            if before.events.len() != after.events.len() {
                return false;
            }
            for (old, new) in before.events.iter().zip(&after.events) {
                if old.id != new.id {
                    return false;
                }
                if old != new {
                    let object = ObjectRef::new(ObjectKind::MotionEvent, &new.id);
                    let Some(&slot) = self.structure.slots.get(&object) else {
                        return false;
                    };
                    let row = &mut self.objects[slot];
                    row.name = if new.value.is_empty() {
                        new.id.clone()
                    } else {
                        new.value.clone()
                    };
                    row.properties = json!(new);
                }
            }
        }
        (before.name == after.name
            && before.duration == after.duration
            && before.fps == after.fps
            && before.looping == after.looping
            && before.fade_in == after.fade_in
            && before.fade_out == after.fade_out
            && std::ptr::eq(&*before.events, &*after.events)
            && before.extensions == after.extensions)
            || self.refresh_motion_properties(model, &ObjectRef::new(ObjectKind::Motion, &after.id))
    }

    /// Timings and values can reuse every relation. A changed identity, target or
    /// placeholder selection requires rebuilding the index from the new snapshot.
    fn refresh_skeletal_tracks(&mut self, old: &SkeletalChannels, new: &SkeletalChannels) -> bool {
        if old.tracks().count() != new.tracks().count() {
            return false;
        }
        for (old, new) in old.tracks().zip(new.tracks()) {
            use MotionTrackView::*;
            if old.id() != new.id() || old.keys().len() != new.keys().len() {
                return false;
            }
            let same_target = match (old, new) {
                (Scalar(a), Scalar(b)) => a.target == b.target && a.channel == b.channel,
                (Attachment(a), Attachment(b)) => {
                    a.slot == b.slot
                        && (std::ptr::eq(&*a.keys, &*b.keys)
                            || a.selected_placeholders().eq(b.selected_placeholders()))
                }
                (DrawOrder(a), DrawOrder(b)) => {
                    std::ptr::eq(&*a.keys, &*b.keys)
                        || a.draw_order_targets().eq(b.draw_order_targets())
                }
                (PhysicsReset(a, _), PhysicsReset(b, _))
                | (Sequence(a, _), Sequence(b, _))
                | (MeshDeform(a, _), MeshDeform(b, _))
                | (SourceDeform(a, _), SourceDeform(b, _)) => a == b,
                _ => false,
            };
            if !same_target {
                return false;
            }
            for (a, b) in old.keys().zip(new.keys()) {
                if a.id != b.id {
                    return false;
                }
                if !self.refresh_motion_key_label(b.id, a.time, b.time) {
                    return false;
                }
            }
        }
        true
    }

    fn refresh_motion_key_label(&mut self, id: &str, previous: f32, time: f32) -> bool {
        if previous != time {
            let object = ObjectRef::new(ObjectKind::MotionKey, id);
            let Some(&slot) = self.structure.slots.get(&object) else {
                return false;
            };
            self.objects[slot].name = format!("Key {time}");
        }
        true
    }

    pub(crate) fn refresh_motion_properties(&mut self, model: &Model, object: &ObjectRef) -> bool {
        let (name, properties) = match object.kind {
            ObjectKind::Motion => {
                let Some(clip) = model.motion(&object.id) else {
                    return false;
                };
                (clip.name.clone(), motion_properties(clip))
            }
            ObjectKind::MotionGroup => {
                let Some(group) = model.motion_group(&object.id) else {
                    return false;
                };
                (group.name.clone(), json!(group))
            }
            ObjectKind::MotionRegistration => {
                let Some((_, entry)) = model.motion_registration(&object.id) else {
                    return false;
                };
                (
                    model.motion(&entry.clip_id).unwrap().name.clone(),
                    json!(entry),
                )
            }
            _ => return false,
        };
        let Some(&slot) = self.structure.slots.get(object) else {
            return false;
        };
        let name = if name.is_empty() {
            object.id.clone()
        } else {
            name
        };
        let renamed = self.objects[slot].name != name;
        if renamed || self.objects[slot].properties != properties {
            let row = &mut self.objects[slot];
            row.name = name;
            row.properties = properties;
        }
        if object.kind == ObjectKind::Motion && renamed {
            // Registration labels follow their shared Clip, independent of ownership.
            for entry in model
                .motion_registrations()
                .filter(|e| e.clip_id == object.id)
            {
                if !self.refresh_motion_properties(
                    model,
                    &ObjectRef::new(ObjectKind::MotionRegistration, &entry.id),
                ) {
                    return false;
                }
            }
        }
        true
    }
}
