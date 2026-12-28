//! Direct tracks keep execution order independently of timeline display order.
//! A use owns the binding and fade metadata. Its definition owns the keys.
use super::*;
use crate::function::{Application, Call, Curve, Export, Target};
use crate::function::{FunctionDef, Timeline};
use crate::skeleton::SkeletalChannels;
use crate::SharedVec;
use std::collections::HashSet;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct TrackUse {
    pub call: Call,
    pub application: Application,
    pub definition: Arc<FunctionDef>,
    /// The timeline and editor address keys globally. Aliases give each
    /// additional call local, lockable IDs without copying the stored curve.
    pub key_aliases: BTreeMap<String, String>,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl TrackUse {
    pub fn is_motion_channel(&self) -> bool {
        matches!(self.definition.as_ref(), FunctionDef::Curve(_))
            && self.application.target.skeletal_channel().is_none()
    }

    pub fn curve(&self) -> Option<&Curve> {
        match self.definition.as_ref() {
            FunctionDef::Curve(c) => Some(c),
            _ => None,
        }
    }

    fn shareable_curve(&self) -> bool {
        self.curve().is_some() && Self::supports_curve_properties(&self.application.target)
    }

    pub(super) fn supports_curve_properties(target: &Target) -> bool {
        matches!(
            target.skeletal_channel(),
            None | Some((_, crate::skeleton::Channel::Bone(_)))
        )
    }

    pub(crate) fn motion_channel_curve(&self) -> &Curve {
        self.curve().expect("numeric track")
    }

    pub fn export(&self) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: match self.definition.as_ref() {
                FunctionDef::Curve(c) => c.output_id.clone(),
                FunctionDef::Timeline(_) => Timeline::OUTPUT.into(),
                _ => unreachable!("validated motion track"),
            },
        }
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &str> {
        let curve = self.motion_channel_curve();
        std::iter::once(curve.initial.id.as_str())
            .chain(curve.segments.iter().map(|s| s.end.id.as_str()))
    }

    pub(super) fn local_key<'a>(&'a self, key: &'a str) -> &'a str {
        self.key_aliases.get(key).map_or(key, String::as_str)
    }

    fn from_data(
        mut track: TrackData,
        private_owner: Option<&str>,
        previous: Option<&Arc<Self>>,
    ) -> Arc<Self> {
        let mut key_aliases = BTreeMap::new();
        if let Some(old) = previous.filter(|u| !u.key_aliases.is_empty()) {
            let by_alias: HashMap<_, _> = old
                .key_aliases
                .iter()
                .map(|(key, alias)| (alias.as_str(), key))
                .collect();
            map_keys(&mut track.content, |id| {
                if let Some(key) = by_alias.get(id.as_str()) {
                    key_aliases.insert((*key).clone(), std::mem::replace(id, (*key).clone()));
                }
            });
        }
        let target = track.binding.into();
        let call = previous.map(|p| p.call.clone()).unwrap_or_else(|| {
            let kind = if matches!(track.content, TrackContent::Numeric { .. }) {
                "curve"
            } else {
                "timeline"
            };
            Call {
                id: track.id.clone(),
                function_id: match private_owner {
                    Some(owner) => format!("{kind}/{owner}/{}", track.id),
                    None => format!("{kind}/{}", track.id),
                },
                arguments: BTreeMap::from([(Timeline::INPUT.into(), "time".into())]),
                weights: None,
            }
        });
        let definition = match (previous, &track.content) {
            (
                Some(old),
                TrackContent::Numeric {
                    before_first,
                    initial,
                    segments,
                },
            ) if old.curve().is_some_and(|curve| {
                curve.before_first == *before_first
                    && curve.initial == *initial
                    && (Arc::ptr_eq(&curve.segments, segments) || curve.segments == *segments)
            }) =>
            {
                old.definition.clone()
            }
            _ => {
                let body = track
                    .content
                    .into_definition(previous.and_then(|u| u.curve()));
                match previous {
                    Some(old) if *old.definition == body => old.definition.clone(),
                    _ => Arc::new(body),
                }
            }
        };
        let next = Self {
            call,
            definition,
            key_aliases,
            application: Application {
                weight: None,
                id: track.id.clone(),
                output_id: track.id,
                target,
            },
            fade_in: track.fade_in,
            fade_out: track.fade_out,
            extensions: track.extensions,
        };
        match previous {
            Some(old)
                if Arc::ptr_eq(&old.definition, &next.definition)
                    && old.application == next.application
                    && old.key_aliases == next.key_aliases
                    && old.fade_in == next.fade_in
                    && old.fade_out == next.fade_out
                    && old.extensions == next.extensions =>
            {
                old.clone()
            }
            _ => Arc::new(next),
        }
    }

    /// Return the editable payload with call-local key identities. Event
    /// streams live outside the direct track collection.
    pub fn data(&self) -> Option<TrackData> {
        self.data_page(0, usize::MAX)
    }

    pub fn data_page(&self, offset: usize, limit: usize) -> Option<TrackData> {
        let mut track = TrackData {
            id: self.application.id.clone(),
            binding: self.application.target.clone().try_into().ok()?,
            content: TrackContent::from_page(&self.definition, offset, limit)?,
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            extensions: self.extensions.clone(),
        };
        if !self.key_aliases.is_empty() {
            map_keys(&mut track.content, |id| {
                if let Some(alias) = self.key_aliases.get(id) {
                    id.clone_from(alias);
                }
            });
        }
        Some(track)
    }

    fn project(&self) -> MotionTrack {
        let data = self.data().expect("direct track");
        let TrackContent::Numeric {
            initial,
            segments,
            before_first,
        } = data.content
        else {
            unreachable!("numeric projection")
        };
        // Draft projections preserve invalid target keys until admission.
        let target = match data.binding {
            TrackBinding::Property { key, .. } => MotionTrackTarget::Property { key },
            TrackBinding::Model { runtime_id } => MotionTrackTarget::Model { runtime_id },
            binding => Target::from(binding)
                .motion_channel()
                .expect("continuous channel"),
        };
        MotionTrack {
            before_first,
            id: data.id,
            target,
            initial,
            segments,
            fade_in: data.fade_in,
            fade_out: data.fade_out,
            extensions: data.extensions,
        }
    }
}

