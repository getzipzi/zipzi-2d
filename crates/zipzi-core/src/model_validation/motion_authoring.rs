//! Value-only motion workspace; curves retain their shared payloads.
mod locks;
mod transfer_keys;

use super::*;
use crate::document::MotionCurve;
use zipzi_contract::document::NumericBinding;

/// Regenerate the complete clip identity graph for both live and frozen sources.
pub(crate) fn renew_motion_ids(
    clip: &mut MotionClipView,
    id: String,
    name: String,
    used: impl Fn(&str) -> bool,
) {
    let old_order = clip.track_order.clone();
    let mut remap = BTreeMap::new();
    clip.id = id;
    clip.name = name;
    if let Some(skeletal) = clip.skeletal.as_mut() {
        let old: Vec<_> = skeletal
            .channels
            .tracks()
            .map(|t| t.id().to_owned())
            .collect();
        Arc::make_mut(&mut skeletal.channels)
            .assign_timeline_ids(true, || uuid::Uuid::new_v4().to_string());
        remap.extend(
            old.into_iter()
                .zip(skeletal.channels.tracks().map(|t| t.id().to_owned())),
        );
        skeletal.binding_name = if used(&clip.name) {
            (2..)
                .map(|n| format!("{} ({n})", clip.name))
                .find(|name| !used(name))
                .unwrap()
        } else {
            clip.name.clone()
        };
    }
    for t in &mut clip.tracks {
        let new = uuid::Uuid::new_v4().to_string();
        remap.insert(t.id.clone(), new.clone());
        t.id = new;
        t.initial.id = uuid::Uuid::new_v4().to_string();
        for s in Arc::make_mut(&mut t.segments) {
            s.end_mut().id = uuid::Uuid::new_v4().to_string();
        }
    }
    clip.execution_order = clip
        .execution_order
        .iter()
        .filter_map(|id| remap.get(id).cloned())
        .collect();
    clip.track_order = old_order.iter().map(|id| remap[id].clone()).collect();
    for e in &mut clip.events {
        e.id = uuid::Uuid::new_v4().to_string();
    }
}

pub(crate) struct MotionChanges {
    pub groups: Vec<MotionGroup>,
    pub roots: Vec<MotionRegistration>,
    pub clips: HashMap<String, Arc<MotionClipView>>,
    pub order: Vec<String>,
    pub affected: Vec<String>,
}

impl<'a> Model<'a> {
    pub fn motion_order(&self) -> &[String] {
        self.content.motion_order
    }
    pub fn motion_groups(&self) -> &[MotionGroup] {
        self.content.motion_groups
    }
    pub(crate) fn motion_lookup(&self) -> &MotionLookup {
        self.content
            .motion_index
            .unwrap_or(&self.motion_lookup)
            .get_or_init(|| {
                let mut lookup = MotionLookup::default();
                for clip in self.content.motions.values() {
                    for (slot, track) in clip.grouped_tracks().enumerate() {
                        let index = lookup.positions.len();
                        lookup.positions.push((clip.id.clone(), slot));
                        lookup.tracks.insert(track.id().to_owned(), index);
                        for (key, k) in track.keys().enumerate() {
                            lookup.keys.insert(k.id.to_owned(), (index, key));
                        }
                    }
                    for (slot, e) in clip.events.iter().enumerate() {
                        lookup.events.insert(e.id.clone(), (clip.id.clone(), slot));
                    }
                }
                lookup
            })
    }

