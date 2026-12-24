//! Per-clip object slots, track locations and Motion library fields.
use super::*;
use serde_json::{Value, json};
use zipzi_contract::document::NumericBinding;
use zipzi_core::document::{MotionClipView, MotionKeyView, MotionTrack, MotionTrackView};
use zipzi_core::skeleton::SkeletalChannels;

pub(super) fn motion_properties(clip: &MotionClipView) -> Value {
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
        Numeric(NumericBinding::Motion(curve)) => {
            return motion_track_properties(curve);
        }
        Numeric(NumericBinding::Rig(t)) => {
            return json!({"kind":"scalar","target":t.target,"channel":t.channel,"keys":track.keys().len()});
        }
        Attachment(t) => ("attachment", Some(t.slot.as_str())),
        DrawOrder(_) => ("draw_order", None),
        PhysicsReset(id, _) => ("physics_reset", Some(id)),
        Sequence(id, _) => ("sequence", Some(id)),
        Warp(id, _) => ("warp_points", Some(id)),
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
    Warp(String),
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
            Numeric(NumericBinding::Motion(_)) => TrackPosition::Curve(advance(&mut self.curve)),
            Numeric(NumericBinding::Rig(_)) => TrackPosition::Scalar(advance(&mut self.scalar)),
            Attachment(_) => TrackPosition::Attachment(advance(&mut self.attachment)),
            DrawOrder(_) => TrackPosition::DrawOrder,
            PhysicsReset(target, _) => TrackPosition::PhysicsReset(target.into()),
            Sequence(target, _) => TrackPosition::Sequence(target.into()),
            Warp(target, _) => TrackPosition::Warp(target.into()),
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
            Curve(index) => View::Numeric(NumericBinding::Motion(clip.tracks.get(*index)?)),
            Scalar(index) => View::Numeric(NumericBinding::Rig(channels()?.scalars.get(*index)?)),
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
            Warp(target) => {
                let (id, t) = channels()?.warps.get_key_value(target)?;
                View::Warp(id, t)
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
    pub(super) fn motion_owner(&self, object: &ObjectRef) -> Option<&ObjectIndex> {
        self.motions
            .iter()
            .find(|(_, rows)| rows.structure.slots.contains_key(object))
            .map(|(_, rows)| rows.as_ref())
    }

    pub(crate) fn motion_child_details(&self, model: &Model, object: &ObjectRef) -> Option<Value> {
        let rows = self.motion_owner(object)?;
        let key_slot = *rows.structure.slots.get(object)?;
        let track = if object.kind == ObjectKind::MotionKey {
            &rows
                .incoming(object)
                .find(|edge| {
                    edge.kind == RelationKind::Contains
                        && edge.source.kind == ObjectKind::MotionTrack
                })?
                .source
        } else {
            object
        };
        let track_slot = *rows.structure.slots.get(track)?;
        let view = rows.structure.motion_tracks.get(&track_slot)?.read(model)?;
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

    pub(crate) fn refresh_motion_clip(&mut self, model: &Model, before: &MotionClipView) -> bool {
        let Some(after) = model.motion(&before.id) else {
            return false;
        };
        let Some(pos) = self.motions.iter().position(|(id, _)| id == &before.id) else {
            return false;
        };
        let old = &self.motions[pos].1;
        let mut rows = old.clone();
        if !Self::update_shared(&mut rows, |local| {
            local.refresh_motion_payload(before, after)
        }) {
            // A missing or unresolved endpoint can add/remove shared diagnostics.
            // Only the document builder may change those objects.
            let next = Self::motion_rows(model, after);
            for local in [old.as_ref(), &next] {
                if local.relations.iter().any(|edge| {
                    let r = &edge.target;
                    !local.structure.slots.contains_key(r)
                        && (r.kind == ObjectKind::Unresolved
                            || self.get(r).is_none_or(|info| info.diagnostic.is_some()))
                }) {
                    return false;
                }
            }
            rows = Arc::new(next);
        }
        if !Arc::ptr_eq(old, &rows) {
            Arc::make_mut(&mut self.motions)[pos].1 = rows;
            self.attach_motion_rows();
        }
        before.name == after.name
            || self.refresh_motion_labels(model, &ObjectRef::new(ObjectKind::Motion, &after.id))
    }

    fn refresh_motion_payload(&mut self, before: &MotionClipView, after: &MotionClipView) -> bool {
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
                if old.value != new.value
                    && !self.set_name(
                        &ObjectRef::new(ObjectKind::MotionEvent, &new.id),
                        &new.value,
                    )
                {
                    return false;
                }
            }
        }
        true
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
                (Numeric(NumericBinding::Rig(a)), Numeric(NumericBinding::Rig(b))) => {
                    a.target == b.target && a.channel == b.channel
                }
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
                | (Warp(a, _), Warp(b, _))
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

    pub(crate) fn refresh_motion_labels(&mut self, model: &Model, object: &ObjectRef) -> bool {
        let name = match object.kind {
            ObjectKind::Motion => model.motion(&object.id).map(|clip| clip.name.as_str()),
            ObjectKind::MotionGroup => model
                .motion_group(&object.id)
                .map(|group| group.name.as_str()),
            ObjectKind::MotionRegistration => {
                model.motion_registration(&object.id).map(|(_, entry)| {
                    model
                        .motion(&entry.clip_id)
                        .map_or("Missing motion", |clip| clip.name.as_str())
                })
            }
            _ => None,
        };
        let Some(name) = name else { return false };
        let renamed = self.name(object) != if name.is_empty() { &object.id } else { name };
        if !self.set_name(object, name) {
            return false;
        }
        if object.kind == ObjectKind::Motion && renamed {
            // Registration labels follow their shared Clip, independent of ownership.
            for entry in model
                .motion_registrations()
                .filter(|e| e.clip_id == object.id)
            {
                if !self.refresh_motion_labels(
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
