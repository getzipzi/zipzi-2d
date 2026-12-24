//! Continuous tracks keep execution order independently of timeline display
//! order. A use owns channel and fade metadata. Its curve owns the keys.
use super::*;
use crate::function::{Application, Call, Curve, Export, Target};
use crate::SharedVec;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq)]
pub struct MotionCurveUse {
    pub call: Call,
    pub application: Application,
    pub definition: Arc<Curve>,
    /// The timeline and editor address keys globally. Aliases give each
    /// additional call local, lockable IDs without copying the stored curve.
    pub key_aliases: BTreeMap<String, String>,
    pub fade_in: Option<f32>,
    pub fade_out: Option<f32>,
    pub extensions: BTreeMap<String, serde_json::Value>,
}

impl MotionCurveUse {
    pub fn export(&self) -> Export {
        Export {
            id: self.application.output_id.clone(),
            call_id: self.call.id.clone(),
            output_id: self.definition.output_id.clone(),
        }
    }

    pub(super) fn keys(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.definition.initial.id.as_str())
            .chain(self.definition.segments.iter().map(|s| s.end.id.as_str()))
    }

    pub(super) fn local_key<'a>(&'a self, key: &'a str) -> &'a str {
        self.key_aliases.get(key).map_or(key, String::as_str)
    }

    fn from_track(
        mut track: MotionTrack,
        private_owner: Option<&str>,
        previous: Option<&Self>,
    ) -> Self {
        let mut key_aliases = BTreeMap::new();
        if let Some(old) = previous.filter(|u| !u.key_aliases.is_empty()) {
            let by_alias: HashMap<_, _> = old
                .key_aliases
                .iter()
                .map(|(key, alias)| (alias.as_str(), key))
                .collect();
            map_keys(&mut track, |id| {
                if let Some(key) = by_alias.get(id.as_str()) {
                    key_aliases.insert((*key).clone(), std::mem::replace(id, (*key).clone()));
                }
            });
        }
        let target = Target::from_motion(track.target);
        let call = previous.map(|p| p.call.clone()).unwrap_or_else(|| Call {
            id: track.id.clone(),
            function_id: match private_owner {
                Some(id) => format!("curve/{id}/{}", track.id),
                None => format!("curve/{}", track.id),
            },
            arguments: BTreeMap::from([("t".into(), "time".into())]),
            weights: None,
        });
        let definition = match previous {
            Some(p)
                if p.definition.initial == track.initial
                    && (Arc::ptr_eq(&p.definition.segments, &track.segments)
                        || p.definition.segments == track.segments) =>
            {
                p.definition.clone()
            }
            _ => Arc::new(Curve {
                sampling: zipzi_contract::function::CurveSampling::Standard,
                signature: previous.and_then(|u| u.definition.signature),
                input_id: previous.map_or_else(|| "t".into(), |u| u.definition.input_id.clone()),
                output_id: previous
                    .map_or_else(|| "value".into(), |u| u.definition.output_id.clone()),
                initial: track.initial,
                segments: track.segments,
            }),
        };
        Self {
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
        }
    }

    fn project(&self) -> MotionTrack {
        // Draft curves are projected before admission. Preserve even invalid
        // property keys so that channel validation can report the track ID.
        let target = match &self.application.target {
            Target::Property { key, .. } => MotionTrackTarget::Property { key: key.clone() },
            Target::ModelEffect { runtime_id } => MotionTrackTarget::Model {
                runtime_id: runtime_id.clone(),
            },
            t => t.motion_channel().expect("continuous channel"),
        };
        let mut track = MotionTrack {
            id: self.application.id.clone(),
            target,
            initial: self.definition.initial.clone(),
            segments: self.definition.segments.clone(),
            fade_in: self.fade_in,
            fade_out: self.fade_out,
            extensions: self.extensions.clone(),
        };
        if !self.key_aliases.is_empty() {
            map_keys(&mut track, |id| {
                if let Some(alias) = self.key_aliases.get(id) {
                    id.clone_from(alias);
                }
            });
        }
        track
    }
}

fn map_keys(track: &mut MotionTrack, mut visit: impl FnMut(&mut String)) {
    visit(&mut track.initial.id);
    for segment in Arc::make_mut(&mut track.segments) {
        visit(&mut segment.end.id);
    }
}

#[derive(Debug, Default)]
pub struct MotionCurves {
    pub(super) uses: Vec<MotionCurveUse>,
    projection: OnceLock<SharedVec<MotionTrack>>,
}
impl PartialEq for MotionCurves {
    fn eq(&self, other: &Self) -> bool {
        self.uses == other.uses
    }
}

impl MotionCurves {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = &MotionCurveUse> {
        self.uses.iter()
    }

    pub fn get(&self, id: &str) -> Option<&MotionCurveUse> {
        self.uses.iter().find(|u| u.application.id == id)
    }

    pub(super) fn project(&self) -> SharedVec<MotionTrack> {
        self.projection
            .get_or_init(|| self.iter().map(MotionCurveUse::project).collect())
            .clone()
    }