fn map_keys(content: &mut TrackContent, mut visit: impl FnMut(&mut String)) {
    let TrackContent::Numeric {
        initial, segments, ..
    } = content
    else {
        unreachable!("only numeric tracks support aliases")
    };
    visit(&mut initial.id);
    for segment in Arc::make_mut(segments) {
        visit(&mut segment.end.id);
    }
}

#[derive(Debug, Default)]
pub struct MotionTracks {
    pub(super) uses: Vec<Arc<TrackUse>>,
    index: OnceLock<HashMap<String, usize>>,
    projection: OnceLock<SharedVec<MotionTrack>>,
    pub(super) channels: OnceLock<Arc<SkeletalChannels>>,
}
impl PartialEq for MotionTracks {
    fn eq(&self, other: &Self) -> bool {
        self.uses == other.uses
    }
}

impl MotionTracks {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &TrackUse> + Clone {
        self.uses.iter().map(Arc::as_ref)
    }

    pub(super) fn shareable_curves(&self) -> impl Iterator<Item = &TrackUse> {
        self.iter().filter(|u| u.shareable_curve())
    }

    pub fn standard(&self) -> impl Iterator<Item = &TrackUse> {
        self.iter().filter(|u| u.is_motion_channel())
    }
    pub fn get(&self, id: &str) -> Option<&TrackUse> {
        let index = self.index.get_or_init(|| {
            self.iter()
                .enumerate()
                .map(|(i, u)| (u.application.id.clone(), i))
                .collect()
        });
        self.uses.get(*index.get(id)?).map(Arc::as_ref)
    }

    pub(super) fn project(&self) -> SharedVec<MotionTrack> {
        self.projection
            .get_or_init(|| self.standard().map(TrackUse::project).collect())
            .clone()
    }

