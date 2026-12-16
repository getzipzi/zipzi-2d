//! Navigation is transient, separate for each document. On return the parent
//! cursor is restored verbatim, including for a non-invertible remap.
use super::{FunctionView, TimelineSession, TimelineViewState};
use crate::{AnimationSelection, DocumentId, Editor, MotionSelection};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::function::{Arguments, CHARACTER_INSTANCE, FunctionDef, FunctionSample};

#[derive(Clone)]
pub(crate) struct ControlOrigin {
    axis: String,
    inputs: Arguments,
    call: String,
    child: String,
}

#[derive(Clone)]
pub(crate) struct Parent {
    selection: AnimationSelection,
    pub(super) motion: MotionSelection,
    view: TimelineViewState,
    time: f32,
    call: String,
    child: String,
}

pub(super) fn valid_path(
    model: &zipzi_core::state::DocumentState,
    active: &str,
    parents: &[Parent],
    origin: Option<&ControlOrigin>,
) -> bool {
    let matches = |owner: &str, child: &str, call: &str| {
        model.motion_source(child).is_some_and(|target| {
            model
                .function_calls(owner)
                .any(|edge| edge.id == call && target.function_id == edge.function_id)
        })
    };
    let mut child = active;
    for parent in parents.iter().rev() {
        if parent.child != child || !matches(&parent.motion.clip_id, child, &parent.call) {
            return false;
        }
        child = &parent.motion.clip_id;
    }
    origin.is_none_or(|o| o.child == child && matches(CHARACTER_INSTANCE, child, &o.call))
}

impl TimelineSession {
    pub(super) fn sync_path(&mut self, model: &zipzi_core::state::DocumentState) {
        let Some(active) = self.active.as_deref() else {
            self.parents.clear();
            self.origin = None;
            return;
        };
        if !valid_path(model, active, &self.parents, self.origin.as_ref()) {
            self.parents.clear();
            self.origin = None;
        }
        let owner = self
            .parents
            .first()
            .map_or(active, |parent| parent.motion.clip_id.as_str());
        let instance = if self.origin.is_some() {
            CHARACTER_INSTANCE
        } else {
            owner
        };
        let path = || {
            self.origin
                .iter()
                .map(|o| &o.call)
                .chain(self.parents.iter().map(|p| &p.call))
        };
        if let Some(state) = self.clips.get_mut(active) {
            let context = &state.projection.context;
            if context.instance.as_deref() != Some(instance) || !context.path.iter().eq(path()) {
                let context = &mut std::sync::Arc::make_mut(&mut state.projection).context;
                context.instance = Some(instance.into());
                context.path = path().cloned().collect();
            }
        }
    }
}

impl Editor {
    pub(crate) fn caller_playback(&self) -> Option<(MotionSelection, f32)> {
        let timeline = &self.active_session()?.animation.timeline;
        let root = timeline.parents.first()?;
        Some((root.motion.clone(), root.time))
    }

