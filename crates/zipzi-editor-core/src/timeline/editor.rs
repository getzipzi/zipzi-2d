//! The horizontal input, its camera and the channel sources for one editor.
//! Only a registered motion supplies playback and the cached clip tracks.
use super::*;
use crate::{DocumentId, Editor};
use anyhow::{Result, ensure};
use zipzi_core::function::{CHARACTER_INSTANCE, Domain};

pub enum FunctionChannels {
    Motion(Arc<TimelineProjection>),
    Character(Arc<ParameterTimeline>),
    Definition(DefinitionView),
    Expression(String),
}

pub struct FunctionProjection {
    pub channels: FunctionChannels,
    pub axis: Option<FunctionView>,
    pub cursor: f32,
    pub view: TimelineViewState,
}

impl FunctionView {
    pub fn bounds(&self) -> (f64, f64) {
        let (lo, hi) = match self.axis.domain {
            Domain::Control(d) | Domain::Degrees(d) => (d.minimum, d.maximum),
            Domain::Weight => (0., 1.),
            Domain::Value { .. } => unreachable!("only coordinate inputs have a ruler"),
            Domain::Seconds { duration, .. } => (0., duration),
        };
        (lo.into(), hi.into())
    }

    /// Numeric axes are bounded at both ends. Motion timelines may scroll
    /// past the end to allow extending the clip.
    pub fn visible_range(&self, left: f64, span: f64) -> (f64, f64) {
        let (min, max) = self.bounds();
        if max <= min {
            return (min, min + 1.);
        }
        if span >= max - min {
            return (min, max);
        }
        let start = left.clamp(min, (max - span).max(min));
        (start, (start + span).min(max))
    }

    pub fn drag_coordinate(&self, x: f64, snap: bool) -> f32 {
        let (lo, hi) = self.bounds();
        let x = match self.axis.domain {
            Domain::Control(d) | Domain::Degrees(d) => {
                let scale = 10f64.powi(d.decimal_places);
                (x * scale).round() / scale
            }
            Domain::Seconds { fps, .. } if snap => (x * f64::from(fps)).round() / f64::from(fps),
            _ => x,
        };
        x.clamp(lo, hi) as f32
    }

    fn initial_view(&self) -> TimelineViewState {
        let (lo, hi) = self.bounds();
        TimelineViewState {
            mode: if self.definition == CHARACTER_INSTANCE {
                TimelineDisplayMode::Overview
            } else {
                TimelineDisplayMode::Curves
            },
            snap: false,
            time_range: (lo, if hi > lo { hi } else { lo + 1. }),
            ..Default::default()
        }
    }
}

impl Editor {
    pub fn function_projection(&self) -> Option<FunctionProjection> {
        let (channels, axis, cursor) = match self.edit_target() {
            EditTarget::Expression => (
                FunctionChannels::Expression(self.expression_target()?.to_owned()),
                None,
                0.,
            ),
            EditTarget::Character => {
                let p = self.document()?.parameter_timeline()?;
                let cursor = p.cursor;
                let axis = p.context.clone();
                (FunctionChannels::Character(Arc::new(p)), Some(axis), cursor)
            }
            EditTarget::Definition => {
                let d = self.definition_view()?;
                let (axis, cursor) = d.axis_view().map_or((None, 0.), |(v, x)| (Some(v), x));
                (FunctionChannels::Definition(d.clone()), axis, cursor)
            }
            EditTarget::Motion | EditTarget::Result => {
                let p = self.timeline_projection()?;
                let a = self.animation()?;
                let view = self.timeline_view()?;
                let cursor = if a.playing && !view.loop_range().is_some_and(|r| r.enabled) {
                    a.presented
                        .as_ref()
                        .and_then(|frame| {
                            frame
                                .motion_positions
                                .iter()
                                .find(|pos| pos.motion_id == p.clip_id)
                        })
                        .map_or(a.edit_time, |p| p.local_time)
                } else {
                    a.edit_time
                };
                return Some(FunctionProjection {
                    axis: Some(p.context.clone()),
                    cursor,
                    channels: FunctionChannels::Motion(p),
                    view: view.clone(),
                });
            }
            _ => return None,
        };
        let view = self
            .function_view_state()
            .cloned()
            .or_else(|| axis.as_ref().map(FunctionView::initial_view))
            .unwrap_or_default();
        Some(FunctionProjection {
            channels,
            axis,
            cursor,
            view,
        })
    }