    pub(super) fn from_tracks(
        tracks: SharedVec<MotionTrack>,
        execution_order: &[String],
        channels: Option<Arc<SkeletalChannels>>,
        private_owner: Option<&str>,
        previous: Option<&Self>,
    ) -> Arc<Self> {
        let old = previous.into_iter().flat_map(|s| s.uses.iter());
        let by_id: HashMap<_, _> = old.clone().map(|u| (u.call.id.as_str(), u)).collect();
        let mut uses: Vec<_> = tracks
            .into_iter()
            .map(|track| {
                let prior = by_id
                    .get(track.id.as_str())
                    .copied()
                    .filter(|u| u.is_motion_channel());
                TrackUse::from_data(track.into(), private_owner, prior)
            })
            .collect();
        let reuse_channels = previous
            .and_then(|s| s.channels.get())
            .zip(channels.as_ref())
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b));
        if reuse_channels {
            uses.extend(old.filter(|u| !u.is_motion_channel()).cloned());
        } else {
            for track in channels.iter().flat_map(|s| s.tracks()) {
                let prior = by_id
                    .get(track.id())
                    .copied()
                    .filter(|u| !u.is_motion_channel());
                let mut data: TrackData = track.try_into().expect("validated channel");
                // The sampling projection only contains the local keys. Keep
                // call metadata when rebuilding it after a pose edit.
                if let Some(old) = prior {
                    data.fade_in = old.fade_in;
                    data.fade_out = old.fade_out;
                    data.extensions.clone_from(&old.extensions);
                }
                uses.push(TrackUse::from_data(data, private_owner, prior));
            }
        }
        if !execution_order.is_empty() {
            let positions: HashMap<_, _> = execution_order
                .iter()
                .enumerate()
                .map(|(i, id)| (id.as_str(), i))
                .collect();
            uses.sort_by_key(|u| {
                positions
                    .get(u.call.id.as_str())
                    .copied()
                    .unwrap_or(usize::MAX)
            });
        }
        let result = Self {
            uses,
            ..Default::default()
        };
        if reuse_channels {
            result.channels.set(channels.unwrap()).unwrap();
        }
        Arc::new(result)
    }

    pub(super) fn unchanged(
        &self,
        tracks: &SharedVec<MotionTrack>,
        channels: Option<&Arc<SkeletalChannels>>,
    ) -> bool {
        self.projection
            .get()
            .is_some_and(|v| std::ptr::eq(&**v, &**tracks))
            && channels.is_none_or(|c| self.channels.get().is_some_and(|old| Arc::ptr_eq(old, c)))
    }
}

impl TrackUse {
    /// Preserve every surviving local key, including when keys are reordered.
    /// A new key already has an ID in the edited call. Other calls allocate one.
    fn follow(&mut self, curve: Arc<FunctionDef>) {
        let FunctionDef::Curve(body) = curve.as_ref() else {
            unreachable!("linked curve")
        };
        let old: BTreeSet<_> = self.keys().collect();
        let keys = std::iter::once(&body.initial.id).chain(body.segments.iter().map(|s| &s.end.id));
        self.key_aliases = keys
            .filter_map(|id| {
                let alias = if old.contains(id.as_str()) {
                    self.key_aliases.get(id)?.clone()
                } else {
                    uuid::Uuid::new_v4().to_string()
                };
                Some((id.clone(), alias))
            })
            .collect();
        self.definition = curve;
    }
}

impl MotionSource {
    fn update_curves(&mut self, changed: &BTreeMap<String, Arc<FunctionDef>>) {
        if self
            .tracks
            .iter()
            .any(|u| changed.contains_key(&u.call.function_id))
        {
            let mut uses = self.tracks.uses.clone();
            for usage in &mut uses {
                if let Some(curve) = changed.get(&usage.call.function_id) {
                    Arc::make_mut(usage).follow(curve.clone());
                }
            }
            self.tracks = Arc::new(MotionTracks {
                uses,
                ..Default::default()
            });
        }
    }
}