    fn indexed_track(&self, index: usize) -> Option<(&'a MotionClipView, MotionTrackView<'a>)> {
        let (clip, slot) = &self.motion_lookup().positions[index];
        let clip = self.content.motions.get(clip)?;
        Some((clip, clip.grouped_tracks().nth(*slot)?))
    }
    pub(crate) fn track_view(&self, id: &str) -> Option<(&'a MotionClipView, MotionTrackView<'a>)> {
        self.indexed_track(*self.motion_lookup().tracks.get(id)?)
    }
    pub(crate) fn key_view(
        &self,
        id: &str,
    ) -> Option<(&'a MotionClipView, MotionTrackView<'a>, MotionKeyView<'a>)> {
        let (clip, track, key) = self.key_position(id)?;
        Some((clip, track, track.keys().nth(key)?))
    }
    pub(crate) fn key_position(
        &self,
        id: &str,
    ) -> Option<(&'a MotionClipView, MotionTrackView<'a>, usize)> {
        let &(index, key) = self.motion_lookup().keys.get(id)?;
        let (clip, track) = self.indexed_track(index)?;
        Some((clip, track, key))
    }
    pub(crate) fn motion_curves(&self, clip: &str) -> Option<&crate::state::MotionTracks> {
        let RecordView::Projected(motions, _) = &self.content.motions else {
            return None;
        };
        let crate::state::FunctionRecord::Published { source, .. } = motions.get(clip)?.as_ref()
        else {
            return None;
        };
        Some(&source.tracks)
    }

    /// Positions within one immutable definition identify the same key across
    /// calls. Its public key UUID belongs to the individual track.
    fn curve_key_slot(&self, id: &str) -> Option<(&str, usize)> {
        let (index, key) = self.motion_lookup().keys.get(id)?;
        let (clip, track) = self.indexed_track(*index)?;
        let usage = self.motion_curves(&clip.id)?.get(track.id())?;
        usage.curve()?;
        Some((&usage.call.function_id, *key))
    }

