//! Navigation is transient, separate for each document. On return the parent
//! cursor is restored verbatim, including for a non-invertible remap.
use super::{FunctionView, TimelineSession, TimelineViewState};
use crate::{AnimationSelection, DocumentId, Editor, MotionSelection};
use anyhow::{Result, anyhow, ensure};
use zipzi_core::function::{Arguments, FunctionDef, FunctionSample};

#[derive(Clone)]
pub(crate) struct Parent {
    selection: AnimationSelection,
    motion: MotionSelection,
    view: TimelineViewState,
    time: f32,
    call: String,
    child: String,
}

impl TimelineSession {
    pub(super) fn sync_path(&mut self, model: &zipzi_core::state::DocumentState) {
        let Some(active) = self.active.as_deref() else {
            self.parents.clear();
            return;
        };
        let mut owner = active;
        for parent in self.parents.iter().rev() {
            if parent.child != owner
                || !model.function_calls(&parent.motion.clip_id).any(|a| {
                    a.id == parent.call
                        && model
                            .motion_source(owner)
                            .is_some_and(|m| m.function_id == a.function_id)
                })
            {
                self.parents.clear();
                break;
            }
            owner = &parent.motion.clip_id;
        }
        let instance = self
            .parents
            .first()
            .map_or(active, |p| p.motion.clip_id.as_str());
        if let Some(state) = self.clips.get_mut(active) {
            let context = &state.projection.context;
            if context.instance.as_deref() != Some(instance)
                || !context.path.iter().eq(self.parents.iter().map(|p| &p.call))
            {
                let context = &mut std::sync::Arc::make_mut(&mut state.projection).context;
                context.instance = Some(instance.into());
                context.path = self.parents.iter().map(|p| p.call.clone()).collect();
            }
        }
    }
}

impl Editor {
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
        self.select_motion(document, target.selection)?;
        self.seek_timeline(document, local)?;
        let timeline = &mut self.active_session_mut().unwrap().animation.timeline;
        timeline.parents = parents;
        timeline.sync_path(&model);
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
        let parent = parents.pop().ok_or_else(|| anyhow!("Already at root"))?;
        self.pause_animation();
        self.select_motion(document, parent.motion)?;
        self.seek_timeline(document, parent.time)?;
        self.update_timeline_view(document, |v| *v = parent.view)?;
        let session = self.active_session_mut().unwrap();
        session.animation.playback.selection = parent.selection;
        let model = session.document().skeletal_document();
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
        t.parents
            .iter()
            .map(|p| &p.motion.clip_id)
            .chain(t.active.iter())
            .filter_map(|id| model.motion_source(id).map(|m| m.name.clone()))
            .collect()
    }

    /// Read a selected occurrence at the frozen parent time, with the local
    /// playhead supplied as an override. No timeline or document state changes.
    pub fn function_context_values(&self) -> Result<Vec<(String, FunctionSample)>> {
        let t = &self
            .active_session()
            .ok_or_else(|| anyhow!("Missing document"))?
            .animation
            .timeline;
        let root = t
            .parents
            .first()
            .ok_or_else(|| anyhow!("Already at root"))?;
        let model = self.document().unwrap().skeletal_document();
        let program = model
            .function_program()
            .ok_or_else(|| anyhow!("Missing program"))?;
        let source = model
            .motion_source(&root.motion.clip_id)
            .ok_or_else(|| anyhow!("Missing parent"))?;
        let FunctionView { axis, path, .. } = &t
            .current()
            .ok_or_else(|| anyhow!("Missing Timeline"))?
            .projection
            .context;
        let FunctionDef::Composite(c) = &program.graph().functions[&source.function_id] else {
            unreachable!()
        };
        let outputs = c.outputs.iter().map(|e| e.id.as_str()).collect::<Vec<_>>();
        let local = self.animation().unwrap().edit_time;
        let samples = program.sample_in_context(
            &source.function_id,
            &Arguments::from([(
                source.time.id.clone(),
                root.time.clamp(0., source.duration()),
            )]),
            &outputs,
            path,
            &Arguments::from([(axis.id.clone(), local)]),
        )?;
        Ok(samples.into_iter().collect())
    }
}