impl DocumentBuilder {
    /// Resolve sharing against this draft, including links made earlier in the batch.
    pub fn shared_motion_tracks(&mut self, id: &str) -> Result<BTreeSet<String>, Status> {
        if !self.content.has_linked_curves
            && self.content.function_wiring.roots.is_empty()
            && self.content.unprojected_calls().next().is_none()
        {
            return Ok(BTreeSet::new());
        }
        let motion = self.motion_source_for_edit(id)?;
        // Any other call to the leaf is a reader. A call to the enclosing
        // motion still edits the same source and doesn't create a second track.
        let mut shared: HashSet<_> = self
            .content
            .unprojected_calls()
            .map(|call| &call.function_id)
            .collect();
        if self.content.has_linked_curves {
            let mut seen = HashSet::new();
            for usage in self
                .content
                .motions
                .ordered()
                .filter_map(FunctionRecord::source)
                .flat_map(|s| s.tracks.iter())
            {
                if !seen.insert(&usage.call.function_id) {
                    shared.insert(&usage.call.function_id);
                }
            }
        }
        let outputs: HashSet<_> = self
            .content
            .function_wiring
            .roots
            .get(id)
            .into_iter()
            .flat_map(|root| root.output_sources())
            .collect();
        Ok(motion
            .tracks
            .iter()
            .filter(|u| {
                shared.contains(&u.call.function_id) || outputs.contains(u.call.id.as_str())
            })
            .map(|u| u.call.id.clone())
            .collect())
    }

    fn motion_source_for_edit(&mut self, id: &str) -> Result<Arc<MotionSource>, Status> {
        let previous = self
            .base
            .content
            .motions
            .get(id)
            .and_then(FunctionRecord::source_handle)
            .cloned();
        self.content.motions.publish(id, previous);
        self.content
            .motions
            .get(id)
            .and_then(FunctionRecord::source_handle)
            .cloned()
            .ok_or_else(|| Status::error("MISSING_OBJECT", id))
    }

    fn install_motion_source(&mut self, source: MotionSource) -> Result<(), Status> {
        let id = source.id.clone();
        let record: FunctionRecord<MotionClipView> = FunctionRecord::Published {
            source: Arc::new(source),
            view: OnceLock::new(),
        };
        self.content.model().validate_motion_unlocked(&record)?;
        if !self.editor_state().objects.is_empty() {
            let retained: BTreeSet<_> = record.child_ids().collect();
            let removed: Vec<_> = self
                .motion(&id)
                .unwrap()
                .child_ids()
                .filter(|id| {
                    !retained.contains(id) && self.editor_state().objects.contains_key(*id)
                })
                .map(str::to_owned)
                .collect();
            self.clear_owned_editor_objects(&removed);
        }
        self.touched
            .entry(RecordDomain::Motion)
            .or_default()
            .insert(id.clone());
        self.content.motions.insert(id, record);
        Ok(())
    }

    /// All candidates for a command came from the same snapshot. Resolve
    /// changes once per definition before installing any of the candidates.
    pub(super) fn replace_linked_motions(
        &mut self,
        clips: impl IntoIterator<Item = MotionClipView>,
    ) -> Result<(), Status> {
        let mut changed = BTreeMap::new();
        let mut replacements = BTreeMap::new();
        for mut clip in clips {
            motions::normalize_motion(&mut clip)?;
            let old = self.motion_source_for_edit(&clip.id)?;
            let next = clip.into_source(Some(old.clone()));
            next.collect_curve_changes(&old, &mut changed)?;
            replacements.insert(next.id.clone(), next);
        }
        self.install_changed_sources(replacements, changed)
    }

    fn install_changed_sources(
        &mut self,
        mut replacements: BTreeMap<String, MotionSource>,
        changed: BTreeMap<String, Arc<FunctionDef>>,
    ) -> Result<(), Status> {
        if !changed.is_empty() {
            let affected: Vec<_> = self
                .motion_order()
                .iter()
                .filter(|id| !replacements.contains_key(*id))
                .filter(|id| {
                    self.content
                        .motions
                        .get(id)
                        .and_then(FunctionRecord::source)
                        .or_else(|| self.base.motion_source(id))
                        .is_some_and(|m| {
                            m.tracks
                                .iter()
                                .any(|u| changed.contains_key(&u.call.function_id))
                        })
                })
                .cloned()
                .collect();
            for id in affected {
                let source = (*self.motion_source_for_edit(&id)?).clone();
                replacements.insert(id, source);
            }
        }
        for mut next in replacements.into_values() {
            next.update_curves(&changed);
            self.install_motion_source(next)?;
        }
        Ok(())
    }
}

