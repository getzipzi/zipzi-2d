//! Interval operations on local scalar producers. Time and value stay in the
//! producer's domain throughout. Display FPS belongs to the UI.
use crate::{DocumentId, EditPreview, EditTarget, Editor};
use anyhow::{Result, anyhow, ensure};
use std::sync::Arc;
use zipzi_contract::{kernel_commands::MotionInterpolation, motion_curve::MotionFrameStep};
use zipzi_core::{
    curve::{CompiledCurve, CompiledSegment},
    document::{MotionCurve, MotionPoint},
    function::{Curve, Domain, FunctionDef},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FunctionCurveEdit {
    Interpolation(MotionInterpolation),
    FrameStep(u32),
    Handle { second: bool, point: MotionPoint },
    Move { coordinate: f32, value: f32 },
    Delete,
}

use super::{ActiveCandidate, Document, Gesture, PendingEdit, PendingOriginal, PreviewState};
use crate::TimelineBinding;
use uuid::Uuid;

impl Document {
    pub(crate) fn scalar_curve_owner(&self) -> Option<(TimelineBinding, Uuid)> {
        match self.gesture()?.kind {
            Gesture::ScalarCurve(binding, serial) => Some((binding, serial)),
            _ => None,
        }
    }
}

impl Editor {
    fn owned_curve<'a>(
        &self,
        program: &'a zipzi_core::function::FunctionProgram,
        source: &str,
    ) -> Result<&'a Curve> {
        let owner = match self.edit_target() {
            EditTarget::Motion if self.motion_head_editable() => self
                .timeline_projection()
                .ok_or_else(|| anyhow!("Missing motion"))?
                .context
                .definition
                .clone(),
            EditTarget::Definition => self.definition_view().unwrap().definition.clone(),
            EditTarget::Character => zipzi_core::function::CHARACTER_INSTANCE.to_owned(),
            _ => anyhow::bail!("Select an editable function"),
        };

        let Some(FunctionDef::Composite(body)) = program.definition(&owner) else {
            anyhow::bail!("Missing owner");
        };
        ensure!(
            body.calls.iter().any(|c| c.function_id == source),
            "The curve is not in this function"
        );
        let Some(FunctionDef::Curve(curve)) = program.definition(source) else {
            anyhow::bail!("Missing curve")
        };
        ensure!(curve.signature.is_some(), "Choose a local curve");

        Ok(curve)
    }

    /// Numeric axes have no clip or TimelineProjection. Use the same document
    /// draft and pose preview as inspector gestures, scoped to the source panel.
    pub fn begin_scalar_curve(&mut self, binding: TimelineBinding, source: &str) -> Result<Uuid> {
        self.ensure_authoring_session(binding.document, "Function")?;
        ensure!(
            self.timeline_binding_valid(binding)
                && matches!(
                    self.edit_target(),
                    EditTarget::Character | EditTarget::Definition
                ),
            "Function changed"
        );
        let doc = self.document().unwrap();
        ensure!(!doc.has_pending_edit(), "Finish the pending edit first");
        let model = doc.skeletal_document();
        let program = model
            .function_program()
            .ok_or_else(|| anyhow!("Missing program"))?;
        let curve = self.owned_curve(program, source)?;
        ensure!(program.caller_count(source) == 1, "Select a local curve");
        let serial = Uuid::new_v4();
        let doc = &mut self.active_session_mut().unwrap().document;
        doc.active_candidate = Some(ActiveCandidate::Edit(PendingEdit {
            kind: Gesture::ScalarCurve(binding, serial),
            original: PendingOriginal::ScalarCurve(source.to_owned(), Box::new(curve.clone())),
            edit: doc
                .session
                .begin_draft("Edit function curve", None)?
                .interactive()?,
            preview: PreviewState::with_rig_pose(),
            changed: Default::default(),
            topology_changed: false,
            draw_groups_changed: false,
            property_write: None,
        }));
        Ok(serial)
    }

    pub fn scalar_curve_owned(&self, binding: TimelineBinding, serial: Uuid) -> bool {
        self.timeline_binding_valid(binding)
            && self.document().and_then(Document::scalar_curve_owner) == Some((binding, serial))
    }

    pub fn update_scalar_curve(
        &mut self,
        binding: TimelineBinding,
        serial: Uuid,
        keys: &[String],
        edit: FunctionCurveEdit,
    ) -> Result<()> {
        ensure!(
            self.scalar_curve_owned(binding, serial),
            "Curve gesture ended"
        );
        let doc = self.document().unwrap();
        let base = doc.session.document();
        let program = base
            .function_program()
            .ok_or_else(|| anyhow!("Missing program"))?;
        let source = doc.gesture().unwrap().original.id().to_owned();
        self.owned_curve(program, &source)?;
        let (_, next) = changed_curve(program, &source, keys, edit)?;
        let session = self.active_session_mut().unwrap();
        let doc = &mut session.document;
        let pending = doc
            .active_candidate
            .as_mut()
            .and_then(ActiveCandidate::gesture_mut)
            .unwrap();
        let before = pending.edit.read_snapshot()?.snapshot.content_id();
        pending.edit.preview_from_baseline(|commands| {
            commands.edit_functions(|graph, _| {
                let Some(FunctionDef::Curve(stored)) = graph.functions.get_mut(&source) else {
                    return Err(zipzi_sdk::Status::error("MISSING_FUNCTION", &source));
                };
                *stored = next;
                Ok(())
            })
        })?;
        pending.changed.take();
        // Scalar value and interval edits cannot change object metadata.
        let after = pending.edit.read_snapshot()?;
        doc.update_object_index(before, &after, |_, _| true);
        session.invalidate_scene();
        session.animation.playback.property_preview_changed();
        Ok(())
    }

    pub fn finish_scalar_curve(&mut self, binding: TimelineBinding, serial: Uuid) -> Result<()> {
        ensure!(
            self.scalar_curve_owned(binding, serial),
            "Curve gesture ended"
        );
        self.execute_for(binding.document, crate::EditorCommand::FinishEdit)
    }

    pub fn cancel_scalar_curve(&mut self, binding: TimelineBinding, serial: Uuid) {
        if let Some(session) = self.active_session_mut()
            && session.document.scalar_curve_owner() == Some((binding, serial))
        {
            session.document.cancel_edit();
            session.invalidate_scene();
            session.animation.playback.property_preview_changed();
        }
    }

    /// The row must still belong to the active definition. Runtime checks the
    /// source version and validates every owner of a shared curve at publication.
    pub fn edit_function_curve(
        &mut self,
        doc: DocumentId,
        source: &str,
        key: &str,
        edit: FunctionCurveEdit,
    ) -> Result<()> {
        self.edit_function_keys(doc, source, &[key.to_owned()], edit)
    }

    pub fn edit_function_keys(
        &mut self,
        doc: DocumentId,
        source: &str,
        keys: &[String],
        edit: FunctionCurveEdit,
    ) -> Result<()> {
        self.modify_function_curve(doc, source, |program| {
            Ok(changed_curve(program, source, keys, edit)?.1)
        })
    }

    pub(crate) fn modify_function_curve(
        &mut self,
        doc: DocumentId,
        source: &str,
        modify: impl FnOnce(&zipzi_core::function::FunctionProgram) -> Result<Curve>,
    ) -> Result<()> {
        self.ensure_authoring_session(doc, "Function")?;
        let document = self.document().unwrap();
        let model = document.skeletal_document();
        let program = model
            .function_program()
            .ok_or_else(|| anyhow!("Missing program"))?;
        let curve = self.owned_curve(program, source)?;
        let next = modify(program)?;
        if &next == curve {
            return Ok(());
        }
        let plan =
            EditPreview::prepare(&document.session, "Edit function curve", None, |commands| {
                commands.edit_functions(|graph, _| {
                    let Some(FunctionDef::Curve(stored)) = graph.functions.get_mut(source) else {
                        return Err(zipzi_sdk::Status::error("MISSING_FUNCTION", source));
                    };
                    if stored != curve {
                        return Err(zipzi_sdk::Status::error("STALE_SOURCE", source));
                    }
                    *stored = next;
                    Ok(())
                })
            })?;
        self.active_session_mut()
            .unwrap()
            .execute_authoring(|doc| {
                let receipt = doc.publish_preview(&plan)?;
                Ok(doc.authoring_result(receipt).with_preview(&plan))
            })?;
        Ok(())
    }
}

