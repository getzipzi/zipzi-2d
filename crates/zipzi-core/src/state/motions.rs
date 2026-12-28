use super::*;
use std::collections::HashSet;

pub(super) fn clip_ids(clip: &MotionClipView) -> impl Iterator<Item = &str> {
    std::iter::once(clip.id.as_str()).chain(clip.child_ids())
}

/// The base owns a valid, unique ID set. A point edit usually detaches
/// exactly one segment array. Other arrays still contain the very same IDs.
fn same_track_ids(old: &MotionClipView, next: &MotionClipView) -> bool {
    old.tracks.len() == next.tracks.len()
        && old.tracks.iter().zip(&next.tracks).all(|(a, b)| {
            a.id == b.id
                && a.initial.id == b.initial.id
                && (Arc::ptr_eq(&a.segments, &b.segments)
                    || a.segments
                        .iter()
                        .map(|s| &s.end.id)
                        .eq(b.segments.iter().map(|s| &s.end.id)))
        })
}

#[derive(Debug)]
pub(super) struct MotionIdentityCheck {
    source: ContentId,
    ids: Vec<String>,
    occupied: bool,
}

impl DocumentState {
    pub fn skeletal_motion_by_name(&self, name: &str) -> Option<&MotionClipView> {
        self.motion_order()
            .iter()
            .filter_map(|id| self.motion(id))
            .find(|motion| {
                motion
                    .skeletal
                    .as_ref()
                    .is_some_and(|s| s.binding_name == name)
            })
    }

    fn expression_source_scenes(&self) -> impl Iterator<Item = &MotionClipView> {
        self.content
            .expressions
            .shared_map()
            .values()
            .filter_map(|expression| expression.source_scene())
    }

    fn motion_id_collision(&self, added: &BTreeSet<&str>) -> bool {
        // A two-axis bone drag inserts up to two keys and two tracks
        // with stable IDs throughout the gesture. Remember that query without indexing the
        // whole library or keeping a growing cache of inserted IDs.
        let mut cache = (added.len() <= 4).then(|| self.read_cache.motion_id_check.lock().unwrap());
        if let Some(check) = cache.as_ref().and_then(|cache| cache.as_ref()) {
            if check.source == self.content_id
                && check
                    .ids
                    .iter()
                    .map(String::as_str)
                    .eq(added.iter().copied())
            {
                return check.occupied;
            }
        }
        let occupied = self.contains_any_identity(added)
            || self
                .expression_source_scenes()
                .any(|scene| clip_ids(scene).any(|id| added.contains(id)));
        if let Some(cache) = cache.as_mut() {
            **cache = Some(MotionIdentityCheck {
                source: self.content_id,
                ids: added.iter().map(|id| (*id).to_owned()).collect(),
                occupied,
            });
        }
        occupied
    }
}

pub(super) fn normalize_motion(clip: &mut MotionClipView) -> Result<(), Status> {
    for index in 0..clip.tracks.len() {
        if clip.tracks[index]
            .segments
            .iter()
            .any(|s| s.frame_step.normalized() != Some(s.frame_step))
        {
            for segment in Arc::make_mut(&mut clip.tracks[index].segments) {
                segment.frame_step = segment
                    .frame_step
                    .normalized()
                    .ok_or_else(|| Status::error("INVALID_MOTION_FRAME_STEP", &segment.end.id))?;
            }
        }
    }

    if let Some(skeletal) = &mut clip.skeletal {
        if skeletal.channels.timeline_ids().any(str::is_empty) {
            Arc::make_mut(&mut skeletal.channels)
                .assign_timeline_ids(false, || uuid::Uuid::new_v4().to_string());
        }
    }
    Ok(())
}

impl DocumentBuilder {
    pub(super) fn remove_slot_draw_keys(&mut self, slot: &str) -> Result<(), Status> {
        self.write(|this| {
            let affected: Vec<_> = this
                .motion_order()
                .iter()
                .filter(|id| {
                    this.motion(id)
                        .and_then(|clip| clip.skeletal.as_ref())
                        .is_some_and(|s| {
                            s.channels
                                .draw_order
                                .keys
                                .iter()
                                .any(|key| key.values.contains_key(slot))
                        })
                })
                .cloned()
                .collect();
            for id in affected {
                let mut clip = this.motion(&id).expect("affected motion").clone();
                let channels = Arc::make_mut(&mut clip.skeletal.as_mut().unwrap().channels);
                for key in channels
                    .draw_order
                    .keys
                    .iter_mut()
                    .filter(|key| key.values.contains_key(slot))
                {
                    key.values.remove(slot);
                }
                this.replace_authored_motion(clip)?;
            }
            Ok(())
        })
    }

