//! User commands share the same execution path across shortcuts and controls.
//! Parameterized candidate operations remain in the Timeline editing module.
use crate::{CommandId, DocumentId, EditingContext, Editor, TimelinePasteTarget};
use anyhow::{Result, bail};

impl Editor {
    pub(super) fn timeline_command_enabled(&self, id: CommandId) -> bool {
        use CommandId::*;
        if self.call_key_selection().is_some() && self.scalar_key_context().is_some() {
            return !self.is_busy()
                && !self.exiting()
                && !self.document().unwrap().has_pending_edit()
                && !self.viewport_interaction_active()
                && match id {
                    TimelineDelete | TimelineCopy | TimelineSelectAll | TimelineNextKey
                    | TimelinePreviousKey => true,
                    TimelinePaste => self.mapping_on_clipboard(),
                    _ => false,
                };
        }
        if self.editing_context() != Some(EditingContext::Animation)
            || self.is_busy()
            || self.exiting()
        {
            return false;
        }
        let Some(projection) = self.timeline_projection() else {
            return false;
        };
        let Some(view) = self.timeline_view() else {
            return false;
        };
        let editable = self.motion_target_writable()
            && projection.editable
            && self.animation().is_some_and(|a| !a.playing);
        if let Some(selection) = self.call_key_selection() {
            match id {
                TimelineDelete => {
                    return editable
                        && self.timeline_edit().is_none()
                        && !selection.keys.is_empty();
                }
                TimelineCopy => return self.timeline_edit().is_none(),
                TimelinePaste => return editable && self.mapping_on_clipboard(),
                _ => {}
            }
        }
        match id {
            TimelineSelectAll => {
                self.timeline_edit().is_none() && !self.viewport_interaction_active()
            }
            TimelineCopy => {
                (!view.keys.is_empty() || !view.events.is_empty())
                    && view
                        .events
                        .iter()
                        .all(|id| projection.events.iter().any(|event| &event.id == id))
                    && view.keys.iter().all(|key| {
                        projection
                            .tracks
                            .get(&key.track_id)
                            .is_some_and(|track| track.curve().is_some())
                    })
            }
            TimelineDelete => {
                editable
                    && (!view.keys.is_empty() || !view.events.is_empty())
                    && view.keys.iter().all(|key| {
                        projection
                            .tracks
                            .get(&key.track_id)
                            .is_some_and(|track| track.editable)
                    })
            }
            TimelinePaste => editable && self.timeline_clipboard_available(),
            TimelinePreviousFrame
            | TimelineNextFrame
            | TimelinePreviousKey
            | TimelineNextKey
            | TimelineStart
            | TimelineEnd => self.animation_playable(),
            _ => false,
        }
    }

