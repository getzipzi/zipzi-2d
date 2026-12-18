use super::*;
use anyhow::{Result, ensure};
use zipzi_contract::kernel_commands::{MotionCurveEdit, MotionPasteKey};
use zipzi_core::document::{MotionClip, MotionEdit, MotionEvent, MotionKey, MotionSegment};
use zipzi_core::function::PropertyKey as StateProperty;

#[derive(Debug, Clone)]
pub struct TimelinePasteTarget {
    pub channel: TimelineChannelId,
    pub track_id: Option<String>,
}

#[derive(Clone)]
struct CopiedKey {
    key: MotionKey,
    incoming: Option<MotionSegment>,
}
#[derive(Clone)]
struct CopiedTrack {
    id: String,
    channel: TimelineChannelId,
    keys: Vec<CopiedKey>,
}
#[derive(Clone)]
pub(crate) struct TimelineClipboard {
    document: crate::DocumentId,
    clip_id: String,
    anchor: f64,
    tracks: Vec<CopiedTrack>,
    sequences: Vec<(String, String, zipzi_core::skeleton::SequenceKey)>,
    mapping: Option<(String, zipzi_core::function::CurveSignature, Vec<CopiedKey>)>,
    events: Vec<MotionEvent>,
}

struct TimelinePaste {
    commands: Vec<MotionCurveEdit>,
    keys: Vec<TimelineKeyRef>,
    events: Vec<MotionEvent>,
}

impl TimelineClipboard {
    fn capture(
        document: crate::DocumentId,
        clip: &MotionClip,
        selection: &BTreeSet<TimelineKeyRef>,
        selected_events: &BTreeSet<String>,
    ) -> Result<Self> {
        ensure!(
            !selection.is_empty() || !selected_events.is_empty(),
            "Select keys or events to copy"
        );
        let mut tracks = Vec::new();
        let mut found = 0;
        let mut anchor = f64::INFINITY;
        for track in &clip.tracks {
            let mut keys = Vec::new();
            let mut previous = None;
            for (index, key) in track.keys().enumerate() {
                let reference = TimelineKeyRef {
                    clip_id: clip.id.clone(),
                    track_id: track.id.clone(),
                    key_id: key.id.clone(),
                };
                if selection.contains(&reference) {
                    found += 1;
                    anchor = anchor.min(f64::from(key.time));
                    keys.push(CopiedKey {
                        key: key.clone(),
                        incoming: (previous == index.checked_sub(1) && index > 0)
                            .then(|| track.segments[index - 1].clone()),
                    });
                    previous = Some(index);
                }
            }
            if !keys.is_empty() {
                let channel = TimelineChannelId::from_target(&track.target);
                ensure!(
                    !matches!(&channel, TimelineChannelId::Unresolved { .. })
                        && !matches!(&channel, TimelineChannelId::Model(id) if !zipzi_core::document::supported_model_motion_channel(id)),
                    "Cannot copy read-only track {}",
                    track.id
                );
                tracks.push(CopiedTrack {
                    id: track.id.clone(),
                    channel,
                    keys,
                });
            }
        }
        let mut sequences = Vec::new();
        if let Some(motion) = &clip.skeletal {
            for (mesh, track) in &motion.channels.sequences {
                for key in &track.keys {
                    let reference = TimelineKeyRef {
                        clip_id: clip.id.clone(),
                        track_id: track.id.clone(),
                        key_id: key.id.clone(),
                    };
                    if selection.contains(&reference) {
                        anchor = anchor.min(f64::from(key.time));
                        sequences.push((mesh.clone(), track.id.clone(), key.clone()));
                        found += 1;
                    }
                }
            }
        }
        ensure!(found == selection.len(), "Selection contains missing keys");
        let events: Vec<_> = clip
            .events
            .iter()
            .filter(|event| selected_events.contains(&event.id))
            .cloned()
            .collect();
        ensure!(
            events.len() == selected_events.len(),
            "Selection contains missing events"
        );
        for event in &events {
            anchor = anchor.min(f64::from(event.time));
        }
        Ok(Self {
            events,
            document,
            clip_id: clip.id.clone(),
            mapping: None,
            anchor,
            tracks,
            sequences,
        })
    }