    pub fn get_motion_track(&self, id: &str) -> Option<(&MotionClipView, &MotionTrack)> {
        let (clip, MotionTrackView::Numeric(NumericBinding::Motion(track))) =
            self.track_view(id)?
        else {
            return None;
        };
        Some((clip, track))
    }
    pub fn get_motion_key(&self, id: &str) -> Option<(&MotionClipView, &MotionTrack, &MotionKey)> {
        let (index, key) = self.motion_lookup().keys.get(id)?;
        let (clip, MotionTrackView::Numeric(NumericBinding::Motion(track))) =
            self.indexed_track(*index)?
        else {
            return None;
        };
        let key = if *key == 0 {
            &track.initial
        } else {
            track.segments[*key - 1].end()
        };
        Some((clip, track, key))
    }
    pub fn get_motion_event(&self, id: &str) -> Option<(&MotionClipView, &MotionEvent)> {
        let (clip, slot) = self.motion_lookup().events.get(id)?;
        let clip = self.get_motion(clip)?;
        Some((clip, &clip.events[*slot]))
    }
    pub fn get_motion_registration(
        &self,
        id: &str,
    ) -> Option<(MotionContainer, &MotionRegistration)> {
        for g in self.motion_groups() {
            if let Some(e) = g.entries.iter().find(|e| e.id == id) {
                return Some((MotionContainer::Group(g.id.clone()), e));
            }
        }
        self.motion_roots()
            .iter()
            .find(|e| e.id == id)
            .map(|e| (MotionContainer::Root, e))
    }
    fn motion_registration_position(&self, id: &str) -> Option<usize> {
        let (owner, _) = self.get_motion_registration(id)?;
        let entries = match owner {
            MotionContainer::Root => self.motion_roots(),
            MotionContainer::Group(group) => &self.get_motion_group(&group)?.entries,
        };
        entries.iter().position(|entry| entry.id == id)
    }
    fn selected_registrations(&self, ids: &[String]) -> Result<Vec<MotionRegistration>, Status> {
        let entries: Vec<_> = self
            .motion_registrations()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect();
        if ids.is_empty() || entries.len() != ids.len() {
            return Err(Status::error(
                "INVALID_SELECTION",
                "Select distinct existing registrations",
            ));
        }
        Ok(entries)
    }
    pub(crate) fn motion_changes(&self, edit: MotionEdit) -> Result<MotionChanges, Status> {
        let mut c = MotionWorkspace::new(self);
        let mut sources = vec![];
        let copying_registration = matches!(&edit, MotionEdit::DuplicateRegistrations { .. });
        let dissolving = matches!(&edit, MotionEdit::DissolveGroup { .. });
        match edit {
            MotionEdit::Create {
                id,
                name,
                registration_id,
                destination,
            } => {
                if self.contains_id(&id)
                    || self.motion_identity_exists(&id)
                    || self.contains_id(&registration_id)
                    || self.motion_identity_exists(&registration_id)
                {
                    return Err(Status::error("DUPLICATE_ID", &id));
                }
                let clip = MotionClipView {
                    id: id.clone(),
                    name,
                    duration: 2.,
                    fps: 30.,
                    looping: false,
                    restricted_beziers: false,
                    fade_in: Some(0.),
                    fade_out: Some(0.),
                    execution_order: Vec::new(),
                    track_order: vec![],
                    tracks: Default::default(),
                    events: Default::default(),
                    extensions: Default::default(),
                    meta_extensions: Default::default(),
                    opaque_source_ids: None,
                    opaque_source_content_hash: None,
                    skeletal: None,
                };
                c.create_motion(clip)?;
                let auto = c.content.motion_roots.pop().unwrap();
                c.insert_registrations(
                    &destination,
                    &None,
                    vec![MotionRegistration {
                        id: registration_id,
                        ..auto
                    }],
                )?;
            }
            MotionEdit::CreateGroup { id, name } => {
                if self.contains_id(&id) || self.motion_identity_exists(&id) {
                    return Err(Status::error("DUPLICATE_ID", id));
                }
                c.content.motion_groups.push(MotionGroup {
                    id,
                    name,
                    entries: vec![],
                });
            }
            MotionEdit::RenameGroup { id, name } => {
                c.content
                    .motion_groups
                    .iter_mut()
                    .find(|g| g.id == id)
                    .ok_or_else(|| Status::error("MISSING_MOTION_GROUP", &id))?
                    .name = name;
            }
            MotionEdit::ReorderGroups { ids } => {
                let old = c.content.motion_groups.clone();
                if ids.len() != old.len() || ids.iter().collect::<HashSet<_>>().len() != ids.len() {
                    return Err(Status::error("INVALID_ORDER", "Every group exactly once"));
                }
                c.content.motion_groups = ids
                    .iter()
                    .map(|id| {
                        old.iter()
                            .find(|g| g.id == *id)
                            .cloned()
                            .ok_or_else(|| Status::error("MISSING_MOTION_GROUP", id))
                    })
                    .collect::<Result<_, _>>()?;
            }
            MotionEdit::Register {
                entry,
                destination,
                before,
            } => {
                if self.contains_id(&entry.id) {
                    return Err(Status::error("DUPLICATE_ID", &entry.id));
                }
                c.insert_registrations(&destination, &before, vec![entry])?;
            }
            MotionEdit::PatchRegistration {
                id,
                expected,
                entry,
            } => {
                let (owner, current) = self
                    .get_motion_registration(&id)
                    .ok_or_else(|| Status::error("MISSING_MOTION_REGISTRATION", &id))?;
                if current != &expected || id != entry.id {
                    return Err(Status::error("STALE_FIELD", &id));
                }
                *c.container_mut(&owner)?
                    .iter_mut()
                    .find(|e| e.id == id)
                    .unwrap() = entry;
                // Retargeting the last registration must keep the previous clip visible.
                c.ensure_motion_roots();
            }
            MotionEdit::MoveRegistrations {
                ids,
                destination,
                before,
            }
            | MotionEdit::DuplicateRegistrations {
                ids,
                destination,
                before,
            } => {
                let copying = copying_registration;
                let mut entries = self.selected_registrations(&ids)?;
                if copying {
                    sources.extend(ids);
                    for e in &mut entries {
                        e.id = uuid::Uuid::new_v4().to_string();
                    }
                } else {
                    if before.as_ref().is_some_and(|id| ids.contains(id)) {
                        return Err(Status::error("INVALID_PLACEMENT", "Anchor is selected"));
                    }
                    c.retain_registrations(&ids);
                }
                c.insert_registrations(&destination, &before, entries)?;
            }
            MotionEdit::DeleteRegistrations { ids } => {
                c.remove_registrations_preserving_last(self.selected_registrations(&ids)?);
            }
            MotionEdit::DissolveGroup { id } | MotionEdit::DeleteGroup { id } => {
                let dissolve = dissolving;
                let g = c
                    .get_motion_group(&id)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION_GROUP", &id))?;
                if dissolve {
                    c.content.motion_roots.extend(g.entries.clone());
                    c.content.motion_groups.retain(|g| g.id != id);
                } else {
                    c.remove_registrations_preserving_last(g.entries);
                    c.content.motion_groups.retain(|g| g.id != id);
                }
            }
            MotionEdit::DuplicateGroup { source, id, name } => {
                if self.contains_id(&id) || self.motion_identity_exists(&id) {
                    return Err(Status::error("DUPLICATE_ID", id));
                }
                let mut g = self
                    .get_motion_group(&source)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION_GROUP", &source))?;
                sources.push(source);
                sources.extend(g.entries.iter().map(|e| e.id.clone()));
                g.id = id;
                g.name = name;
                for e in &mut g.entries {
                    e.id = uuid::Uuid::new_v4().to_string();
                }
                c.content.motion_groups.push(g);
            }
            MotionEdit::DuplicateClip {
                source,
                id,
                name,
                registration_id,
                destination,
            } => {
                if self.contains_id(&id)
                    || self.motion_identity_exists(&id)
                    || self.contains_id(&registration_id)
                    || self.motion_identity_exists(&registration_id)
                {
                    return Err(Status::error("DUPLICATE_ID", &id));
                }
                let mut clip = self
                    .get_motion(&source)
                    .cloned()
                    .ok_or_else(|| Status::error("MISSING_MOTION", &source))?;
                sources.extend(clip_ids(&clip));
                sources.push(source);
                let used = |name: &str| {
                    self.content.motions.values().any(|other| {
                        other
                            .skeletal
                            .as_ref()
                            .is_some_and(|motion| motion.binding_name == name)
                    })
                };
                renew_motion_ids(&mut clip, id, name, used);
                c.create_motion(clip)?;
                let auto = c.content.motion_roots.pop().unwrap();
                c.insert_registrations(
                    &destination,
                    &None,
                    vec![MotionRegistration {
                        id: registration_id,
                        ..auto
                    }],
                )?;
            }
            MotionEdit::DeleteClip { clip: id } => {
                if self.get_motion(&id).is_none() {
                    return Err(Status::error("MISSING_MOTION", id));
                }
                c.content.motions.remove(&id);
                c.content.motion_order.retain(|i| i != &id);
                let ids = c
                    .motion_registrations()
                    .filter(|e| e.clip_id == id)
                    .map(|e| e.id.clone())
                    .collect::<Vec<_>>();
                c.retain_registrations(&ids);
            }
            MotionEdit::ReorderTracks { clip, ids } => {
                let a = Arc::make_mut(
                    c.content
                        .motions
                        .get_mut(&clip)
                        .ok_or_else(|| Status::error("MISSING_MOTION", &clip))?,
                );
                a.track_order = ids;
            }
            MotionEdit::CreateTrack {
                clip,
                id,
                key_id,
                time,
            } => {
                let a = Arc::make_mut(
                    c.content
                        .motions
                        .get_mut(&clip)
                        .ok_or_else(|| Status::error("MISSING_MOTION", &clip))?,
                );
                a.push_curve_track(MotionTrack {
                    before_first: zipzi_contract::function::BeforeFirst::Evaluate,
                    id,
                    target: MotionTrackTarget::Unspecified,
                    initial: MotionKey {
                        id: key_id,
                        time,
                        value: 0.,
                    },
                    segments: Arc::new(vec![]),
                    fade_in: None,
                    fade_out: None,
                    extensions: Default::default(),
                });
            }
            MotionEdit::SetTrackTarget { id, target } => {
                let (owner, _) = self
                    .get_motion_track(&id)
                    .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", &id))?;
                let a = Arc::make_mut(c.content.motions.get_mut(&owner.id).unwrap());
                a.tracks.iter_mut().find(|t| t.id == id).unwrap().target = target;
            }
            MotionEdit::MoveTracks {
                ids,
                destination,
                before,
                copy,
            } => {
                let target = self
                    .get_motion(&destination)
                    .ok_or_else(|| Status::error("MISSING_MOTION", &destination))?;
                let mut tracks = vec![];
                for clip in self
                    .motion_order()
                    .iter()
                    .filter_map(|id| self.get_motion(id))
                {
                    for t in &clip.tracks {
                        if ids.contains(&t.id) {
                            if clip.restricted_beziers != target.restricted_beziers
                                && t.segments.iter().any(|s| {
                                    matches!(
                                        s,
                                        MotionSegment {
                                            curve: MotionCurve::Bezier { .. },
                                            ..
                                        }
                                    )
                                })
                            {
                                return Err(Status::error(
                                    "INCOMPATIBLE_BEZIER_MODE",
                                    "Track Beziers require the same runtime mode",
                                ));
                            }
                            tracks.push(t.clone());
                        }
                    }
                }
                if ids.is_empty() || tracks.len() != ids.len() {
                    return Err(Status::error("INVALID_SELECTION", "Select distinct tracks"));
                }
                let source_ids: Vec<_> = tracks.iter().map(|t| t.id.clone()).collect();
                sources.extend(ids.clone());
                sources.extend(tracks.iter().flat_map(|t| t.keys().map(|k| k.id.clone())));
                if copy {
                    for t in &mut tracks {
                        t.id = uuid::Uuid::new_v4().to_string();
                        t.initial.id = uuid::Uuid::new_v4().to_string();
                        for s in Arc::make_mut(&mut t.segments) {
                            s.end_mut().id = uuid::Uuid::new_v4().to_string();
                        }
                    }
                } else {
                    for a in c.content.motions.values_mut().filter(|a| {
                        a.id != destination && a.tracks.iter().any(|t| ids.contains(&t.id))
                    }) {
                        let a = Arc::make_mut(a);
                        a.retain_curve_tracks(|id| !ids.iter().any(|selected| selected == id));
                    }
                }
                let a = Arc::make_mut(
                    c.content
                        .motions
                        .get_mut(&destination)
                        .ok_or_else(|| Status::error("MISSING_MOTION", &destination))?,
                );
                let mut order = a.display_track_ids();
                order.retain(|id| copy || !ids.contains(id));
                let pos = match before {
                    None => order.len(),
                    Some(id) => order
                        .iter()
                        .position(|i| i == &id)
                        .ok_or_else(|| Status::error("INVALID_PLACEMENT", id))?,
                };
                let display_order = self
                    .motion_order()
                    .iter()
                    .filter_map(|id| self.get_motion(id))
                    .flat_map(|clip| clip.display_tracks())
                    .filter(|t| ids.contains(&t.id))
                    .map(|t| {
                        tracks[source_ids.iter().position(|id| id == &t.id).unwrap()]
                            .id
                            .clone()
                    });
                order.splice(pos..pos, display_order);
                a.track_order = order;
                let existing: HashSet<_> = a.tracks.iter().map(|t| t.id.clone()).collect();
                a.tracks
                    .extend(tracks.into_iter().filter(|t| !existing.contains(&t.id)));
            }
            MotionEdit::DeleteTracks { ids } => {
                let mut owners = std::collections::BTreeSet::new();
                for id in &ids {
                    let (clip, track) = self
                        .track_view(id)
                        .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", id))?;
                    if matches!(track, MotionTrackView::Sequence(..)) {
                        return Err(Status::error("READ_ONLY_SEQUENCE", id));
                    }
                    owners.insert(clip.id.as_str());
                }
                let removed: HashSet<_> = ids.iter().map(String::as_str).collect();
                for owner in owners {
                    let clip = Arc::make_mut(c.content.motions.get_mut(owner).unwrap());
                    clip.retain_curve_tracks(|id| !removed.contains(id));
                    if let Some(rig) = &mut clip.skeletal {
                        if rig.channels.tracks().any(|t| removed.contains(t.id())) {
                            let channels = Arc::make_mut(&mut rig.channels);
                            channels
                                .scalars
                                .retain(|t| !removed.contains(t.id.as_str()));
                            channels
                                .attachments
                                .retain(|t| !removed.contains(t.id.as_str()));
                            if removed.contains(channels.draw_order.id.as_str()) {
                                channels.draw_order = Default::default();
                            }
                            channels
                                .physics_resets
                                .retain(|_, t| !removed.contains(t.id.as_str()));
                            channels
                                .warps
                                .retain(|_, t| !removed.contains(t.id.as_str()));
                            channels
                                .deforms
                                .retain(|_, t| !removed.contains(t.id.as_str()));
                            channels
                                .source_deforms
                                .retain(|_, t| !removed.contains(t.id.as_str()));
                        }
                    }
                }
            }
            MotionEdit::TransferKeys {
                ids,
                destination_track,
                time_offset,
                copy,
            } => {
                c.transfer_keys(&ids, &destination_track, time_offset, copy, &mut sources)?;
            }
            MotionEdit::SetEvent { clip, event } => {
                let a = Arc::make_mut(
                    c.content
                        .motions
                        .get_mut(&clip)
                        .ok_or_else(|| Status::error("MISSING_MOTION", &clip))?,
                );
                if let Some(e) = a.events.iter_mut().find(|e| e.id == event.id) {
                    *e = event;
                } else {
                    a.events.push(event);
                }
                a.events.sort_by(|a, b| a.time.total_cmp(&b.time));
            }
            MotionEdit::DeleteEvents { ids } => {
                for id in &ids {
                    if self.get_motion_event(id).is_none() {
                        return Err(Status::error("MISSING_MOTION_EVENT", id));
                    }
                }
                for a in c
                    .content
                    .motions
                    .values_mut()
                    .filter(|a| a.events.iter().any(|e| ids.contains(&e.id)))
                {
                    Arc::make_mut(a).events.retain(|e| !ids.contains(&e.id));
                }
            }
            MotionEdit::MoveEvents {
                ids,
                destination,
                time_offset,
                copy,
            } => {
                let mut events = vec![];
                for a in self
                    .motion_order()
                    .iter()
                    .filter_map(|id| self.get_motion(id))
                {
                    for e in &a.events {
                        if ids.contains(&e.id) {
                            events.push(e.clone());
                        }
                    }
                }
                if ids.is_empty() || events.len() != ids.len() {
                    return Err(Status::error("INVALID_SELECTION", "Select distinct events"));
                }
                if copy {
                    sources.extend(ids.clone());
                    for e in &mut events {
                        e.id = uuid::Uuid::new_v4().to_string();
                    }
                } else {
                    for a in c
                        .content
                        .motions
                        .values_mut()
                        .filter(|a| a.events.iter().any(|e| ids.contains(&e.id)))
                    {
                        Arc::make_mut(a).events.retain(|e| !ids.contains(&e.id));
                    }
                }
                for e in &mut events {
                    e.time += time_offset;
                }
                let a = Arc::make_mut(
                    c.content
                        .motions
                        .get_mut(&destination)
                        .ok_or_else(|| Status::error("MISSING_MOTION", &destination))?,
                );
                a.events.extend(events);
                a.events.sort_by(|a, b| a.time.total_cmp(&b.time));
            }
            MotionEdit::PatchEvent { .. } => unreachable!("Builder handles single-clip patches"),
        }
        let affected = self.validate_motion_candidate(&c.model(), sources)?;
        Ok(MotionChanges {
            groups: c.content.motion_groups,
            roots: c.content.motion_roots,
            clips: c.content.motions,
            order: c.content.motion_order,
            affected,
        })
    }