    /// After switching to the Animation workspace, enter through the actual
    /// character edge. The parameter view and fixed values stay with the tab.
    pub fn enter_mapped_motion(&mut self, document: DocumentId, call: &str) -> Result<()> {
        if !self.function_editor_enabled() {
            self.ensure_animation_target(document)?;
        } else {
            ensure!(
                self.active_id() == Some(document)
                    && self.edit_target() == crate::EditTarget::Character,
                "Character axis changed"
            );
        }
        let doc = self.document().ok_or_else(|| anyhow!("Missing document"))?;
        let model = doc.skeletal_document();
        let view = doc
            .parameter_timeline()
            .ok_or_else(|| anyhow!("Missing parameter view"))?;
        let mapped = view
            .mapped_motions(&model)
            .into_iter()
            .find(|m| m.call == call)
            .ok_or_else(|| anyhow!("Missing mapped motion"))?;
        let selection = doc
            .motion_resources()
            .into_iter()
            .find(|r| r.playable() && r.selection.clip_id == mapped.source.clip)
            .ok_or_else(|| anyhow!("Missing motion registration"))?
            .selection;
        let mut inputs = view.context.fixed.clone();
        inputs.insert(view.context.axis.id.clone(), view.cursor);
        let origin = ControlOrigin {
            axis: view.context.axis.name.clone(),
            inputs,
            call: call.into(),
            child: mapped.source.clip,
        };
        self.pause_animation();
        let first = !self
            .active_session()
            .unwrap()
            .animation
            .timeline
            .clips
            .contains_key(&selection.clip_id);
        self.select_motion(document, selection)?;
        self.set_animation_preview_mode(document, crate::AnimationPreviewMode::Editing)?;
        self.seek_timeline(document, mapped.seconds)?;
        let t = &mut self.active_session_mut().unwrap().animation.timeline;
        t.origin = Some(origin);
        t.sync_path(&model);
        self.record_call_tab(mapped.seconds, first);
        Ok(())
    }