pub(crate) fn changed_curve<'a>(
    program: &'a zipzi_core::function::FunctionProgram,
    source: &str,
    keys: &[String],
    edit: FunctionCurveEdit,
) -> Result<(&'a Curve, Curve)> {
    let Some(FunctionDef::Curve(curve)) = program.definition(source) else {
        anyhow::bail!("Missing curve");
    };
    // Read all points from the baseline. Moving towards the right visits
    // the last key first so neighbours inside the selection never collide.
    let anchor = keys.first().ok_or_else(|| anyhow!("Select a key"))?;
    let ids: std::collections::HashSet<_> = keys.iter().collect();
    let mut selected = std::iter::once(&curve.initial)
        .chain(curve.segments.iter().map(|s| &s.end))
        .filter(|k| ids.contains(&k.id))
        .collect::<Vec<_>>();
    ensure!(ids.len() == selected.len(), "The selection changed");
    let mut next = curve.clone();
    if let FunctionCurveEdit::Move { coordinate, value } = edit {
        let base = selected.iter().find(|k| k.id == *anchor).unwrap();
        let dx = coordinate - base.time;
        let dy = value - base.value;
        if dx > 0. {
            selected.reverse();
        }
        for k in selected {
            let change = if &k.id == anchor {
                edit
            } else {
                FunctionCurveEdit::Move {
                    coordinate: k.time + dx,
                    value: k.value + dy,
                }
            };
            apply(&mut next, &k.id, change)?;
        }
    } else {
        ensure!(
            selected.len() == 1 || !matches!(edit, FunctionCurveEdit::Handle { .. }),
            "Select one interval"
        );
        for k in selected.into_iter().rev() {
            apply(&mut next, &k.id, edit)?;
        }
    }
    Ok((curve, next))
}