    fn paste(
        &self,
        document_id: crate::DocumentId,
        projection: &TimelineProjection,
        time: f64,
        snap: bool,
        target: Option<&TimelinePasteTarget>,
    ) -> Result<TimelinePaste> {
        ensure!(
            document_id == self.document && projection.clip_id == self.clip_id,
            "Cross-document and cross-clip paste are unavailable"
        );
        ensure!(
            target.is_none() || self.tracks.len() == 1 && self.sequences.is_empty(),
            "Multiple copied tracks paste to their original targets"
        );
        let mut edits = Vec::new();
        let anchor = f64::from(timeline_time(time, projection.fps, snap)?);
        let mut selected = Vec::new();
        for (mesh, track, original) in &self.sequences {
            let mut key = original.clone();
            key.time = (f64::from(key.time) + anchor - self.anchor) as f32;
            ensure!(
                !projection
                    .tracks
                    .get(track)
                    .is_some_and(|t| t.keys.iter().any(|k| k.time as f32 == key.time)),
                "Sequence key collision"
            );
            key.id = uuid::Uuid::new_v4().to_string();
            selected.push(TimelineKeyRef {
                clip_id: self.clip_id.clone(),
                track_id: track.clone(),
                key_id: key.id.clone(),
            });
            edits.push(MotionCurveEdit::WriteSequenceKey {
                mesh: mesh.clone(),
                track_id: Some(track.clone()),
                key,
            });
        }
        for copied in &self.tracks {
            let channel_id = target.map_or(&copied.channel, |target| &target.channel);
            let channel = projection
                .channel(channel_id)
                .ok_or_else(|| anyhow::anyhow!("Paste target no longer exists"))?;
            ensure!(channel.editable, "Paste target is read-only");
            let scalar_target = channel_id
                .target()
                .ok_or_else(|| anyhow::anyhow!("Channel has no scalar target"))?;
            ensure!(
                std::mem::discriminant(channel_id) == std::mem::discriminant(&copied.channel),
                "Incompatible paste target type"
            );
            let requested = target.and_then(|target| target.track_id.as_deref());
            let target_id = if let Some(id) = requested {
                ensure!(
                    channel.tracks.iter().any(|track| track == id),
                    "Target track belongs to another channel"
                );
                id.to_owned()
            } else if target.is_none() && channel.tracks.contains(&copied.id) {
                copied.id.clone()
            } else if target.is_some() && channel.tracks.len() == 1 {
                channel.tracks[0].clone()
            } else {
                ensure!(
                    channel.tracks.is_empty()
                        && matches!(
                            channel_id,
                            TimelineChannelId::Property(StateProperty::Parameter { .. })
                        ),
                    "Choose an existing concrete target track"
                );
                uuid::Uuid::new_v4().to_string()
            };
            let mut keys = Vec::with_capacity(copied.keys.len());
            for captured in &copied.keys {
                let id = uuid::Uuid::new_v4().to_string();
                selected.push(TimelineKeyRef {
                    clip_id: self.clip_id.clone(),
                    track_id: target_id.clone(),
                    key_id: id.clone(),
                });
                keys.push(MotionPasteKey {
                    id,
                    point: captured.key.point(),
                    incoming: captured.incoming.clone(),
                });
            }
            edits.push(MotionCurveEdit::PasteKeys {
                track: target_id,
                target: scalar_target,
                time_offset: anchor - self.anchor,
                keys,
            });
        }
        let mut events = self.events.clone();
        for event in &mut events {
            event.id = uuid::Uuid::new_v4().to_string();
            event.time = (f64::from(event.time) + (anchor - self.anchor)) as f32;
            ensure!(
                event.time.is_finite()
                    && event.time >= 0.
                    && f64::from(event.time) <= projection.duration,
                "Event {} would be outside the clip",
                event.value
            );
        }
        Ok(TimelinePaste {
            commands: edits,
            keys: selected,
            events,
        })
    }
}

impl crate::Editor {
    pub(crate) fn timeline_clipboard_available(&self) -> bool {
        self.active_session().is_some_and(|session| {
            session
                .animation
                .timeline
                .clipboard
                .as_ref()
                .is_some_and(|clipboard| {
                    Some(clipboard.document) == self.active_id()
                        && session
                            .animation
                            .timeline
                            .current()
                            .is_some_and(|state| state.projection.clip_id == clipboard.clip_id)
                })
        })
    }

    /// Only a single copied track may be redirected to the selected channel.
    pub fn timeline_clipboard_can_retarget(&self) -> bool {
        self.active_session()
            .and_then(|session| session.animation.timeline.clipboard.as_ref())
            .is_some_and(|clipboard| clipboard.tracks.len() == 1 && clipboard.sequences.is_empty())
    }

    pub(crate) fn scalar_key_context(&self) -> Option<(String, f32)> {
        match self.edit_target() {
            crate::EditTarget::Definition => {
                let view = self.definition_view()?;
                Some((
                    view.definition.clone(),
                    *view.values.get(view.axis.as_ref()?)?,
                ))
            }
            crate::EditTarget::Character => Some((
                zipzi_core::function::CHARACTER_INSTANCE.into(),
                self.character_input_cursor()?,
            )),
            _ => None,
        }
    }