    pub fn enter_function(&mut self, document: DocumentId, call: &str) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.timeline_edit().is_none(),
            "Finish the current gesture first"
        );
        self.pause_animation();
        let session = self.active_session().unwrap();
        let model = session.document().skeletal_document();
        let playback = &session.animation.playback;
        let motion = playback
            .motion
            .clone()
            .ok_or_else(|| anyhow!("Select a parent motion"))?;
        let parent = model
            .motion_source(&motion.clip_id)
            .ok_or_else(|| anyhow!("Missing parent"))?;
        let edge = model
            .function_calls(&motion.clip_id)
            .find(|p| p.id == call)
            .ok_or_else(|| anyhow!("The call no longer exists"))?;
        if self.function_editor_enabled()
            && model.function_catalog().contains_key(&edge.function_id)
        {
            return self.open_definition_call(document, call);
        }
        let target = session
            .document()
            .motion_resources()
            .into_iter()
            .find(|m| {
                m.playable()
                    && model
                        .motion_source(&m.selection.clip_id)
                        .is_some_and(|t| t.function_id == edge.function_id)
            })
            .ok_or_else(|| anyhow!("No registered motion for this function"))?;
        let child = target.selection.clip_id.clone();
        let input = &model.motion_source(&child).unwrap().time.id;
        let time = playback.edit_time;
        let args = model
            .function_program()
            .ok_or_else(|| anyhow!("Missing function program"))?
            .arguments_at(
                &parent.function_id,
                &Arguments::from([(parent.time.id.clone(), time.clamp(0., parent.duration()))]),
                &[call.to_owned()],
            )?;
        let local = args[input];
        let origin = session.animation.timeline.origin.clone();
        let mut parents = session.animation.timeline.parents.clone();
        parents.push(Parent {
            selection: playback.selection.clone(),
            motion,
            view: self
                .timeline_view()
                .ok_or_else(|| anyhow!("Missing Timeline"))?
                .clone(),
            time,
            call: call.into(),
            child,
        });
        let first = !session
            .animation
            .timeline
            .clips
            .contains_key(&target.selection.clip_id);
        self.select_motion(document, target.selection)?;
        self.seek_timeline(document, local)?;
        let timeline = &mut self.active_session_mut().unwrap().animation.timeline;
        timeline.origin = origin;
        timeline.parents = parents;
        timeline.sync_path(&model);
        self.record_call_tab(local, first);
        Ok(())
    }

    pub fn leave_function(&mut self, document: DocumentId) -> Result<()> {
        self.ensure_animation_target(document)?;
        ensure!(
            self.timeline_edit().is_none(),
            "Finish the current gesture first"
        );
        let mut parents = self
            .active_session()
            .unwrap()
            .animation
            .timeline
            .parents
            .clone();
        let origin = self
            .active_session()
            .unwrap()
            .animation
            .timeline
            .origin
            .clone();
        if parents.is_empty() && origin.is_some() {
            self.pause_animation();
            if self.function_editor_enabled() {
                return self.activate_function_tab(document, CHARACTER_INSTANCE);
            }
            self.set_workspace(crate::WorkspaceKind::Modeling)?;
            let session = self.active_session_mut().unwrap();
            let model = session.document().skeletal_document();
            session.animation.timeline.origin = None;
            session.animation.timeline.sync_path(&model);
            return Ok(());
        }
        let parent = parents.pop().ok_or_else(|| anyhow!("Already at root"))?;
        self.pause_animation();
        self.select_motion(document, parent.motion)?;
        self.seek_timeline(document, parent.time)?;
        self.update_timeline_view(document, |v| *v = parent.view)?;
        let session = self.active_session_mut().unwrap();
        session.animation.playback.selection = parent.selection;
        let model = session.document().skeletal_document();
        session.animation.timeline.origin = origin;
        session.animation.timeline.parents = parents;
        session.animation.timeline.sync_path(&model);
        Ok(())
    }

    pub fn function_breadcrumbs(&self) -> Vec<String> {
        let Some(s) = self.active_session() else {
            return vec![];
        };
        let t = &s.animation.timeline;
        let model = s.document().skeletal_document();
        t.origin
            .iter()
            .map(|o| o.axis.clone())
            .chain(
                t.parents
                    .iter()
                    .map(|p| &p.motion.clip_id)
                    .chain(t.active.iter())
                    .filter_map(|id| model.motion_source(id).map(|m| m.name.clone())),
            )
            .collect()
    }

    pub(crate) fn function_root_inputs(&self) -> Result<(String, Arguments)> {
        let s = self
            .active_session()
            .ok_or_else(|| anyhow!("Missing document"))?;
        let model = s.document().skeletal_document();
        let t = &s.animation.timeline;
        let (definition, inputs) = if let Some(o) = &t.origin {
            (CHARACTER_INSTANCE, o.inputs.clone())
        } else {
            let (clip, time) = if let Some(root) = t.parents.first() {
                (&root.motion.clip_id, root.time)
            } else {
                (
                    t.active
                        .as_ref()
                        .ok_or_else(|| anyhow!("No active motion"))?,
                    self.animation().unwrap().edit_time,
                )
            };
            let source = model
                .motion_source(clip)
                .ok_or_else(|| anyhow!("Missing parent"))?;
            (
                source.function_id.as_str(),
                Arguments::from([(source.time.id.clone(), time.clamp(0., source.duration()))]),
            )
        };
        Ok((definition.into(), inputs))
    }

    /// Read a selected occurrence at the frozen parent time, with the local
    /// playhead supplied as an override. No timeline or document state changes.
    pub fn function_context_values(&self) -> Result<Vec<(String, FunctionSample)>> {
        let t = &self
            .active_session()
            .ok_or_else(|| anyhow!("Missing document"))?
            .animation
            .timeline;
        let model = self.document().unwrap().skeletal_document();
        let program = model
            .function_program()
            .ok_or_else(|| anyhow!("Missing program"))?;
        let (definition, inputs) = self.function_root_inputs()?;
        let definition = definition.as_str();
        let FunctionView { axis, path, .. } = &t
            .current()
            .ok_or_else(|| anyhow!("Missing Timeline"))?
            .projection
            .context;
        let FunctionDef::Composite(c) = &program.graph().functions[definition] else {
            unreachable!()
        };
        let outputs = c.outputs.iter().map(|e| e.id.as_str()).collect::<Vec<_>>();
        let local = self.animation().unwrap().edit_time;
        let samples = program.sample_in_context(
            definition,
            &inputs,
            &outputs,
            path,
            &Arguments::from([(axis.id.clone(), local)]),
        )?;
        Ok(samples.into_iter().collect())
    }
}
