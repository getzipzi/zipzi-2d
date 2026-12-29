//! Write targets for atomic parameter batches and Motion gestures.
use crate::{
    DocumentId, EditingContext, Editor, EditorCommand, TimelineCandidateIdentity,
    TimelineChannelId, TimelineCommand,
};
use anyhow::{Context, Result, ensure};
use zipzi_core::function::PropertyKey;

/// Complete, ordered parameter values for an editor write.
pub struct ParameterBatch(Vec<(String, f32)>);

impl ParameterBatch {
    pub fn entries(&self) -> &[(String, f32)] {
        &self.0
    }

    pub fn exact(values: Vec<(String, f32)>) -> Option<Self> {
        if let [(a, _), (b, _)] = values.as_slice() {
            if a == b {
                return None;
            }
        } else if values.len() > 2 {
            let mut seen = std::collections::HashSet::new();
            if values.iter().any(|(id, _)| !seen.insert(id)) {
                return None;
            }
        }
        Self::from_unique_targets(values)
    }

    // Binding sets validate target uniqueness once, before the first sample.
    pub(crate) fn from_unique_targets(values: Vec<(String, f32)>) -> Option<Self> {
        (!values.is_empty() && values.iter().all(|(id, v)| !id.is_empty() && v.is_finite()))
            .then_some(Self(values))
    }

    pub fn into_values(self) -> Vec<(String, f32)> {
        self.0
    }

    pub fn preview(&self, editor: &mut Editor, document: DocumentId) -> Result<()> {
        editor.preview_panel_input(|editor| {
            editor.execute_for(
                document,
                EditorCommand::SetPreviewParameters {
                    values: self.0.clone(),
                },
            )
        })?;
        editor.stream_setup_inputs(self.entries());
        Ok(())
    }

    /// A one-shot edit publishes the complete selection without an intermediate pose.
    pub fn commit_motion(&self, editor: &mut Editor, document: DocumentId) -> Result<()> {
        ensure_motion_editable(editor, document)?;
        let projection = editor.timeline_projection().context("Select a motion")?;
        let model = editor.document().unwrap().model();
        let motion = model
            .motion_source(&projection.clip_id)
            .context("Missing motion")?;
        let mut curves = std::collections::HashMap::new();
        let mut writes = Vec::with_capacity(self.0.len());
        let mut changed = false;
        for (id, value) in self.entries() {
            let key = channel(id);
            let command = editor.motion_field_command(&key, Some(*value))?;
            changed |= editor
                .motion_field_value(&key)
                .context("Missing parameter value")?
                != *value;
            // Validate every target, even when two tracks call the same curve.
            if let TimelineCommand::WriteValue {
                track_id: Some(track),
                ..
            } = &command
            {
                let curve = motion.tracks.get(track).context("Missing motion curve")?;
                if let Some(previous) = curves.insert(&curve.call.function_id, *value) {
                    ensure!(
                        previous == *value,
                        "Conflicting values for a shared motion curve"
                    );
                    let channel = projection.channel(&key).context("Missing channel")?;
                    ensure!(
                        channel
                            .input_range()
                            .is_none_or(|(min, max)| (min..=max).contains(value)),
                        "Value outside channel range"
                    );
                    continue;
                }
            }
            writes.push(command);
        }
        if changed {
            if let [(id, _)] = self.entries() {
                editor.inspect_animation_resource(document, channel(id).object().unwrap())?;
            }
            editor.execute_timeline(document, TimelineCommand::WriteSelection(writes))?;
        }
        Ok(())
    }
}

fn ensure_motion_editable(editor: &mut Editor, document: DocumentId) -> Result<()> {
    editor.sync_runtime()?;
    editor.ensure_animation_target(document)?;
    ensure!(
        editor.motion_head_editable() && editor.timeline_edit().is_none(),
        "Pause in Motion and finish the current edit"
    );
    Ok(())
}

fn channel(id: &str) -> TimelineChannelId {
    TimelineChannelId::Property(PropertyKey::Parameter {
        parameter: id.into(),
    })
}

/// Frozen targets shared by parameter tracks, pads and numeric fields.
pub struct ControllerGesture {
    document: DocumentId,
    original: ParameterBatch,
    last: Vec<f32>,
    target: Target,
}

enum Target {
    Preview(crate::ParameterPreviewInput),
    Motion {
        selection: u64,
        write: TimelineCommand,
        candidate: TimelineCandidateIdentity,
    },
}