    pub(crate) fn mapping_on_clipboard(&self) -> bool {
        let Some(clipboard) = self
            .active_session()
            .and_then(|s| s.animation.timeline.clipboard.as_ref())
        else {
            return false;
        };
        clipboard.mapping.is_some()
            && self.active_id() == Some(clipboard.document)
            && self.scalar_key_context().map_or_else(
                || self.timeline_clipboard_available(),
                |(owner, _)| owner == clipboard.clip_id,
            )
    }

    fn copy_call_keys(&mut self, selection: CallKeySelection) -> Result<usize> {
        let model = self.document().unwrap().skeletal_document();
        let Some(zipzi_core::function::FunctionDef::Curve(curve)) = model
            .function_program()
            .and_then(|p| p.definition(&selection.source))
        else {
            anyhow::bail!("Missing source")
        };
        let ids: HashSet<_> = selection.keys.iter().collect();
        let mut keys = Vec::new();
        let mut contiguous = false;
        for (i, key) in std::iter::once(&curve.initial)
            .chain(curve.segments.iter().map(|s| &s.end))
            .enumerate()
        {
            if ids.contains(&key.id) {
                keys.push(CopiedKey {
                    key: key.clone(),
                    incoming: contiguous.then(|| curve.segments[i - 1].clone()),
                });
                contiguous = true;
            } else {
                contiguous = false;
            }
        }
        let count = keys.len();
        ensure!(count > 0 && count == ids.len(), "Mapping selection changed");
        let clip_id = self
            .scalar_key_context()
            .map(|(id, _)| id)
            .unwrap_or_else(|| self.timeline_projection().unwrap().clip_id.clone());
        let signature = curve
            .signature
            .ok_or_else(|| anyhow::anyhow!("Choose a local curve"))?;
        self.active_session_mut()
            .unwrap()
            .animation
            .timeline
            .clipboard = Some(TimelineClipboard {
            document: selection.binding.document,
            clip_id,
            anchor: f64::from(keys[0].key.time),
            mapping: Some((selection.source, signature, keys)),
            tracks: vec![],
            sequences: vec![],
            events: vec![],
        });
        Ok(count)
    }