impl DocumentState {
    /// Check sharing without projecting motion tracks or cloning any keys.
    pub fn has_shared_motion_curves(&self) -> bool {
        if !self.content.has_linked_curves {
            return false;
        }
        let mut seen = std::collections::HashSet::new();
        self.content
            .motions
            .ordered()
            .filter_map(FunctionRecord::source)
            .flat_map(|m| m.tracks.shareable_curves())
            .any(|u| !seen.insert(&u.call.function_id))
    }

    /// Inspector fast path for the usual project without linked tracks.
    pub fn motion_curve_peer(&self, track: &str) -> Option<&str> {
        if !self.content.has_linked_curves {
            return None;
        }
        self.motion_curve_users(track)
            .ok()?
            .into_iter()
            .find(|&id| id != track)
    }

    /// The stable track IDs a curve edit will reach, in library and execution order.
    pub fn motion_curve_users(&self, track: &str) -> Result<Vec<&str>, Status> {
        let users = || {
            self.content
                .motions
                .ordered()
                .filter_map(FunctionRecord::source)
                .flat_map(|m| m.tracks.shareable_curves())
        };
        let source = users()
            .find(|u| u.call.id == track)
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", track))?;
        Ok(users()
            .filter(|u| u.call.function_id == source.call.function_id)
            .map(|u| u.call.id.as_str())
            .collect())
    }
}

impl DocumentBuilder {
    fn locate_curve(&mut self, track: &str) -> Result<(Arc<MotionSource>, usize), Status> {
        let id = self
            .content
            .model()
            .track_view(track)
            .map(|(clip, _)| clip.id.clone())
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", track))?;
        let motion = self.motion_source_for_edit(&id)?;
        let index = motion
            .tracks
            .iter()
            .position(|u| u.call.id == track && u.shareable_curve())
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", track))?;
        Ok((motion, index))
    }

    /// Moving a track between composites moves the call, including its key aliases.
    /// Copy operations intentionally construct fresh private definitions.
    pub(super) fn moved_curves(
        &mut self,
        edit: &MotionEdit,
    ) -> Result<Option<(String, Vec<Arc<TrackUse>>)>, Status> {
        let MotionEdit::MoveTracks {
            ids,
            destination,
            copy: false,
            ..
        } = edit
        else {
            return Ok(None);
        };
        let mut uses = Vec::new();
        for id in ids {
            let (source, i) = self.locate_curve(id)?;
            if source.id != *destination {
                uses.push(source.tracks.uses[i].clone());
            }
        }
        Ok((!uses.is_empty()).then(|| (destination.clone(), uses)))
    }

    pub(super) fn restore_moved_curves(
        &mut self,
        id: &str,
        moved: Vec<Arc<TrackUse>>,
    ) -> Result<(), Status> {
        let mut motion = (*self.motion_source_for_edit(id)?).clone();
        let mut uses = motion.tracks.uses.clone();
        for usage in moved {
            let target = uses
                .iter_mut()
                .find(|u| u.call.id == usage.call.id)
                .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", &usage.call.id))?;
            *target = usage;
        }
        motion.tracks = Arc::new(MotionTracks {
            uses,
            ..Default::default()
        });
        self.install_motion_source(motion)
    }

