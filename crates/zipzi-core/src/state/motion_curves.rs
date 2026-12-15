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

    fn from_track(mut track: MotionTrack, previous: Option<&Self>) -> Self {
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
        let target = match track.target {
            MotionTrackTarget::Parameter { parameter_id } => Target::Control {
                instance_id: crate::function::CHARACTER_INSTANCE.into(),
                input_id: parameter_id,
            },
            channel => Target::Motion { channel },
        };
        let call = previous.map(|p| p.call.clone()).unwrap_or_else(|| Call {
            id: track.id.clone(),
            function_id: format!("curve/{}", track.id),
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
        let target = match &self.application.target {
            Target::Control { input_id, .. } => MotionTrackTarget::Parameter {
                parameter_id: input_id.clone(),
            },
            Target::Motion { channel } => channel.clone(),
            _ => unreachable!("validated continuous channel"),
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
                MotionCurveUse::from_track(track, old)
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

    /// Resolve shared edits before preview and validation. All other uses are
    /// ordinary tracked writes, so their locks, duration checks and Undo apply.
    pub(super) fn replace_linked_motion(&mut self, clip: MotionClip) -> Result<(), Status> {
        let old = self.motion_source_for_edit(&clip.id)?;
        let mut next = clip.into_source(Some(old.clone()));
        let mut changed = BTreeMap::new();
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
        if !changed.is_empty() {
            next.update_curves(&changed);
            let affected: Vec<_> = self
                .motion_order()
                .iter()
                .filter(|id| **id != next.id)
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
                let mut source = (*self.motion_source_for_edit(&id)?).clone();
                source.update_curves(&changed);
                self.install_motion_source(source)?;
            }
        }
        self.install_motion_source(next)
    }
}