    fn validate_motion_candidate(
        &self,
        candidate: &Model<'_>,
        sources: Vec<String>,
    ) -> Result<Vec<String>, Status> {
        let clips_changed = self.content.motions.keys().count()
            != candidate.content.motions.keys().count()
            || self
                .content
                .motions
                .iter()
                .any(|(id, clip)| candidate.get_motion(id) != Some(clip));
        let mut final_ids = HashSet::new();
        let content_ids: Vec<_> = if clips_changed {
            candidate
                .motion_order()
                .iter()
                .cloned()
                .chain(
                    candidate
                        .motion_order()
                        .iter()
                        .flat_map(|id| clip_ids(candidate.get_motion(id).unwrap())),
                )
                .collect()
        } else {
            vec![]
        };
        for id in content_ids
            .into_iter()
            .chain(candidate.motion_groups().iter().map(|g| g.id.clone()))
            .chain(candidate.motion_registrations().map(|e| e.id.clone()))
        {
            if !final_ids.insert(id.clone())
                || (!self.motion_identity_exists(&id) && self.contains_id(&id))
            {
                return Err(Status::error("DUPLICATE_ID", id));
            }
        }
        candidate
            .validate_motion_groups(candidate.motion_groups())
            .into_result()?;
        for id in candidate
            .motion_order()
            .iter()
            .filter(|id| self.get_motion(id) != candidate.get_motion(id))
        {
            candidate
                .validate_motion(candidate.get_motion(id).unwrap())
                .into_result()?;
        }
        self.validate_motion_changes_unlocked(candidate)?;
        for id in sources {
            self.motion_unlocked(&id)?;
        }
        Ok(self.affected_motion_ids(candidate, clips_changed))
    }