    pub fn link_motion_curve(
        &mut self,
        clip: &str,
        track: &str,
        source_track: Option<&str>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let (motion, index) = this.locate_curve(track)?;
            if clip != motion.id {
                return Err(Status::error("MISSING_MOTION_TRACK", track));
            }
            if this.motion(clip).unwrap().has_extensions() {
                return Err(Status::error("OPAQUE_EDIT_REQUIRES_IMPORT", clip));
            }
            let mut uses = motion.tracks.uses.clone();
            let target = Arc::make_mut(&mut uses[index]);
            if let Some(source_track) = source_track {
                let (source, i) = this.locate_curve(source_track)?;
                if this.motion(&source.id).unwrap().has_extensions() {
                    return Err(Status::error("OPAQUE_EDIT_REQUIRES_IMPORT", &source.id));
                }
                let from = &source.tracks.uses[i];
                if from.call.function_id == target.call.function_id {
                    return Ok(());
                }
                // Existing fades and targets remain properties of this call.
                // Replacing the source replaces the keys. Keep local identities only
                // when both calls already address the very same definition.
                target.call.function_id.clone_from(&from.call.function_id);
                target.call.arguments.clone_from(&from.call.arguments);
                target.definition = from.definition.clone();
                target.key_aliases = from
                    .keys()
                    .map(|key| (key.to_owned(), uuid::Uuid::new_v4().to_string()))
                    .collect();
                this.content.has_linked_curves = true;
            } else {
                // Splitting the definition leaves all consumers of this call
                // attached to its result. Such a split cannot isolate the edit.
                if this
                    .content
                    .function_wiring
                    .roots
                    .get(clip)
                    .is_some_and(|root| root.output_sources().any(|id| id == track))
                {
                    return Err(Status::error("SHARED_FUNCTION_SOURCE", track));
                }
                if !this.shared_motion_tracks(clip)?.contains(track) {
                    return Ok(());
                }
                // Materialize the local identity space without changing any selection.
                target.call.function_id = format!("curve/{}", uuid::Uuid::new_v4());
                let local = target.data().expect("direct numeric curve");
                target.definition = Arc::new(local.content.into_definition(target.curve()));
                target.key_aliases.clear();
            }
            this.content.model().motion_unlocked(track)?;
            let mut result = (*motion).clone();
            result.tracks = Arc::new(MotionTracks {
                uses,
                ..Default::default()
            });
            this.install_motion_source(result)
        })
    }
}

impl MotionSource {
    fn collect_curve_changes(
        &self,
        old: &Self,
        changed: &mut BTreeMap<String, Arc<FunctionDef>>,
    ) -> Result<(), Status> {
        for usage in self.tracks.shareable_curves() {
            let Some(before) = old
                .tracks
                .get(&usage.call.id)
                .filter(|u| u.shareable_curve())
            else {
                continue;
            };
            if !Arc::ptr_eq(&usage.definition, &before.definition) {
                let id = &usage.call.function_id;
                if changed
                    .insert(id.clone(), usage.definition.clone())
                    .is_some_and(|other| other != usage.definition)
                {
                    return Err(Status::error("CONFLICTING_FUNCTION", id));
                }
            }
        }
        Ok(())
    }
}

/// A direct-track candidate holds references to the original uses. Materialize
/// only selected payloads and keep untouched ports, aliases and definitions.
pub struct MotionTrackDraft {
    base: Arc<MotionSource>,
    uses: Vec<Arc<TrackUse>>,
    positions: HashMap<String, usize>,
    removed: BTreeSet<String>,
}

impl MotionTrackDraft {
    pub fn create(&mut self, track: TrackData) -> Result<(), Status> {
        let id = &track.id;
        if id.is_empty() || self.positions.contains_key(id) || self.removed.contains(id) {
            return Err(Status::error("DUPLICATE_ID", id));
        }
        let target = Target::from(track.binding.clone());
        if matches!(track.content, TrackContent::Numeric { .. })
            && TrackUse::supports_curve_properties(&target)
        {
            if target.skeletal_channel().is_none() && target.motion_channel().is_none() {
                return Err(Status::error("INCOMPATIBLE_FUNCTION_TARGET", id));
            }
            if [track.fade_in, track.fade_out]
                .into_iter()
                .flatten()
                .any(|v| !v.is_finite() || v < 0.)
            {
                return Err(Status::error("INVALID_MOTION_TRACK", id));
            }
        } else if track.fade_in.is_some()
            || track.fade_out.is_some()
            || !track.extensions.is_empty()
        {
            return Err(Status::error("INVALID_MOTION_TRACK", id));
        }
        self.positions.insert(id.clone(), self.uses.len());
        self.uses.push(TrackUse::from_data(track, None, None));
        Ok(())
    }