    fn input_view_key(&self) -> Option<(String, String)> {
        match self.edit_target() {
            EditTarget::Expression => Some((
                format!("expression/{}", self.expression_target()?),
                String::new(),
            )),
            EditTarget::Character => Some((
                CHARACTER_INSTANCE.into(),
                self.document()?
                    .parameter_timeline
                    .as_ref()?
                    .parameter
                    .clone(),
            )),
            EditTarget::Definition => {
                let d = self.definition_view()?;
                Some((d.definition.clone(), d.axis.clone().unwrap_or_default()))
            }
            _ => None,
        }
    }

    pub fn function_view_state(&self) -> Option<&TimelineViewState> {
        if let Some(id) = self.input_view_key() {
            return self.active_session()?.animation.timeline.inputs.get(&id);
        }
        self.timeline_view()
    }

    pub(super) fn function_view_mut(&mut self) -> Option<&mut TimelineViewState> {
        if let Some(id) = self.input_view_key() {
            if !self
                .active_session()?
                .animation
                .timeline
                .inputs
                .contains_key(&id)
            {
                let view = self.function_projection()?.view;
                self.active_session_mut()?
                    .animation
                    .timeline
                    .inputs
                    .insert(id.clone(), view);
            }
            return self
                .active_session_mut()?
                .animation
                .timeline
                .inputs
                .get_mut(&id);
        }
        Some(
            &mut self
                .active_session_mut()?
                .animation
                .timeline
                .current_mut()?
                .view,
        )
    }

    pub fn update_function_view(
        &mut self,
        doc: DocumentId,
        change: impl FnOnce(&mut TimelineViewState),
    ) -> Result<()> {
        ensure!(self.active_id() == Some(doc), "Document changed");
        if self.input_view_key().is_none() {
            return self.update_timeline_view(doc, change);
        }
        let state = self
            .function_view_mut()
            .ok_or_else(|| anyhow::anyhow!("Missing function"))?;
        let mut next = state.clone();
        change(&mut next);
        ensure!(
            next.time_range.0.is_finite()
                && next.time_range.1.is_finite()
                && next.time_range.0 < next.time_range.1
                && next.scroll.is_finite()
                && next.scroll >= 0.,
            "Invalid function view"
        );
        if state.search != next.search {
            next.scroll = 0.;
            next.function_keys = None;
        }
        if state.collapsed != next.collapsed {
            next.function_keys = None;
        }
        *state = next;
        Ok(())
    }

    pub(crate) fn reveal_function_key(&mut self, doc: DocumentId, time: f64) -> Result<()> {
        if self.edit_target() == EditTarget::Motion {
            return self.update_timeline_view(doc, |v| v.reveal_time(time));
        }
        let Some(axis) = self.function_projection().and_then(|p| p.axis) else {
            anyhow::bail!("Missing function input");
        };
        self.update_function_view(doc, |view| {
            let (lo, hi) = view.time_range;
            if !(lo..=hi).contains(&time) {
                let width = hi - lo;
                view.time_range = axis.visible_range(time - 0.5 * width, width);
            }
        })
    }

    /// Exact navigation (key clicks, keyboard and typed coordinates) never snaps.
    pub fn locate_function_input(&mut self, doc: DocumentId, coordinate: f32) -> Result<()> {
        match self.edit_target() {
            EditTarget::Character => {
                let (_, parameter_id) = self
                    .input_view_key()
                    .ok_or_else(|| anyhow::anyhow!("Missing parameter"))?;
                if self
                    .document()
                    .is_some_and(|d| d.shape_slice().contains_key(&parameter_id))
                {
                    let mut capture = self
                        .parameter_preview_input()
                        .ok_or_else(|| anyhow::anyhow!("Finish editing"))?;
                    anyhow::ensure!(
                        self.active_id() == Some(doc)
                            && self.apply_axis_input(&mut capture, &parameter_id, coordinate)?,
                        "Axis changed"
                    );
                    return Ok(());
                }
                self.execute_for(
                    doc,
                    crate::EditorCommand::SetPreviewParameter {
                        parameter_id,
                        value: coordinate,
                    },
                )
            }
            EditTarget::Definition => {
                let axis = self
                    .definition_view()
                    .and_then(|d| d.axis.clone())
                    .ok_or_else(|| anyhow::anyhow!("Missing input"))?;
                self.set_function_input(doc, &axis, coordinate, false)
            }
            EditTarget::Motion => self.seek_timeline(doc, coordinate),
            _ => anyhow::bail!("Choose an editable function"),
        }
    }
}

