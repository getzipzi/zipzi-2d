use super::*;
use crate::skeleton::{
    DeformKey, ScalarSegment, ScalarTrack, SkeletalChannels, SkeletalKeyTrack, SkeletalTimedKey,
};

/// A locked key protects its own position and the complete intervals on either side.
/// Each incoming segment stores the key itself but omits its starting point.
#[derive(PartialEq)]
struct MotionKeyContext<'a> {
    key: &'a MotionKey,
    incoming: Option<(&'a MotionKey, &'a MotionSegment)>,
    outgoing: Option<&'a MotionSegment>,
}

fn key_contexts(track: &MotionTrack) -> impl Iterator<Item = MotionKeyContext<'_>> {
    let incoming = std::iter::once(None).chain(track.keys().zip(track.segments.iter()).map(Some));
    track
        .keys()
        .zip(incoming)
        .enumerate()
        .map(|(i, (key, incoming))| MotionKeyContext {
            key,
            incoming,
            outgoing: track.segments.get(i),
        })
}

#[derive(PartialEq)]
struct ScalarKeyContext<'a> {
    point: MotionPoint,
    incoming: Option<(MotionPoint, &'a ScalarSegment)>,
    outgoing: Option<&'a ScalarSegment>,
}

fn scalar_key_contexts(track: &ScalarTrack) -> impl Iterator<Item = (&str, ScalarKeyContext<'_>)> {
    let segments = track.curve.segments.iter();
    let incoming = std::iter::once(None).chain(
        track
            .keys()
            .map(|(_, point)| point)
            .zip(segments.clone())
            .map(Some),
    );
    track
        .keys()
        .zip(incoming)
        .zip(segments.map(Some).chain([None]))
        .map(|(((id, point), incoming), outgoing)| {
            (
                id,
                ScalarKeyContext {
                    point,
                    incoming,
                    outgoing,
                },
            )
        })
}

fn validate_timed_track_unlocked<K: SkeletalTimedKey + PartialEq>(
    state: &crate::document::EditorState,
    previous: &SkeletalKeyTrack<K>,
    next: Option<&SkeletalKeyTrack<K>>,
    same_intervals: impl Fn(&[K], usize, &[K], usize) -> bool,
) -> Result<(), Status> {
    let next = next.filter(|next| next.id == previous.id);
    if next.is_some_and(|next| std::ptr::eq(next.keys.as_slice(), previous.keys.as_slice())) {
        return Ok(());
    }
    if state.get(&previous.id).locked && next != Some(previous) {
        return Err(Status::error("OBJECT_LOCKED", &previous.id));
    }
    let mut locked = previous
        .keys
        .iter()
        .enumerate()
        .filter(|(_, key)| state.get(key.id()).locked)
        .peekable();
    if let Some((_, first)) = locked.peek() {
        let next = next.ok_or_else(|| Status::error("OBJECT_LOCKED", first.id()))?;
        let positions: HashMap<_, _> = next
            .keys
            .iter()
            .enumerate()
            .map(|(index, key)| (key.id(), index))
            .collect();
        for (index, key) in locked {
            if !positions.get(key.id()).is_some_and(|&position| {
                next.keys[position] == *key
                    && same_intervals(&previous.keys, index, &next.keys, position)
            }) {
                return Err(Status::error("OBJECT_LOCKED", key.id()));
            }
        }
    }
    Ok(())
}

fn same_deform_intervals(
    before: &[DeformKey],
    at: usize,
    after: &[DeformKey],
    next_at: usize,
) -> bool {
    let previous = |index: usize| index.checked_sub(1);
    fn same_endpoint(before: &DeformKey, after: &DeformKey) -> bool {
        before.id == after.id
            && before.time == after.time
            && before.offset == after.offset
            && before.values == after.values
            && before.vertex_offsets == after.vertex_offsets
            && before.influence_offsets == after.influence_offsets
    }
    let next = before.get(at + 1);
    let next_after = after.get(next_at + 1);
    previous(at).map(|index| &before[index]) == previous(next_at).map(|index| &after[index])
        && match (next, next_after) {
            (None, None) => true,
            (Some(before), Some(after)) => same_endpoint(before, after),
            _ => false,
        }
}

