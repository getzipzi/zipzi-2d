//! Physics configuration edits and session-only audition controls.
mod cursor;
mod history;
mod setup;
pub(crate) use cursor::CursorPhysicsPreview;
pub use cursor::{CursorPreviewAxis, CursorPreviewBinding, CursorPreviewBindings};
pub use history::PhysicsInputHistory;
pub use setup::SetupPreviewEffect;

use crate::{animation::ManualPhysicsPlayback, *};
use anyhow::{Result, ensure};
use zipzi_core::document::PhysicsAsset;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PhysicsPreviewSettings {
    pub manual: bool,
    pub bypass: bool,
    pub inputs: PhysicsInputHistory,
    pub baseline: std::collections::BTreeMap<String, f32>,
    pub stabilized: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsPreviewInput {
    pub parameter: String,
    pub time: f32,
    /// None ends the cursor override and restores the parameter default.
    pub value: Option<f32>,
    cursor: bool,
}

impl PhysicsPreviewInput {
    pub fn schedule(&self, preview: &mut zipzi_animation::MotionPreview) -> Result<()> {
        if self.cursor {
            preview.schedule_cursor_input(&self.parameter, self.time, self.value)?;
            return Ok(());
        }
        match self.value {
            Some(value) => preview.schedule_parameter_input(&self.parameter, self.time, value)?,
            None => preview.release_parameter_input(&self.parameter, self.time)?,
        }
        Ok(())
    }
}

impl Editor {
    pub fn supports_physics_preview(&self) -> bool {
        matches!(
            self.edit_target(),
            EditTarget::Setup
                | EditTarget::SetupPreview
                | EditTarget::Motion
                | EditTarget::Result
                | EditTarget::ChooseFunction
        )
    }

    pub(crate) fn ensure_physics_preview_target(&self, document: DocumentId) -> Result<()> {
        ensure!(
            self.supports_physics_preview(),
            "Physics preview target changed"
        );
        self.ensure_preview_session(document)
    }

    fn ensure_preview_session(&self, document: DocumentId) -> Result<()> {
        ensure!(
            self.active_id() == Some(document) && !self.is_busy() && !self.exiting(),
            "Physics preview session changed"
        );
        Ok(())
    }

    pub fn set_physics_manual(&mut self, document: DocumentId, manual: bool) -> Result<()> {
        // Loading a different motion can temporarily leave the old tab without
        // a source. Stopping its preview must still work for the same document.
        if manual {
            self.ensure_physics_preview_target(document)?;
        } else {
            self.ensure_preview_session(document)?;
        }
        if self.animation().unwrap().physics_preview.manual == manual {
            if self.cursor_physics_active() {
                self.cancel_cursor_preview_drag();
                let playback = &mut self.active_session_mut().unwrap().animation.playback;
                if let PlaybackMode::ManualPhysics(trial) = &mut playback.mode {
                    trial.cursor = None;
                }
                self.reset_physics_inputs(document)?;
            }
            return Ok(());
        }
        self.cancel_cursor_preview_drag();
        self.cancel_timeline_edit();
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        animation.set_manual_physics(manual);
        if !manual
            && self.edit_target() != EditTarget::SetupPreview
            && !self.animation().unwrap().preview_effects().is_enabled()
        {
            self.apply_animation_preview_mode(AnimationPreviewMode::Editing)?;
        }
        self.refresh_viewport_bindings();
        Ok(())
    }
    pub fn set_physics_bypass(&mut self, document: DocumentId, bypass: bool) -> Result<()> {
        self.ensure_physics_preview_target(document)?;
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        if animation.physics_preview.bypass != bypass {
            animation.physics_preview.bypass = bypass;
            animation.rebuild();
        }
        Ok(())
    }
    pub fn set_physics_input(
        &mut self,
        document: DocumentId,
        parameter: &str,
        value: f32,
    ) -> Result<()> {
        self.ensure_physics_preview_target(document)?;
        ensure!(value.is_finite(), "Invalid physics input");
        let model = self.document().unwrap();
        let p = model.parameter_draft(parameter)?;
        let value = value.clamp(p.minimum, p.maximum);
        if self.animation().unwrap().setup_trial_active() {
            return ParameterBatch::exact(vec![(parameter.to_owned(), value)])
                .unwrap()
                .preview(self, document);
        }
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        ensure!(
            animation.physics_preview.manual,
            "Manual physics preview is inactive"
        );
        if !animation
            .physics_preview
            .push_input(parameter, animation.time, value, p.default_value)
        {
            return Ok(());
        }
        // Treat running input changes as a live stream: keep in-flight samples
        // alive so continuous dragging cannot repeatedly cancel evaluation.
        if animation.playing {
            animation.physics_input_changed();
        } else {
            animation.rebuild();
        }
        Ok(())
    }
    pub fn reset_physics_inputs(&mut self, document: DocumentId) -> Result<()> {
        self.ensure_physics_preview_target(document)?;
        self.cancel_cursor_preview_drag();
        if self.animation().unwrap().setup_trial_active() {
            let values = self
                .document()
                .unwrap()
                .parameters()
                .into_iter()
                .map(|p| (p.id, p.default_value))
                .collect();
            self.execute_for(document, EditorCommand::SetPreviewParameters { values })?;
        }
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        ensure!(
            animation.physics_preview.manual,
            "Manual physics preview is inactive"
        );
        animation.physics_preview.inputs.clear();
        animation.physics_preview.baseline.clear();
        animation.physics_preview.stabilized = false;
        if let Some(cursor) = animation.mode.cursor_mut() {
            cursor.reset();
            cursor.rebase_expression();
        }
        animation.time = 0.;
        animation.rebuild();
        Ok(())
    }
    pub fn stabilize_physics_preview(&mut self, document: DocumentId) -> Result<()> {
        self.ensure_physics_preview_target(document)?;
        let session = self.active_session_mut().unwrap();
        let animation = &mut session.animation.playback;
        ensure!(
            animation.physics_preview.manual,
            "Manual physics preview is inactive"
        );
        let baseline = &mut animation.physics_preview.baseline;
        let inputs = std::mem::take(&mut animation.physics_preview.inputs);
        for input in inputs.iter() {
            if let Some(value) = input.value {
                baseline.insert(input.parameter.clone(), value);
            } else {
                baseline.remove(&input.parameter);
            }
        }
        animation.physics_preview.stabilized = true;
        let time = animation.time;
        if let Some(cursor) = animation.mode.cursor_mut() {
            cursor.rebase_clock(time);
        }
        animation.time = 0.;
        animation.sample_cursor_preview(&session.document);
        animation.rebuild();
        Ok(())
    }
}

impl AnimationSession {
    pub(crate) fn set_manual_physics(&mut self, manual: bool) {
        if manual {
            self.mode = PlaybackMode::ManualPhysics(ManualPhysicsPlayback {
                timeline_time: self.time,
                timeline_edit_time: self.edit_time,
                cursor: None,
            });
            self.time = 0.;
        } else if let PlaybackMode::ManualPhysics(trial) =
            std::mem::replace(&mut self.mode, PlaybackMode::Timeline)
        {
            if let Some(saved) = trial.cursor.and_then(|cursor| cursor.setup) {
                self.physics_preview.bypass = saved.bypass;
            }
            self.time = trial.timeline_time;
            self.edit_time = trial.timeline_edit_time;
        }
        self.physics_preview.inputs.clear();
        self.physics_preview.baseline.clear();
        self.physics_preview.stabilized = false;
        self.clip_preview = None;
        self.physics_preview.manual = manual;
        self.rebuild();
        self.playing = manual;
    }
}

impl PhysicsPreviewSettings {
    pub fn last_input(&self, parameter: &str) -> Option<&PhysicsPreviewInput> {
        self.inputs.latest(parameter)
    }

    pub fn manual_value(&self, parameter: &str, default: f32) -> f32 {
        self.last_input(parameter)
            .map(|input| input.value.unwrap_or(default))
            .or_else(|| self.baseline.get(parameter).copied())
            .unwrap_or(default)
    }

    fn push_input(&mut self, parameter: &str, time: f32, value: f32, default: f32) -> bool {
        if self.manual_value(parameter, default) == value {
            return false;
        }
        // Append even at the same clock time so the evaluator can keep its history.
        self.inputs.push(PhysicsPreviewInput {
            parameter: parameter.into(),
            time,
            value: Some(value),
            cursor: false,
        });
        true
    }

    fn push_cursor_input(&mut self, parameter: &str, time: f32, value: Option<f32>) -> bool {
        let current = self
            .last_input(parameter)
            .filter(|input| input.cursor)
            .and_then(|input| input.value);
        if current == value {
            return false;
        }
        self.inputs.push(PhysicsPreviewInput {
            parameter: parameter.into(),
            time,
            value,
            cursor: true,
        });
        true
    }
}

/// Keep only referenced bindings and derive wire counts after structural edits.
pub fn reconcile_physics_asset(asset: &mut PhysicsAsset) {
    asset.reconcile_counts();
}