    pub(super) fn dispatch_timeline_command(
        &mut self,
        document: DocumentId,
        id: CommandId,
    ) -> Result<()> {
        use CommandId::*;
        if matches!(
            id,
            TimelineSelectAll | TimelineNextKey | TimelinePreviousKey
        ) && let Some(mut selection) = self.call_key_selection().cloned()
        {
            let model = self.document().unwrap().skeletal_document();
            let Some(zipzi_core::function::FunctionDef::Curve(curve)) = model
                .function_program()
                .and_then(|p| p.definition(&selection.source))
            else {
                bail!("Missing mapping curve");
            };
            let keys = std::iter::once(&curve.initial).chain(curve.segments.iter().map(|s| &s.end));
            if id == TimelineSelectAll {
                selection.keys = keys.map(|key| key.id.clone()).collect();
            } else {
                let time = self
                    .scalar_key_context()
                    .map(|(_, at)| at)
                    .unwrap_or_else(|| self.animation().unwrap().edit_time);
                let key = if id == TimelineNextKey {
                    keys.into_iter().find(|key| key.time > time)
                } else {
                    keys.rev().find(|key| key.time < time)
                };
                let Some(key) = key else { return Ok(()) };
                let next = key.time;
                selection.keys = vec![key.id.clone()];
                match self.edit_target() {
                    crate::EditTarget::Definition => {
                        let axis = self.definition_view().unwrap().axis.clone().unwrap();
                        self.set_function_input(document, &axis, next, false)?;
                    }
                    crate::EditTarget::Character => {
                        let parameter_id = self
                            .document()
                            .unwrap()
                            .parameter_timeline()
                            .unwrap()
                            .context
                            .axis
                            .id;
                        self.execute_for(
                            document,
                            crate::EditorCommand::SetPreviewParameter {
                                parameter_id,
                                value: next,
                            },
                        )?;
                    }
                    _ => {
                        self.seek_timeline(document, next)?;
                        self.update_timeline_view(document, |view| {
                            view.reveal_time(f64::from(next))
                        })?;
                    }
                }
            }
            self.set_call_key_selection(selection.binding, Some(selection));
            return Ok(());
        }
        match id {
            TimelineSelectAll => {
                // A collapsed Parameters header has no summary. Select by channel
                // in the unfiltered view, and by matching rows during a search
                // (which expands all matching tracks).
                let view = self.timeline_view().unwrap();
                let keys = if view.search.trim().is_empty() {
                    self.timeline_projection()
                        .unwrap()
                        .tracks
                        .values()
                        .filter(|track| track.channel.visible_in(view.mode))
                        .flat_map(|track| track.keys.iter().map(|key| key.reference.clone()))
                        .collect()
                } else {
                    self.timeline_rows()
                        .unwrap()
                        .iter()
                        .flat_map(|row| row.keys.iter().cloned())
                        .collect()
                };
                self.update_timeline_view(document, |view| {
                    view.keys = keys;
                    view.events.clear();
                })?;
                return self.inspect_timeline_selection(document);
            }
            TimelineDelete => {
                if let Some(selection) = self.call_key_selection().cloned() {
                    self.edit_function_keys(
                        document,
                        &selection.source,
                        &selection.keys,
                        crate::FunctionCurveEdit::Delete,
                    )?;
                    self.set_call_key_selection(selection.binding, None);
                    return Ok(());
                }
                return self.delete_timeline_selection(document);
            }
            TimelineCopy => return self.copy_timeline_selection(document).map(|_| ()),
            TimelinePaste => {
                if self.call_key_selection().is_some() {
                    return self.paste_timeline(document, None);
                }
                let selected = self.timeline_view().and_then(|view| {
                    (self.timeline_clipboard_can_retarget() && view.channels.len() == 1)
                        .then(|| view.channels.first().unwrap())
                });
                let paste = selected
                    .and_then(|id| self.timeline_rows()?.iter().find(|row| &row.id == id))
                    .and_then(|row| {
                        row.channel.clone().map(|channel| TimelinePasteTarget {
                            channel,
                            track_id: row.track_id.clone(),
                        })
                    });
                return self.paste_timeline(document, paste);
            }
            _ => {}
        }
        let projection = self.timeline_projection().unwrap();
        let time = f64::from(self.animation().unwrap().edit_time);
        let mode = self.timeline_view().unwrap().mode;
        let keys = || {
            projection
                .rows
                .iter()
                .filter_map(|row| row.track_id.as_ref())
                .map(|id| &projection.tracks[id])
                .filter(|track| track.channel.visible_in(mode))
                .flat_map(|track| &track.keys)
        };
        let destination = match id {
            TimelinePreviousKey => keys()
                .filter(|key| key.time < time)
                .max_by(|a, b| a.time.total_cmp(&b.time)),
            TimelineNextKey => keys()
                .filter(|key| key.time > time)
                .min_by(|a, b| a.time.total_cmp(&b.time)),
            _ => None,
        };
        let next = match id {
            TimelineStart => 0.,
            TimelineEnd => projection.duration,
            TimelinePreviousFrame => f64::from(time as f32 - 1. / projection.fps),
            TimelineNextFrame => f64::from(time as f32 + 1. / projection.fps),
            TimelinePreviousKey => destination.map_or(0., |key| key.time),
            TimelineNextKey => destination.map_or(projection.duration, |key| key.time),
            _ => bail!("Not a Timeline command"),
        }
        .clamp(0., projection.display_end);
        self.seek_timeline(document, next as f32)?;
        if let Some(key) = destination {
            self.reveal_timeline_keys(document, &[key.reference.clone()])
        } else {
            self.update_timeline_view(document, |view| view.reveal_time(next))
        }
    }
}