    fn affected_motion_ids(&self, candidate: &Model<'_>, clips_changed: bool) -> Vec<String> {
        let mut affected = vec![];
        for id in self.motion_order().iter().chain(candidate.motion_order()) {
            if self.get_motion(id) != candidate.get_motion(id) {
                affected.push(id.clone());
            }
        }
        for g in self.motion_groups().iter().chain(candidate.motion_groups()) {
            if self.get_motion_group(&g.id) != candidate.get_motion_group(&g.id)
                || self.motion_groups().iter().position(|a| a.id == g.id)
                    != candidate.motion_groups().iter().position(|a| a.id == g.id)
            {
                affected.push(g.id.clone());
            }
        }
        for e in self
            .motion_registrations()
            .chain(candidate.motion_registrations())
        {
            if self.get_motion_registration(&e.id) != candidate.get_motion_registration(&e.id)
                || self.motion_registration_position(&e.id)
                    != candidate.motion_registration_position(&e.id)
            {
                affected.push(e.id.clone());
            }
        }
        if clips_changed {
            for (id, _) in self
                .motion_lookup()
                .tracks
                .iter()
                .chain(candidate.motion_lookup().tracks.iter())
            {
                if self.track_view(id).map(|(a, t)| (&a.id, t))
                    != candidate.track_view(id).map(|(a, t)| (&a.id, t))
                {
                    affected.push(id.clone());
                }
            }
            for (id, _) in self
                .motion_lookup()
                .keys
                .iter()
                .chain(candidate.motion_lookup().keys.iter())
            {
                if self.key_view(id).map(|(a, t, k)| (&a.id, t.id(), k))
                    != candidate.key_view(id).map(|(a, t, k)| (&a.id, t.id(), k))
                {
                    affected.push(id.clone());
                }
            }
            for (id, _) in self
                .motion_lookup()
                .events
                .iter()
                .chain(candidate.motion_lookup().events.iter())
            {
                if self.get_motion_event(id).map(|(a, e)| (&a.id, e))
                    != candidate.get_motion_event(id).map(|(a, e)| (&a.id, e))
                {
                    affected.push(id.clone());
                }
            }
        }
        affected.sort();
        affected.dedup();
        affected
    }
}
struct MotionContent {
    motions: HashMap<String, Arc<MotionClipView>>,
    motion_order: Vec<String>,
    motion_groups: Vec<MotionGroup>,
    motion_roots: Vec<MotionRegistration>,
}
struct MotionWorkspace<'a, 'b> {
    source: &'a Model<'b>,
    content: MotionContent,
}
impl<'a, 'b> MotionWorkspace<'a, 'b> {
    fn new(source: &'a Model<'b>) -> Self {
        Self {
            source,
            content: MotionContent {
                motions: source.content.motions.shared_clones(),
                motion_order: source.motion_order().to_vec(),
                motion_groups: source.motion_groups().to_vec(),
                motion_roots: source.motion_roots().to_vec(),
            },
        }
    }
    fn model(&self) -> Model<'_> {
        Model::new(ModelContent {
            motions: RecordView::Shared(&self.content.motions),
            motion_index: None,
            motion_order: &self.content.motion_order,
            motion_groups: &self.content.motion_groups,
            motion_roots: &self.content.motion_roots,
            ..self.source.content.clone()
        })
    }
    fn motion_roots(&self) -> &[MotionRegistration] {
        &self.content.motion_roots
    }
    fn motion_registrations(&self) -> impl Iterator<Item = &MotionRegistration> {
        self.content
            .motion_groups
            .iter()
            .flat_map(|g| &g.entries)
            .chain(&self.content.motion_roots)
    }
    fn get_motion_group(&self, id: &str) -> Option<&MotionGroup> {
        self.content.motion_groups.iter().find(|g| g.id == id)
    }
    fn create_motion(&mut self, clip: MotionClipView) -> Result<(), Status> {
        let model = self.model();
        model.validate_motion_unlocked(&clip)?;
        model.validate_motion(&clip).into_result()?;
        self.content.motion_order.push(clip.id.clone());
        self.content.motions.insert(clip.id.clone(), Arc::new(clip));
        self.ensure_motion_roots();
        Ok(())
    }
    fn container_mut(
        &mut self,
        dest: &MotionContainer,
    ) -> Result<&mut Vec<MotionRegistration>, Status> {
        match dest {
            MotionContainer::Root => Ok(&mut self.content.motion_roots),
            MotionContainer::Group(id) => self
                .content
                .motion_groups
                .iter_mut()
                .find(|g| g.id == *id)
                .map(|g| &mut g.entries)
                .ok_or_else(|| Status::error("MISSING_MOTION_GROUP", id)),
        }
    }
    fn retain_registrations(&mut self, ids: &[String]) {
        self.content.motion_roots.retain(|e| !ids.contains(&e.id));
        for g in &mut self.content.motion_groups {
            g.entries.retain(|e| !ids.contains(&e.id));
        }
    }
    fn insert_registrations(
        &mut self,
        dest: &MotionContainer,
        before: &Option<String>,
        entries: Vec<MotionRegistration>,
    ) -> Result<(), Status> {
        let target = self.container_mut(dest)?;
        let index = match before {
            None => target.len(),
            Some(id) => target
                .iter()
                .position(|e| e.id == *id)
                .ok_or_else(|| Status::error("INVALID_PLACEMENT", id))?,
        };
        target.splice(index..index, entries);
        Ok(())
    }
    fn remove_registrations_preserving_last(&mut self, entries: Vec<MotionRegistration>) {
        let selected: Vec<_> = entries.iter().map(|e| e.id.clone()).collect();
        let mut protected: HashSet<String> = HashSet::new();
        let mut protected_clips = HashSet::new();
        let mut migrate = vec![];
        for e in &entries {
            if self
                .motion_registrations()
                .filter(|r| r.clip_id == e.clip_id)
                .all(|r| selected.contains(&r.id))
                && protected_clips.insert(e.clip_id.clone())
            {
                let keep = self
                    .motion_roots()
                    .iter()
                    .find(|r| r.clip_id == e.clip_id)
                    .unwrap_or(e);
                protected.insert(keep.id.clone());
                if !self.motion_roots().iter().any(|r| r.id == keep.id) {
                    migrate.push(keep.clone());
                }
            }
        }
        self.retain_registrations(
            &selected
                .into_iter()
                .filter(|id| !protected.contains(id))
                .collect::<Vec<_>>(),
        );
        self.retain_registrations(&migrate.iter().map(|e| e.id.clone()).collect::<Vec<_>>());
        self.content.motion_roots.extend(migrate);
    }
    pub(super) fn ensure_motion_roots(&mut self) {
        for id in self.content.motion_order.clone() {
            if !self.motion_registrations().any(|e| e.clip_id == id) {
                self.content.motion_roots.push(MotionRegistration {
                    id: uuid::Uuid::new_v4().to_string(),
                    clip_id: id,
                    fade_in: None,
                    fade_out: None,
                    sound: None,
                    extensions: Default::default(),
                });
            }
        }
    }
}
fn clip_ids(c: &MotionClipView) -> Vec<String> {
    c.child_ids().map(str::to_owned).collect()
}

#[derive(Debug, Clone, Default)]
pub(crate) struct MotionLookup {
    positions: Vec<(String, usize)>,
    tracks: HashMap<String, usize>,
    keys: HashMap<String, (usize, usize)>,
    events: HashMap<String, (String, usize)>,
}
impl MotionLookup {
    pub(crate) fn contains(&self, id: &str) -> bool {
        self.keys.contains_key(id) || self.tracks.contains_key(id) || self.events.contains_key(id)
    }
}