fn apply(curve: &mut Curve, key: &str, edit: FunctionCurveEdit) -> Result<()> {
    use FunctionCurveEdit::*;
    use MotionInterpolation as I;
    let domain = curve
        .signature
        .ok_or_else(|| anyhow!("Edit this track in its source motion"))?
        .domain;
    let fps = match domain {
        Domain::Seconds { fps, .. } => fps,
        _ => 1.,
    };
    let index = std::iter::once(&curve.initial)
        .chain(curve.segments.iter().map(|s| &s.end))
        .position(|k| k.id == key)
        .ok_or_else(|| anyhow!("The key no longer exists"))?;
    let segments = Arc::make_mut(&mut curve.segments);
    let start = if index == 0 {
        curve.initial.point()
    } else {
        segments[index - 1].end.point()
    };
    match edit {
        Delete => {
            ensure!(
                !segments.is_empty(),
                "A scalar curve needs at least one key"
            );
            if index == 0 {
                curve.initial = segments.remove(0).end;
            } else {
                segments.remove(index - 1);
            }
            return Ok(());
        }
        Move { coordinate, value } => {
            ensure!(
                domain.contains(coordinate) && value.is_finite(),
                "Outside the curve domain"
            );
            let previous = match index {
                0 => None,
                1 => Some(curve.initial.time),
                i => Some(segments[i - 2].end.time),
            };
            ensure!(
                previous.is_none_or(|t| t < coordinate)
                    && segments.get(index).is_none_or(|s| coordinate < s.end.time),
                "Moving this key would cross another key"
            );
            // Keep the two adjacent Bezier intervals in the same relative
            // time coordinates. Each tangent follows its key vertically.
            if coordinate == start.time && value == start.value {
                return Ok(());
            }
            let dy = value - start.value;
            if let Some(lo) = previous
                && let MotionCurve::Bezier {
                    control1, control2, ..
                } = &mut segments[index - 1].curve
            {
                let ratio = (coordinate - lo) / (start.time - lo);
                for p in [control1, &mut *control2] {
                    p.time = (lo + (p.time - lo) * ratio).clamp(lo, coordinate);
                }
                control2.value += dy;
            }
            if let Some(next) = segments.get_mut(index)
                && let MotionCurve::Bezier {
                    control1, control2, ..
                } = &mut next.curve
            {
                let hi = next.end.time;
                let ratio = (hi - coordinate) / (hi - start.time);
                for p in [&mut *control1, control2] {
                    p.time = (hi - (hi - p.time) * ratio).clamp(coordinate, hi);
                }
                control1.value += dy;
            }
            let key = if index == 0 {
                &mut curve.initial
            } else {
                &mut segments[index - 1].end
            };
            key.time = coordinate;
            key.value = value;
            return Ok(());
        }
        _ => {}
    }
    ensure!(
        index < segments.len(),
        "Select a key with an outgoing interval"
    );
    let end = segments[index].end.point();
    match edit {
        Interpolation(kind) => {
            segments[index].curve = match kind {
                I::Linear => MotionCurve::Linear {},
                I::Stepped => MotionCurve::Stepped {},
                I::InverseStepped => MotionCurve::InverseStepped {},
                I::AutoSmooth => MotionCurve::AutoSmooth {},
                I::Bezier => {
                    if matches!(segments[index].curve, MotionCurve::Bezier { .. }) {
                        return Ok(());
                    }
                    let compiled = CompiledCurve::compile(curve.initial.point(), segments, fps);
                    let lerp = |f| MotionPoint {
                        time: start.time + (end.time - start.time) * f,
                        value: start.value + (end.value - start.value) * f,
                    };
                    let (control1, control2) = match compiled.segments[index] {
                        CompiledSegment::Bezier {
                            control1, control2, ..
                        } => (control1, control2),
                        _ => (lerp(1. / 3.), lerp(2. / 3.)),
                    };
                    MotionCurve::Bezier {
                        control1,
                        control2,
                        preset: None,
                    }
                }
            }
        }
        FrameStep(n) => {
            ensure!(
                matches!(domain, Domain::Seconds { .. }),
                "Only time axes support Frame Step"
            );
            segments[index].frame_step = MotionFrameStep::from_frames(n)
                .ok_or_else(|| anyhow!("Frame Step must be positive"))?;
        }
        Handle { second, point } => {
            ensure!(
                (start.time..=end.time).contains(&point.time) && point.value.is_finite(),
                "Invalid Bezier handle"
            );
            let MotionCurve::Bezier {
                control1,
                control2,
                preset,
            } = &mut segments[index].curve
            else {
                anyhow::bail!("Choose Bezier interpolation first");
            };
            *preset = None;
            if second {
                *control2 = point;
            } else {
                *control1 = point;
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}