impl Model<'_> {
    pub fn motion_unlocked(&self, id: &str) -> Result<(), Status> {
        // Top-level resource fields have no owner context. Avoid building the
        // key index just to validate a clip fade or attachment content patch.
        if self.get_motion(id).is_some()
            || self.get_motion_group(id).is_some()
            || self.get_attachment(id).is_some()
        {
            return if self.editor_state().get(id).locked {
                Err(Status::error("OBJECT_LOCKED", id))
            } else {
                Ok(())
            };
        }
        let mut owners = vec![id.to_owned()];
        if let Some((MotionContainer::Group(group), _)) = self.get_motion_registration(id) {
            owners.push(group);
        }
        if let Some((a, _)) = self.track_view(id) {
            owners.push(a.id.clone());
        }
        if let Some((a, t, _)) = self.key_view(id) {
            owners.push(a.id.clone());
            owners.push(t.id().to_owned());
        }
        if let Some((a, _)) = self.get_motion_event(id) {
            owners.push(a.id.clone());
        }
        if let Some(id) = owners.iter().find(|id| self.editor_state().get(id).locked) {
            return Err(Status::error("OBJECT_LOCKED", id));
        }
        Ok(())
    }
    pub(crate) fn validate_motion_unlocked(&self, clip: &MotionClipView) -> Result<(), Status> {
        if !self
            .editor_state()
            .objects
            .values()
            .any(|flags| flags.locked)
        {
            return Ok(());
        }
        let old = self.get_motion(&clip.id);
        if old == Some(clip) {
            return Ok(());
        }
        self.motion_unlocked(&clip.id)?;
        // Check both sides so deleting a track, rebinding it or adding the
        // first key to a new clip cannot bypass the target's write lock.
        let before = old.and_then(|old| old.skeletal.as_ref());
        let skeletal_changed = before != clip.skeletal.as_ref();
        if skeletal_changed {
            let mut protected: BTreeMap<_, _> = before
                .into_iter()
                .flat_map(|rig| rig.channels.tracks())
                .filter_map(|t| {
                    motion_target_lock(self.editor_state(), t).map(|id| (t.id(), (t, id)))
                })
                .collect();
            for track in clip.skeletal.iter().flat_map(|rig| rig.channels.tracks()) {
                if let Some(id) = motion_target_lock(self.editor_state(), track) {
                    if protected.remove(track.id()) != Some((track, id)) {
                        return Err(Status::error("OBJECT_LOCKED", id));
                    }
                }
            }
            if let Some((_, id)) = protected.into_values().next() {
                return Err(Status::error("OBJECT_LOCKED", id));
            }
        }
        if let Some(old) = old {
            let order: std::collections::HashMap<_, _> = clip
                .display_track_ids()
                .into_iter()
                .enumerate()
                .map(|(index, id)| (id, index))
                .collect();
            for (index, id) in old.display_track_ids().into_iter().enumerate() {
                if order.get(&id) != Some(&index) && self.editor_state().get(&id).locked {
                    return Err(Status::error("OBJECT_LOCKED", &id));
                }
            }
            let tracks: std::collections::HashMap<_, _> =
                clip.tracks.iter().map(|t| (&t.id, t)).collect();
            let events: std::collections::HashMap<_, _> =
                clip.events.iter().map(|e| (&e.id, e)).collect();
            for t in &old.tracks {
                if tracks.get(&t.id).copied() != Some(t) {
                    // The enclosing clip was checked above and owns this track.
                    if self.editor_state().get(&t.id).locked {
                        return Err(Status::error("OBJECT_LOCKED", &t.id));
                    }
                    let next = tracks.get(&t.id).copied();
                    let mut locked = key_contexts(t)
                        .filter(|context| self.editor_state().get(&context.key.id).locked)
                        .peekable();
                    if locked.peek().is_none() {
                        continue;
                    }
                    let new_keys: HashMap<_, _> = next
                        .filter(|track| track.target == t.target)
                        .into_iter()
                        .flat_map(key_contexts)
                        .map(|context| (context.key.id.as_str(), context))
                        .collect();
                    for context in locked {
                        if new_keys.get(context.key.id.as_str()) != Some(&context) {
                            return Err(Status::error("OBJECT_LOCKED", &context.key.id));
                        }
                    }
                }
            }
            for e in &old.events {
                if events.get(&e.id).copied() != Some(e) && self.editor_state().get(&e.id).locked {
                    return Err(Status::error("OBJECT_LOCKED", &e.id));
                }
            }
            if skeletal_changed {
                if let Some(previous) = &old.skeletal {
                    self.validate_skeletal_motion_unlocked(
                        &previous.channels,
                        clip.skeletal.as_ref().map(|next| next.channels.as_ref()),
                    )?;
                }
            }
        }
        Ok(())
    }

    fn validate_skeletal_motion_unlocked(
        &self,
        previous: &SkeletalChannels,
        next: Option<&SkeletalChannels>,
    ) -> Result<(), Status> {
        let state = self.editor_state();
        if !state.objects.values().any(|flags| flags.locked) {
            return Ok(());
        }
        let scalars: HashMap<_, _> = next
            .into_iter()
            .flat_map(|channels| &channels.scalars)
            .map(|track| (track.id.as_str(), track))
            .collect();
        for track in &previous.scalars {
            let next = scalars.get(track.id.as_str()).copied();
            if next == Some(track) {
                continue;
            }
            if state.get(&track.id).locked {
                return Err(Status::error("OBJECT_LOCKED", &track.id));
            }
            let mut locked = scalar_key_contexts(track)
                .filter(|(id, _)| state.get(id).locked)
                .peekable();
            if locked.peek().is_some() {
                let new_keys: HashMap<_, _> = next
                    .filter(|next| next.target == track.target && next.channel == track.channel)
                    .into_iter()
                    .flat_map(scalar_key_contexts)
                    .collect();
                for (id, context) in locked {
                    if new_keys.get(id) != Some(&context) {
                        return Err(Status::error("OBJECT_LOCKED", id));
                    }
                }
            }
        }
        let attachments: HashMap<_, _> = next
            .into_iter()
            .flat_map(|channels| &channels.attachments)
            .map(|track| (track.id.as_str(), track))
            .collect();
        for track in &previous.attachments {
            let next = attachments.get(track.id.as_str()).copied();
            if next == Some(track) {
                continue;
            }
            if state.get(&track.id).locked {
                return Err(Status::error("OBJECT_LOCKED", &track.id));
            }
            for key in track.keys.iter().filter(|key| state.get(&key.id).locked) {
                if !next.is_some_and(|next| next.slot == track.slot && next.keys.contains(key)) {
                    return Err(Status::error("OBJECT_LOCKED", &key.id));
                }
            }
        }
        validate_timed_track_unlocked(
            state,
            &previous.draw_order,
            next.map(|channels| &channels.draw_order),
            |_, _, _, _| true,
        )?;
        for (id, track) in &previous.physics_resets {
            validate_timed_track_unlocked(
                state,
                track,
                next.and_then(|channels| channels.physics_resets.get(id)),
                |_, _, _, _| true,
            )?;
        }
        for (id, track) in &previous.sequences {
            validate_timed_track_unlocked(
                state,
                track,
                next.and_then(|channels| channels.sequences.get(id)),
                |_, _, _, _| true,
            )?;
        }
        for (id, track) in &previous.warps {
            validate_timed_track_unlocked(
                state,
                track,
                next.and_then(|channels| channels.warps.get(id)),
                |a, i, b, j| {
                    a.get(i.wrapping_sub(1)) == b.get(j.wrapping_sub(1))
                        && a.get(i + 1) == b.get(j + 1)
                },
            )?;
        }
        for (id, track) in &previous.deforms {
            validate_timed_track_unlocked(
                state,
                track,
                next.and_then(|channels| channels.deforms.get(id)),
                same_deform_intervals,
            )?;
        }
        for (id, track) in &previous.source_deforms {
            validate_timed_track_unlocked(
                state,
                track,
                next.and_then(|channels| channels.source_deforms.get(id)),
                same_deform_intervals,
            )?;
        }
        Ok(())
    }
    pub(crate) fn validate_motion_changes_unlocked(&self, c: &Model<'_>) -> Result<(), Status> {
        for g in self.motion_groups() {
            if self.get_motion_group(&g.id) != c.get_motion_group(&g.id)
                || self.motion_groups().iter().position(|a| a.id == g.id)
                    != c.motion_groups().iter().position(|a| a.id == g.id)
            {
                self.motion_unlocked(&g.id)?;
            }
        }
        for g in c.motion_groups() {
            if self.get_motion_group(&g.id) != Some(g) {
                c.motion_unlocked(&g.id)?;
            }
        }
        for e in self.motion_registrations() {
            if self.get_motion_registration(&e.id) != c.get_motion_registration(&e.id)
                || self.motion_registration_position(&e.id) != c.motion_registration_position(&e.id)
            {
                self.motion_unlocked(&e.id)?;
            }
        }
        for e in c.motion_registrations() {
            if self.get_motion_registration(&e.id) != c.get_motion_registration(&e.id) {
                c.motion_unlocked(&e.id)?;
            }
        }
        for id in self.motion_order() {
            if let Some(clip) = c.get_motion(id) {
                self.validate_motion_unlocked(clip)?;
            } else {
                self.motion_unlocked(id)?;
                for child in clip_ids(self.get_motion(id).unwrap()) {
                    self.motion_unlocked(&child)?;
                }
            }
        }
        Ok(())
    }
}