impl ControllerGesture {
    /// Capture targets in binding order. Either row can host a two-axis pad.
    pub fn begin(
        editor: &mut Editor,
        document: DocumentId,
        ids: &[&str],
        focused: usize,
    ) -> Result<Self> {
        ensure!(
            editor.active_id() == Some(document),
            "Parameter document changed"
        );
        let id = *ids.get(focused).context("Missing focused parameter")?;
        if editor.editing_context() == Some(EditingContext::Animation) {
            ensure!(ids.len() == 1, "A motion gesture edits one parameter");
            return Self::motion(editor, document, id);
        }

        editor.execute_for(document, EditorCommand::FocusParameter(id.to_owned()))?;
        let input = editor
            .parameter_preview_input()
            .context("Preview unavailable")?;
        let doc = editor.document().context("Missing document")?;
        let model = doc.model();
        let original = ids
            .iter()
            .map(|id| {
                let parameter = model.parameter(id).context("Missing parameter")?;
                Ok((id.to_string(), doc.parameter_edit_input(parameter)))
            })
            .collect::<Result<Vec<_>>>()?;
        let original = ParameterBatch::exact(original).context("Invalid preview targets")?;
        Ok(Self {
            document,
            last: original.entries().iter().map(|p| p.1).collect(),
            original,
            target: Target::Preview(input),
        })
    }

    fn motion(editor: &mut Editor, document: DocumentId, id: &str) -> Result<Self> {
        ensure_motion_editable(editor, document)?;
        let key = channel(id);
        let value = editor
            .motion_field_value(&key)
            .context("Missing parameter value")?;
        let write = editor.motion_field_command(&key, Some(value))?;
        editor.inspect_animation_resource(document, key.object().unwrap())?;
        let candidate = editor.begin_timeline_edit(document, "Edit motion parameters")?;
        Ok(Self {
            document,
            original: ParameterBatch(vec![(id.to_string(), value)]),
            last: vec![value],
            target: Target::Motion {
                selection: editor.timeline_view().unwrap().selection_revision(),
                write,
                candidate,
            },
        })
    }

    pub fn original(&self) -> &ParameterBatch {
        &self.original
    }

    pub fn is_motion(&self) -> bool {
        matches!(self.target, Target::Motion { .. })
    }

    pub fn valid(&self, editor: &Editor) -> bool {
        editor.active_id() == Some(self.document)
            && match &self.target {
                Target::Preview(input) => input.valid(editor),
                Target::Motion {
                    selection,
                    candidate,
                    ..
                } => {
                    editor.motion_head_editable()
                        && editor.timeline_edit().is_some_and(|edit| {
                            edit.identity == *candidate
                                && edit.base_version == editor.document().unwrap().session.version()
                                && editor
                                    .animation()
                                    .is_some_and(|a| f64::from(a.edit_time) == edit.local_time)
                                && editor
                                    .timeline_projection()
                                    .is_some_and(|p| p.clip_id == edit.candidate.id)
                        })
                        && editor
                            .timeline_view()
                            .is_some_and(|v| v.selection_revision() == *selection)
                }
            }
    }

    pub fn update(&mut self, editor: &mut Editor, batch: &ParameterBatch) -> Result<bool> {
        ensure!(
            self.valid(editor)
                && batch.entries().iter().map(|p| &p.0).eq(self
                    .original
                    .entries()
                    .iter()
                    .map(|p| &p.0)),
            "Parameter edit changed"
        );
        if batch
            .entries()
            .iter()
            .map(|p| p.1)
            .eq(self.last.iter().copied())
        {
            return Ok(false);
        }
        match &mut self.target {
            Target::Preview(input) => {
                editor.preview_panel_input(|editor| {
                    ensure!(
                        editor.apply_parameter_preview_input(input, batch.entries().to_vec())?,
                        "Preview changed"
                    );
                    Ok(())
                })?;
                editor.stream_setup_inputs(batch.entries());
            }
            Target::Motion {
                selection,
                write,
                candidate,
            } => {
                *candidate = if batch.entries() == self.original.entries() {
                    editor.restore_timeline_baseline(self.document, *candidate)?
                } else {
                    let TimelineCommand::WriteValue { value, .. } = write else {
                        anyhow::bail!("Expected parameter write")
                    };
                    *value = batch.entries()[0].1;
                    editor.update_timeline_edit(self.document, *candidate, write.clone())?
                };
                *selection = editor.timeline_view().unwrap().selection_revision();
            }
        }
        for (v, p) in self.last.iter_mut().zip(batch.entries()) {
            *v = p.1;
        }
        Ok(true)
    }

    pub fn end(self, editor: &mut Editor, commit: bool) -> Result<()> {
        if let Target::Motion { candidate, .. } = self.target {
            if commit && self.valid(editor) && self.original.entries()[0].1 != self.last[0] {
                let result = editor.finish_timeline_edit(self.document, candidate);
                if result.is_err() {
                    editor.cancel_timeline_edit_for(self.document, candidate);
                }
                return result;
            }
            editor.cancel_timeline_edit_for(self.document, candidate);
        }
        Ok(())
    }
}