    pub(super) fn validate_motion_payload(&self) -> Result<bool, Status> {
        let Some(ids) = self.touched.get(&RecordDomain::Motion) else {
            return self.validate_motion_registration_payload();
        };
        let Some(id) = ids.first() else {
            return Ok(false);
        };
        let Some(status) = self
            .motion(id)
            .and_then(|clip| self.scoped_motion_validation(clip))
        else {
            return Ok(false);
        };
        if status.is_ok() {
            Ok(true)
        } else {
            Err(status)
        }
    }

    fn validate_motion_registration_payload(&self) -> Result<bool, Status> {
        if self.setup_touched
            || !self.scene_initializations.is_empty()
            || !self.touched_assets.is_empty()
            || !self.touched_parameters.is_empty()
            || !self.touched.is_empty()
            || self.roots_touched.len() != 1
        {
            return Ok(false);
        }
        let model = self.content.model();
        let validate_entries = |before: &[MotionRegistration], after: &[MotionRegistration]| {
            if before.len() != after.len() {
                return Ok(false);
            }
            for (old, new) in before.iter().zip(after) {
                // Identity, registration ownership and clip coverage are already admitted.
                if old.id != new.id || old.clip_id != new.clip_id {
                    return Ok(false);
                }
                if old != new {
                    model.validate_motion_registration(new).into_result()?;
                }
            }
            Ok(true)
        };
        if self.roots_touched.contains(&RootDomain::MotionRoots) {
            return validate_entries(self.base.motion_roots(), self.motion_roots());
        }
        if !self.roots_touched.contains(&RootDomain::MotionGroups)
            || self.base.motion_groups().len() != self.motion_groups().len()
        {
            return Ok(false);
        }
        for (old, new) in self.base.motion_groups().iter().zip(self.motion_groups()) {
            if old.id != new.id
                || old.name != new.name
                || !validate_entries(&old.entries, &new.entries)?
            {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Changed scalar curves keep rig dependencies intact. Collect IDs only from
    /// tracks whose key sequence may have changed, including newly added tracks.
    fn check_bone_curves<'a>(
        &self,
        before: &'a MotionClipView,
        after: &'a MotionClipView,
        old_ids: &mut Vec<&'a str>,
        new_ids: &mut Vec<&'a str>,
    ) -> Option<Result<(), Status>> {
        use crate::skeleton::{animation::curve_duration, BoundChannel, Channel};
        let Some(motion) = &after.skeletal else {
            return before.skeletal.is_none().then_some(Ok(()));
        };
        let new = &motion.channels;
        let old_tracks = if let Some(previous) = &before.skeletal {
            if previous.binding_name != motion.binding_name {
                return None;
            }
            let old = &previous.channels;
            if Arc::ptr_eq(old, new) {
                return Some(Ok(()));
            }
            if new.scalars.len() < old.scalars.len()
                || old.attachments != new.attachments
                || old.draw_order != new.draw_order
                || old.sequences != new.sequences
                || old.physics_resets != new.physics_resets
                || old.warps != new.warps
                || old.deforms != new.deforms
                || old.source_deforms != new.source_deforms
            {
                return None;
            }
            old.scalars.as_slice()
        } else {
            // A clip can acquire its first bone channels during this drag.
            if !new.attachments.is_empty()
                || !new.draw_order.id.is_empty()
                || !new.draw_order.keys.is_empty()
                || !new.sequences.is_empty()
                || !new.physics_resets.is_empty()
                || !new.warps.is_empty()
                || !new.deforms.is_empty()
                || !new.source_deforms.is_empty()
                || self
                    .base
                    .skeletal_motion_by_name(&motion.binding_name)
                    .is_some()
            {
                return None;
            }
            &[]
        };
        let collect_ids = |ids: &mut Vec<&'a str>, track: &'a BoundChannel| {
            ids.push(&track.id);
            ids.extend(track.keys().map(|(id, _)| id));
        };
        for (index, track) in new.scalars.iter().enumerate() {
            if let Some(previous) = old_tracks.get(index) {
                if previous.target != track.target || previous.channel != track.channel {
                    return None;
                }
                let shared_segments = Arc::ptr_eq(&previous.curve.segments, &track.curve.segments);
                if !shared_segments
                    || previous.id != track.id
                    || previous.initial_key_id != track.initial_key_id
                {
                    collect_ids(old_ids, previous);
                    collect_ids(new_ids, track);
                }
                if shared_segments && previous.curve.initial == track.curve.initial {
                    continue;
                }
            } else {
                if !matches!(track.channel, Channel::Bone(_)) {
                    return None;
                }
                if self.rig().is_none() {
                    return None;
                }
                if self.bone(&track.target).is_none()
                    || new.scalars[..index]
                        .iter()
                        .any(|t| t.target == track.target && t.channel == track.channel)
                {
                    return Some(Err(Status::error(
                        "INVALID_SKELETAL_CLIP",
                        "Invalid or overlapping timeline target",
                    )));
                }
                collect_ids(new_ids, track);
            }
            if let Err(status) = curve_duration(&track.curve, Some(track.channel)) {
                return Some(Err(status));
            }
        }
        Some(Ok(()))
    }

    fn valid_motion_id_changes<'a>(
        &self,
        old_ids: impl Iterator<Item = &'a str>,
        new_ids: impl Iterator<Item = &'a str>,
    ) -> bool {
        let old: HashSet<_> = old_ids.collect();
        let mut new = HashSet::with_capacity(old.len());
        for id in new_ids {
            if !new.insert(id) || (!old.contains(id) && !valid_uuid(id)) {
                return false;
            }
        }
        if old
            .difference(&new)
            .any(|id| self.editor_state().objects.contains_key(*id))
        {
            return false;
        }
        let added: BTreeSet<_> = new.difference(&old).copied().collect();
        added.is_empty() || !self.base.motion_id_collision(&added)
    }

    /// Check a replacement against the admitted clip and its dependents.
    pub(super) fn scoped_motion_validation(&self, clip: &MotionClipView) -> Option<Status> {
        if self.setup_touched
            || !self.roots_touched.is_empty()
            || !self.scene_initializations.is_empty()
            || !self.touched_assets.is_empty()
            || !self.touched_parameters.is_empty()
            || !self.touched.iter().all(|(domain, ids)| {
                *domain == RecordDomain::Motion && ids.len() == 1 && ids.contains(&clip.id)
            })
            || !self
                .content
                .motions
                .shares_order(&self.base.content.motions)
        {
            return None;
        }
        let old = self.base.motion(&clip.id)?;
        let (mut old_ids, mut new_ids) = (Vec::new(), Vec::new());
        // Deform keys are part of the clip ID namespace. Validate their full
        // timeline against the unchanged rig and mesh layouts, then apply the
        // ordinary identity checks to all tracks (not just scalar channels).
        let deforms_changed = clip.skeletal.as_ref().is_some_and(|new| {
            old.skeletal
                .as_ref()
                .map_or(!new.channels.deforms.is_empty(), |prior| {
                    !Arc::ptr_eq(&prior.channels, &new.channels)
                        && prior.channels.deforms != new.channels.deforms
                })
        });
        if deforms_changed {
            let new = clip.skeletal.as_ref()?;
            let empty = crate::skeleton::SkeletalChannels::default();
            let before = if let Some(prior) = &old.skeletal {
                if prior.binding_name != new.binding_name {
                    return None;
                }
                prior.channels.as_ref()
            } else {
                if self
                    .base
                    .skeletal_motion_by_name(&new.binding_name)
                    .is_some()
                {
                    return None;
                }
                &empty
            };
            let after = &new.channels;
            if before.scalars != after.scalars
                || before.attachments != after.attachments
                || before.draw_order != after.draw_order
                || before.sequences != after.sequences
                || before.physics_resets != after.physics_resets
                || before.warps != after.warps
                || before.source_deforms != after.source_deforms
            {
                return None;
            }
            if let Err(status) = crate::skeleton::animation::validate_timelines(
                std::iter::once(Ok(new.channels.as_ref())),
                self.rig(),
                |id| self.mesh(id),
                |id| self.transform(id),
            ) {
                return Some(status);
            }
        } else if let Err(status) = self.check_bone_curves(old, clip, &mut old_ids, &mut new_ids)? {
            return Some(status);
        }
        if !deforms_changed
            && std::ptr::eq(&*old.tracks, &*clip.tracks)
            && std::ptr::eq(&*old.events, &*clip.events)
        {
            if old_ids != new_ids
                && !self.valid_motion_id_changes(old_ids.into_iter(), new_ids.into_iter())
            {
                return None;
            }
        } else {
            let same_ids = old.skeletal.is_none()
                && clip.skeletal.is_none()
                && std::ptr::eq(&*old.events, &*clip.events)
                && same_track_ids(old, clip);
            if !same_ids
                && !clip_ids(old).eq(clip_ids(clip))
                && !self.valid_motion_id_changes(clip_ids(old), clip_ids(clip))
            {
                return None;
            }
        }
        // Expression source scenes are also validated as motions on load.
        if old.name != clip.name
            && self
                .base
                .expression_source_scenes()
                .any(|scene| scene.name == clip.name)
        {
            return Some(Status::error("DUPLICATE_MOTION_NAME", &clip.name));
        }
        Some(self.content.model().validate_motion_replacement(old, clip))
    }

    pub fn create_motion(&mut self, mut clip: MotionClipView) -> Result<(), Status> {
        self.write(|this| {
            normalize_motion(&mut clip)?;
            this.create_motion_record(clip)
        })
    }
    pub fn replace_motion(&mut self, mut clip: MotionClipView) -> Result<(), Status> {
        self.write(|this| {
            if this.content.has_linked_curves {
                this.replace_linked_motions([clip])
            } else {
                normalize_motion(&mut clip)?;
                // A preceding graph edit (e.g. splitting off an indirect
                // reader) can change a call without changing its projected
                // keys. Publishing against the base would undo that split.
                let draft = this.content.motions.source_at(&clip.id).filter(|source| {
                    this.base
                        .motion_source(&clip.id)
                        .is_none_or(|base| !std::ptr::eq(base, source.as_ref()))
                });
                this.replace_motion_record(clip)?;
                if let Some(source) = draft {
                    this.content
                        .motions
                        .publish(&source.id, Some(source.clone()));
                }
                Ok(())
            }
        })
    }
    // Imported tracks retain their authored ordering. Only a newly routed
    // track may introduce a conflict between two spellings of one input.
    pub(super) fn check_part_aliases(&self, clip: &MotionClipView) -> Result<(), Status> {
        use crate::document::MotionTrackTarget::Property;
        use crate::function::PropertyKey as K;
        if !clip.tracks.iter().any(|t| {
            matches!(
                t.target,
                Property {
                    key: K::PartOpacity { .. }
                }
            )
        }) {
            return Ok(());
        }
        let old = self.motion(&clip.id);
        let previous = old
            .into_iter()
            .flat_map(|c| &c.tracks)
            .map(|t| (&t.id, &t.target))
            .collect::<std::collections::HashMap<_, _>>();
        #[derive(Default)]
        struct Writers {
            direct: bool,
            part: bool,
            changed: bool,
        }
        let mut writers = std::collections::HashMap::<_, Writers>::new();
        for t in &clip.tracks {
            let (p, via_part) = match &t.target {
                Property {
                    key: K::Parameter { parameter },
                } => (parameter, false),
                Property {
                    key: K::PartOpacity { part },
                } => {
                    let Some(parameter) = self
                        .part(part)
                        .and_then(|part| self.content.parameter_runtime_ids.get(&part.runtime_id))
                    else {
                        continue;
                    };
                    (parameter, true)
                }
                _ => continue,
            };
            let entry = writers.entry(p).or_default();
            entry.direct |= !via_part;
            entry.part |= via_part;
            entry.changed |= previous.get(&t.id).copied() != Some(&t.target);
            if entry.changed && entry.part && entry.direct {
                return Err(Status::error("BINDING_CONFLICT", p));
            }
        }
        Ok(())
    }

    /// Import the source order intact, including any PartOpacity and Parameter
    /// tracks that already share a control. Interactive routing checks aliases
    /// separately. Locks and registration still follow the same document rules.
    pub fn import_registered_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.write(|this| {
            if this.motion(&clip.id).is_some() {
                this.replace_registered_motion(clip)
            } else {
                this.create_registered_motion(clip)
            }
        })
    }