/// All mapped and local curves share one edit protocol. Motion previews need
/// the playback snapshot. Other functions publish a pose through the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CurveCandidate {
    Playback(TimelineCandidateIdentity),
    Pose(uuid::Uuid),
}

impl Editor {
    pub fn begin_function_curve(
        &mut self,
        binding: TimelineBinding,
        source: &str,
    ) -> Result<CurveCandidate> {
        match self.edit_target() {
            EditTarget::Motion => self
                .begin_timeline_edit_for(binding, "Edit function curve")
                .map(CurveCandidate::Playback),
            EditTarget::Character | EditTarget::Definition => self
                .begin_scalar_curve(binding, source)
                .map(CurveCandidate::Pose),
            _ => anyhow::bail!("Function changed"),
        }
    }

    pub fn function_curve_owned(
        &self,
        binding: TimelineBinding,
        candidate: CurveCandidate,
    ) -> bool {
        match candidate {
            CurveCandidate::Playback(token) => self.timeline_edit_owned(binding, token),
            CurveCandidate::Pose(serial) => self.scalar_curve_owned(binding, serial),
        }
    }

    pub fn update_function_curve(
        &mut self,
        binding: TimelineBinding,
        candidate: CurveCandidate,
        source: &str,
        keys: &[String],
        change: crate::FunctionCurveEdit,
    ) -> Result<()> {
        ensure!(
            self.function_curve_owned(binding, candidate),
            "Function gesture changed"
        );
        match candidate {
            CurveCandidate::Playback(token) => self
                .update_call_curve(binding.document, token, source, keys, change)
                .map(|_| ()),
            CurveCandidate::Pose(serial) => {
                self.update_scalar_curve(binding, serial, source, keys, change)
            }
        }
    }

    pub fn finish_function_curve(
        &mut self,
        binding: TimelineBinding,
        candidate: CurveCandidate,
    ) -> Result<()> {
        ensure!(
            self.function_curve_owned(binding, candidate),
            "Function gesture changed"
        );
        match candidate {
            CurveCandidate::Playback(token) => self.finish_timeline_edit(binding.document, token),
            CurveCandidate::Pose(_) => {
                self.execute_for(binding.document, crate::EditorCommand::FinishEdit)
            }
        }
    }

    pub fn cancel_function_curve(&mut self, binding: TimelineBinding, candidate: CurveCandidate) {
        match candidate {
            CurveCandidate::Playback(token) if self.timeline_edit_owned(binding, token) => {
                self.cancel_timeline_edit_for(binding.document, token);
            }
            CurveCandidate::Pose(serial) => self.cancel_scalar_curve(binding, serial),
            _ => {}
        }
    }
}

pub(crate) fn preview_curve(
    draft: &mut crate::runtime_host::HostedDraft,
    source: &str,
    next: zipzi_core::function::Curve,
) -> Result<()> {
    draft.preview_from_baseline(|commands| {
        commands.edit_functions(|graph, _| {
            let Some(zipzi_core::function::FunctionDef::Curve(stored)) =
                graph.functions.get_mut(source)
            else {
                return Err(zipzi_sdk::Status::error("MISSING_FUNCTION", source));
            };
            *stored = next;
            Ok(())
        })
    })?;
    Ok(())
}

impl Editor {
    /// A use points to a local call on its owner, not to another sample of
    /// the callee. Preserve the owner's cursor and highlight its mapped rows.
    pub(crate) fn focus_asset_call(&mut self, key: &crate::AssetKey, call: &str) {
        use crate::{AssetKey, ObjectKind, ObjectRef};
        let rows = if let AssetKey::Expression(id) = key {
            let model = self.document().unwrap().skeletal_document();
            model
                .expression_calls(id)
                .filter(|c| c.id == call)
                .flat_map(|c| c.outputs.keys())
                .map(|entry| {
                    TimelineRowId::Object(ObjectRef::new(ObjectKind::ExpressionEntry, entry))
                })
                .collect()
        } else {
            Default::default()
        };
        if let Some(view) = self.function_view_mut() {
            view.focused_call = Some(call.into());
            if let AssetKey::Expression(id) = key {
                view.collapsed.remove(&TimelineRowId::Object(ObjectRef::new(
                    ObjectKind::Expression,
                    id,
                )));
                view.channels = rows;
                view.reveal_row = view.channels.first().cloned();
            }
            view.selection_revision += 1;
        }
    }
}