    pub fn replace_content(&mut self, id: &str, content: TrackContent) -> Result<(), Status> {
        let i = *self
            .positions
            .get(id)
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", id))?;
        let old = &self.uses[i];
        let mut data = old
            .data()
            .ok_or_else(|| Status::error("READ_ONLY_MOTION_TRACK", id))?;
        if data.content == content {
            return Ok(());
        }
        let compatible = std::mem::discriminant(&data.content) == std::mem::discriminant(&content);
        if !compatible {
            return Err(Status::error("INCOMPATIBLE_TRACK_CONTENT", id));
        }
        data.content = content;
        let mut next = TrackUse::from_data(data, None, Some(old));
        Arc::make_mut(&mut next).application = old.application.clone();
        self.uses[i] = next;
        Ok(())
    }

    pub fn delete(&mut self, id: String) -> Result<(), Status> {
        self.positions
            .remove(&id)
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", &id))?;
        self.removed.insert(id);
        Ok(())
    }
}

impl DocumentBuilder {
    pub fn motion_track_draft(&mut self, id: &str) -> Result<MotionTrackDraft, Status> {
        let base = self.motion_source_for_edit(id)?;
        let positions = base
            .tracks
            .iter()
            .enumerate()
            .map(|(i, u)| (u.call.id.clone(), i))
            .collect();
        Ok(MotionTrackDraft {
            uses: base.tracks.uses.clone(),
            base,
            positions,
            removed: BTreeSet::new(),
        })
    }

    pub fn available_motion_binding(&self, id: &str) -> String {
        std::iter::once(id.to_owned())
            .chain((2..).map(|n| format!("{id} ({n})")))
            .find(|name| {
                !self.motion_order().iter().any(|m| {
                    self.motion(m)
                        .and_then(|c| c.skeletal.as_ref())
                        .is_some_and(|s| s.binding_name == *name)
                })
            })
            .unwrap()
    }

    pub fn install_motion_tracks(
        &mut self,
        mut draft: MotionTrackDraft,
        check: impl FnOnce(&DocumentBuilder, &MotionClipView) -> Result<(), Status>,
    ) -> Result<(), Status> {
        self.write(|this| {
            let old = draft.base;
            if !Arc::ptr_eq(&this.motion_source_for_edit(&old.id)?, &old) {
                return Err(Status::error("STALE_SOURCE", &old.id));
            }
            let mut next = (*old).clone();
            if !next.track_order.is_empty() {
                next.track_order.extend(
                    draft.uses[old.tracks.uses.len()..]
                        .iter()
                        .map(|u| u.call.id.clone()),
                );
                next.track_order.retain(|id| !draft.removed.contains(id));
            }
            draft.uses.retain(|u| !draft.removed.contains(&u.call.id));
            let tracks = MotionTracks {
                uses: draft.uses,
                ..Default::default()
            };
            if tracks.iter().any(|u| !u.is_motion_channel()) {
                tracks.try_channels()?;
                next.skeletal_binding
                    .get_or_insert_with(|| this.available_motion_binding(&old.id));
            }
            next.tracks = Arc::new(tracks);
            let mut view = MotionClipView::project(&next);
            let before = view.clone();
            motions::normalize_motion(&mut view)?;
            if view != before {
                next = view.clone().into_source(Some(Arc::new(next)));
            }
            this.check_part_aliases(&view)?;
            check(this, &view)?;
            let status = this.validate_motion(&view);
            if !status.is_ok() {
                return Err(status);
            }
            if this.content.has_linked_curves {
                let mut changed = BTreeMap::new();
                next.collect_curve_changes(&old, &mut changed)?;
                this.install_changed_sources(BTreeMap::from([(next.id.clone(), next)]), changed)
            } else {
                this.install_motion_source(next)
            }
        })
    }
}