    pub fn create_authored_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.write(|this| {
            this.check_part_aliases(&clip)?;
            this.create_registered_motion(clip)
        })
    }

    fn create_registered_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.content.model().validate_motion_unlocked(&clip)?;
        let id = clip.id.clone();
        self.create_motion(clip)?;
        let mut roots = self.motion_roots().clone();
        roots.push(MotionRegistration {
            id: uuid::Uuid::new_v4().to_string(),
            clip_id: id,
            fade_in: None,
            fade_out: None,
            sound: None,
            extensions: Default::default(),
        });
        self.set_motion_roots(roots)
    }

    pub fn replace_authored_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        self.write(|this| {
            this.check_part_aliases(&clip)?;
            this.replace_registered_motion(clip)
        })
    }

    fn replace_registered_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        let old = self
            .motion(&clip.id)
            .ok_or_else(|| Status::error("MISSING_MOTION", &clip.id))?;
        self.content.model().validate_motion_unlocked(&clip)?;
        if !self.editor_state().objects.is_empty() {
            let mut candidates: HashSet<_> = clip_ids(old)
                .filter(|id| self.editor_state().objects.contains_key(*id))
                .collect();
            if !candidates.is_empty() {
                for id in clip_ids(&clip) {
                    candidates.remove(id);
                }
                let removed: Vec<_> = candidates.into_iter().map(str::to_owned).collect();
                self.clear_owned_editor_objects(&removed);
            }
        }
        self.replace_motion(clip)
    }
    pub fn edit_motion(&mut self, edit: MotionEdit) -> Result<(), Status> {
        // A timeline event drag only needs to read and validate its own clip.
        if let MotionEdit::PatchEvent {
            clip,
            id,
            time,
            value,
        } = edit
        {
            return self.write(|this| {
                let mut clip = this
                    .motion(&clip)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION", &clip))?;
                let index = clip
                    .events
                    .iter()
                    .position(|event| event.id == id)
                    .ok_or_else(|| Status::error("MISSING_MOTION_EVENT", &id))?;
                let previous = &clip.events[index];
                if time.is_none_or(|time| time == previous.time)
                    && value.as_ref().is_none_or(|value| *value == previous.value)
                {
                    return Ok(());
                }
                let event = &mut clip.events[index];
                if let Some(time) = time {
                    event.time = time;
                }
                if let Some(value) = value {
                    event.value = value;
                }
                this.replace_authored_motion(clip)
            });
        }
        self.write(|this| {
            match &edit {
                MotionEdit::PatchRegistration {
                    id,
                    expected,
                    entry,
                } if expected.clip_id == entry.clip_id && this.all_motions_registered() => {
                    return this.patch_motion_registration(id, expected, entry);
                }
                _ => {}
            }
            let duplicate = match &edit {
                MotionEdit::DuplicateClip { source, id, .. } => Some((source.clone(), id.clone())),
                _ => None,
            };
            let moved = this.moved_curves(&edit)?;
            let changes = this.content.model().motion_changes(edit)?;
            // A domain operation knows its affected records; publication never
            // reconstructs a global document diff to discover these writes.
            let mut removed = Vec::new();
            let mut replacements = Vec::new();
            let retained_clips: std::collections::HashSet<_> =
                changes.clips.values().flat_map(|c| clip_ids(c)).collect();
            for id in &changes.affected {
                if let Some(old) = this.motion(id) {
                    removed.extend(
                        clip_ids(old)
                            .filter(|id| !retained_clips.contains(id))
                            .map(str::to_owned),
                    );
                }
                match (this.motion(id), changes.clips.get(id)) {
                    (Some(_), None) => {
                        this.remove_caller(id);
                        this.remove_motion(id)?;
                    }
                    (None, Some(clip)) => this.create_motion(clip.as_ref().clone())?,
                    (Some(old), Some(clip)) if old != clip.as_ref() => {
                        this.check_part_aliases(clip)?;
                        replacements.push(clip.as_ref().clone());
                    }
                    _ => {}
                }
            }
            if let Some((source, copy)) = duplicate {
                this.duplicate_calls(&source, &copy)?;
            }
            if !replacements.is_empty() {
                if this.content.has_linked_curves {
                    this.replace_linked_motions(replacements)?;
                } else {
                    for clip in replacements {
                        this.replace_motion(clip)?;
                    }
                }
            }
            if let Some((id, uses)) = moved {
                this.restore_moved_curves(&id, uses)?;
            }
            let retained: std::collections::HashSet<_> = changes
                .groups
                .iter()
                .map(|g| g.id.as_str())
                .chain(
                    changes
                        .groups
                        .iter()
                        .flat_map(|g| g.entries.iter().map(|e| e.id.as_str())),
                )
                .chain(changes.roots.iter().map(|e| e.id.as_str()))
                .collect();
            removed.extend(
                this.motion_groups()
                    .iter()
                    .map(|g| g.id.as_str())
                    .chain(
                        this.motion_groups()
                            .iter()
                            .flat_map(|g| g.entries.iter().map(|e| e.id.as_str())),
                    )
                    .chain(this.motion_roots().iter().map(|e| e.id.as_str()))
                    .filter(|id| !retained.contains(id))
                    .map(str::to_owned),
            );
            this.clear_owned_editor_objects(&removed);
            if this.motion_groups() != &changes.groups {
                this.set_motion_groups(changes.groups)?;
            }
            if this.motion_roots() != &changes.roots {
                this.set_motion_roots(changes.roots)?;
            }
            if this.motion_order() != changes.order {
                this.reorder(RecordDomain::Motion, changes.order)?;
            }
            Ok(())
        })
    }

    fn all_motions_registered(&self) -> bool {
        let registered: HashSet<_> = self
            .motion_groups()
            .iter()
            .flat_map(|group| &group.entries)
            .chain(self.motion_roots())
            .map(|entry| &entry.clip_id)
            .collect();
        self.motion_order().iter().all(|id| registered.contains(id))
    }

    fn patch_motion_registration(
        &mut self,
        id: &str,
        expected: &MotionRegistration,
        entry: &MotionRegistration,
    ) -> Result<(), Status> {
        let model = self.content.model();
        let (owner, current) = model
            .get_motion_registration(id)
            .ok_or_else(|| Status::error("MISSING_MOTION_REGISTRATION", id))?;
        if current != expected || id != entry.id {
            return Err(Status::error("STALE_FIELD", id));
        }
        if current == entry {
            return Ok(());
        }
        model.validate_motion_registration(entry).into_result()?;
        let state = self.editor_state();
        if let MotionContainer::Group(group) = &owner {
            if state.get(group).locked {
                return Err(Status::error("OBJECT_LOCKED", group));
            }
        }
        if state.get(id).locked {
            return Err(Status::error("OBJECT_LOCKED", id));
        }
        let entries = match owner {
            MotionContainer::Root => self.motion_roots_mut(),
            MotionContainer::Group(group) => {
                &mut self
                    .motion_groups_mut()
                    .iter_mut()
                    .find(|item| item.id == group)
                    .unwrap()
                    .entries
            }
        };
        *entries.iter_mut().find(|item| item.id == id).unwrap() = entry.clone();
        Ok(())
    }
}

impl DocumentState {
    pub fn motion_registration(&self, id: &str) -> Option<(MotionContainer, &MotionRegistration)> {
        for group in self.motion_groups() {
            if let Some(entry) = group.entries.iter().find(|e| e.id == id) {
                return Some((MotionContainer::Group(group.id.clone()), entry));
            }
        }
        self.motion_roots()
            .iter()
            .find(|e| e.id == id)
            .map(|e| (MotionContainer::Root, e))
    }
}

impl DocumentState {
    pub fn motion_registrations(&self) -> impl Iterator<Item = &MotionRegistration> {
        self.motion_groups()
            .iter()
            .flat_map(|g| g.entries.iter())
            .chain(self.motion_roots())
    }
}