    pub fn copy_timeline_selection(&mut self, document: crate::DocumentId) -> Result<usize> {
        if let Some(selection) = self.call_key_selection().cloned() {
            self.ensure_authoring_session(document, "Function")?;
            return self.copy_call_keys(selection);
        }
        self.ensure_animation_target(document)?;
        self.cancel_timeline_edit();
        let session = self.active_session_mut().unwrap();
        let state = session
            .animation
            .timeline
            .current()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let clip = session
            .document
            .motion_definition(&state.projection.clip_id)
            .unwrap();
        for key in &state.view.keys {
            ensure!(
                state
                    .projection
                    .tracks
                    .get(&key.track_id)
                    .is_some_and(|track| track.copyable()),
                "Cannot copy track {}",
                key.track_id
            );
        }
        let clipboard =
            TimelineClipboard::capture(document, &clip, &state.view.keys, &state.view.events)?;
        let count = clipboard.events.len()
            + clipboard.sequences.len()
            + clipboard
                .tracks
                .iter()
                .map(|track| track.keys.len())
                .sum::<usize>();
        session.animation.timeline.clipboard = Some(clipboard);
        Ok(count)
    }
    pub fn paste_timeline(
        &mut self,
        document: crate::DocumentId,
        target: Option<TimelinePasteTarget>,
    ) -> Result<()> {
        let context = self.scalar_key_context();
        if context.is_some() {
            self.ensure_authoring_session(document, "Function")?;
            ensure!(self.call_key_selection().is_some(), "Choose a curve");
        } else {
            self.ensure_animation_target(document)?;
            self.cancel_timeline_edit();
        }
        let session = self.active_session().unwrap();
        let clipboard = session
            .animation
            .timeline
            .clipboard
            .clone()
            .ok_or_else(|| anyhow::anyhow!("Timeline clipboard is empty"))?;
        if let Some((original, signature, keys)) = clipboard.mapping {
            let selection = self.call_key_selection();
            let (owner, coordinate) = match context {
                Some(v) => v,
                None => (
                    self.timeline_projection()
                        .ok_or_else(|| anyhow::anyhow!("Select a motion"))?
                        .clip_id
                        .clone(),
                    session.animation.playback.edit_time,
                ),
            };
            ensure!(
                document == clipboard.document && owner == clipboard.clip_id && target.is_none(),
                "Choose a mapping in the same function"
            );
            let source = selection.map(|s| s.source.clone()).unwrap_or(original);
            let offset = f64::from(coordinate) - clipboard.anchor;
            let binding = self.call_key_selection().map(|s| s.binding);
            let mut pasted = Vec::new();
            self.modify_function_curve(document, &source, |program| {
                use zipzi_core::{document::MotionCurve, function::FunctionDef};
                let Some(FunctionDef::Curve(curve)) = program.definition(&source) else {
                    anyhow::bail!("Missing mapping")
                };
                ensure!(
                    curve.signature == Some(signature),
                    "The destination curve has a different domain or output unit"
                );
                ensure!(program.caller_count(&source) == 1, "Select a local mapping");
                let mut next = curve.clone();
                let mut all: Vec<_> = std::iter::once(&curve.initial)
                    .chain(curve.segments.iter().map(|s| &s.end))
                    .cloned()
                    .collect();
                let mut incoming = std::collections::BTreeMap::new();
                let shifted = |v: f32| (f64::from(v) + offset) as f32;
                let mut previous: Option<MotionKey> = None;
                for copied in keys {
                    let key = MotionKey {
                        id: uuid::Uuid::new_v4().to_string(),
                        time: shifted(copied.key.time),
                        value: copied.key.value,
                    };
                    ensure!(
                        signature.domain.contains(key.time),
                        "Paste outside mapping domain"
                    );
                    if let (Some(start), Some(mut segment)) = (&previous, copied.incoming) {
                        if let MotionCurve::Bezier {
                            control1,
                            control2,
                            preset,
                        } = &mut segment.curve
                        {
                            if let Some(preset) = preset {
                                [*control1, *control2] = preset
                                    .mapped_controls(start.point(), key.point())
                                    .ok_or_else(|| anyhow::anyhow!("Invalid preset"))?;
                            } else {
                                control1.time = shifted(control1.time);
                                control2.time = shifted(control2.time);
                            }
                        }
                        segment.end = key.clone();
                        incoming.insert((start.id.clone(), key.id.clone()), segment);
                    }
                    pasted.push(key.id.clone());
                    all.push(key.clone());
                    previous = Some(key);
                }
                all.sort_by(|a, b| a.time.total_cmp(&b.time));
                zipzi_core::document::rebuild_curve_connections(
                    &mut next.initial,
                    &mut next.segments,
                    all,
                    &incoming,
                )?;
                Ok(next)
            })?;
            if let Some(binding) = binding {
                self.set_call_key_selection(
                    binding,
                    Some(CallKeySelection {
                        binding,
                        source,
                        keys: pasted,
                    }),
                );
            }
            return Ok(());
        }
        ensure!(context.is_none(), "Choose a compatible curve");
        let state = session
            .animation
            .timeline
            .current()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        let TimelinePaste {
            commands,
            keys,
            events,
        } = clipboard.paste(
            document,
            &state.projection,
            f64::from(session.animation.playback.edit_time),
            false,
            target.as_ref(),
        )?;
        let event_ids: BTreeSet<_> = events.iter().map(|event| event.id.clone()).collect();
        let gesture = self.begin_timeline_edit(document, "Paste motion keys and events")?;
        let edit = self
            .active_session_mut()
            .unwrap()
            .animation
            .timeline
            .edit
            .as_mut()
            .unwrap();
        let clip = &clipboard.clip_id;
        let result = edit.draft.preview(|c| {
            if !commands.is_empty() {
                c.edit_motion_curves(clip, commands)?;
            }
            for event in events {
                c.edit_motion(MotionEdit::SetEvent {
                    clip: clip.clone(),
                    event,
                })?;
            }
            Ok(())
        });
        if let Err(error) = result {
            self.cancel_timeline_edit();
            return Err(error.into());
        }
        edit.candidate = edit
            .draft
            .read_snapshot()?
            .snapshot
            .document()
            .motion(clip)
            .unwrap()
            .clone();
        self.finish_timeline_edit(document, gesture)?;
        self.reveal_timeline_keys(document, &keys)?;
        if !event_ids.is_empty() {
            self.update_timeline_view(document, |view| view.events = event_ids)?;
        }
        Ok(())
    }
    pub fn reveal_timeline_keys(
        &mut self,
        document: crate::DocumentId,
        keys: &[TimelineKeyRef],
    ) -> Result<()> {
        self.ensure_animation_target(document)?;
        let state = self
            .active_session_mut()
            .unwrap()
            .animation
            .timeline
            .current_mut()
            .ok_or_else(|| anyhow::anyhow!("Select a motion"))?;
        ensure!(
            keys.iter().all(|key| state.projection.key(key).is_some()),
            "Keys no longer exist"
        );
        state.reveal(keys);
        self.active_session_mut()
            .unwrap()
            .animation
            .playback
            .selection
            .inspected = None;
        Ok(())
    }
}