    pub(super) fn from_tracks(
        tracks: SharedVec<MotionTrack>,
        private_owner: Option<&str>,
        previous: Option<Arc<Self>>,
    ) -> Arc<Self> {
        // Fade and registration edits keep the entire shared block. A point
        // edit may detach the track list and just one segment allocation.
        if let Some(old) = &previous {
            if old
                .projection
                .get()
                .is_some_and(|v| std::ptr::eq(&**v, &*tracks))
            {
                return old.clone();
            }
        }
        let by_id: HashMap<_, _> = previous
            .iter()
            .flat_map(|set| set.iter())
            .map(|u| (u.application.id.as_str(), u))
            .collect();
        let uses = tracks
            .into_iter()
            .map(|track| {
                let old = by_id.get(track.id.as_str()).copied();
                MotionCurveUse::from_track(track, private_owner, old)
            })
            .collect();
        Arc::new(Self {
            uses,
            projection: OnceLock::new(),
        })
    }
}

impl MotionCurveUse {
    /// Preserve every surviving local key, including when keys are reordered.
    /// A new key already has an ID in the edited call. Other calls allocate one.
    fn follow(&mut self, curve: Arc<Curve>) {
        let old: BTreeSet<_> = self.keys().collect();
        let keys =
            std::iter::once(&curve.initial.id).chain(curve.segments.iter().map(|s| &s.end.id));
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
    fn update_curves(&mut self, changed: &BTreeMap<String, Arc<Curve>>) {
        if self
            .curves
            .iter()
            .any(|u| changed.contains_key(&u.call.function_id))
        {
            let mut uses = self.curves.uses.clone();
            for usage in &mut uses {
                if let Some(curve) = changed.get(&usage.call.function_id) {
                    usage.follow(curve.clone());
                }
            }
            self.curves = Arc::new(MotionCurves {
                uses,
                projection: OnceLock::new(),
            });
        }
    }
}

impl DocumentBuilder {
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
        let record: FunctionRecord<MotionClip> = FunctionRecord::Published {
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
        clips: impl IntoIterator<Item = MotionClip>,
    ) -> Result<(), Status> {
        let mut changed = BTreeMap::new();
        let mut replacements = BTreeMap::new();
        for mut clip in clips {
            motions::normalize_motion(&mut clip)?;
            let old = self.motion_source_for_edit(&clip.id)?;
            let next = clip.into_source(Some(old.clone()));
            for usage in next.curves.iter() {
                let Some(before) = old.curves.get(&usage.call.id) else {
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
            replacements.insert(next.id.clone(), next);
        }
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
                            m.curves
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
            .flat_map(|m| m.curves.iter())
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
                .flat_map(|m| m.curves.iter())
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
            .get_motion_track(track)
            .map(|(clip, _)| clip.id.clone())
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", track))?;
        let motion = self.motion_source_for_edit(&id)?;
        let index = motion
            .curves
            .iter()
            .position(|u| u.call.id == track)
            .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", track))?;
        Ok((motion, index))
    }

    /// Moving a track between composites moves the call, including its key aliases.
    /// Copy operations intentionally construct fresh private definitions.
    pub(super) fn moved_curves(
        &mut self,
        edit: &MotionEdit,
    ) -> Result<Option<(String, Vec<MotionCurveUse>)>, Status> {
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
                uses.push(source.curves.uses[i].clone());
            }
        }
        Ok((!uses.is_empty()).then(|| (destination.clone(), uses)))
    }

    pub(super) fn restore_moved_curves(
        &mut self,
        id: &str,
        moved: Vec<MotionCurveUse>,
    ) -> Result<(), Status> {
        let mut motion = (*self.motion_source_for_edit(id)?).clone();
        let mut uses = motion.curves.uses.clone();
        for usage in moved {
            let target = uses
                .iter_mut()
                .find(|u| u.call.id == usage.call.id)
                .ok_or_else(|| Status::error("MISSING_MOTION_TRACK", &usage.call.id))?;
            *target = usage;
        }
        motion.curves = Arc::new(MotionCurves {
            uses,
            projection: OnceLock::new(),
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
            let mut uses = motion.curves.uses.clone();
            let target = &mut uses[index];
            let local = target.project();
            if let Some(source_track) = source_track {
                let (source, i) = this.locate_curve(source_track)?;
                if this.motion(&source.id).unwrap().has_extensions() {
                    return Err(Status::error("OPAQUE_EDIT_REQUIRES_IMPORT", &source.id));
                }
                let from = &source.curves.uses[i];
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
                if !this
                    .content
                    .motions
                    .ordered()
                    .filter_map(FunctionRecord::source)
                    .flat_map(|m| m.curves.iter())
                    .any(|u| u.call.id != track && u.call.function_id == target.call.function_id)
                {
                    return Ok(());
                }
                // Materialize the local identity space without changing any selection.
                target.call.function_id = format!("curve/{}", uuid::Uuid::new_v4());
                target.definition = Arc::new(Curve {
                    sampling: zipzi_contract::function::CurveSampling::Standard,
                    signature: target.definition.signature,
                    input_id: target.definition.input_id.clone(),
                    output_id: target.definition.output_id.clone(),
                    initial: local.initial,
                    segments: local.segments,
                });
                target.key_aliases.clear();
            }
            this.content.model().motion_unlocked(track)?;
            let mut result = (*motion).clone();
            result.curves = Arc::new(MotionCurves {
                uses,
                projection: OnceLock::new(),
            });
            this.install_motion_source(result)
        })
    }
}
