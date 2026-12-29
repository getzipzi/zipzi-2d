//! Setup only borrows the playback clock when a live effect needs it.
//! Plain parameter gestures keep the lightweight modeling preview.
use super::*;
use crate::animation::ExpressionTrigger;
use zipzi_animation::ExpressionTransition;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetupPreviewEffect {
    Mouse,
    Blink,
    Breath,
    Physics,
}

pub(super) struct SetupTrial {
    pub(super) bypass: bool,
}

impl AnimationSession {
    pub(crate) fn setup_trial_active(&self) -> bool {
        self.mode.cursor().is_some_and(|c| c.setup.is_some())
    }
}

fn slider_baseline(document: &Document) -> std::collections::BTreeMap<String, f32> {
    let model = document.model();
    document
        .session
        .preview_values()
        .iter()
        .filter_map(|(id, value)| {
            (*value != model.parameter(id)?.default_value).then(|| (id.clone(), *value))
        })
        .collect()
}

fn blink_seed() -> u32 {
    uuid::Uuid::new_v4().as_u128() as u32
}

impl Editor {
    pub fn enter_setup_preview(&mut self, id: DocumentId) -> Result<()> {
        self.ensure_physics_preview_target(id)?;
        ensure!(self.is_setup_target(), "Switch to Setup to preview effects");
        if self.edit_target() == EditTarget::SetupPreview {
            return Ok(());
        }
        self.remember_cursor();
        self.activate_setup_preview(false)
    }

    pub(crate) fn activate_setup_preview(&mut self, from_slider: bool) -> Result<()> {
        let s = self.active_session_mut().unwrap();
        s.document.tabs.mode = crate::timeline::TargetMode::SetupPreview;
        s.document.session.preview.set_setup(false);
        let effects = &s.document.tabs.setup_effects.0;
        // Unmapped sliders can stay on the modeling viewport without starting playback.
        if effects.is_empty()
            || (from_slider
                && !effects.iter().any(|effect| {
                    let model = s.document.model();
                    match effect {
                        SetupPreviewEffect::Mouse => model
                            .cursor_bindings()
                            .values()
                            .any(|b| b.axis != CursorPreviewAxis::Disabled),
                        SetupPreviewEffect::Blink => model.blink_binding().is_some(),
                        SetupPreviewEffect::Breath => model.breath_binding().is_some(),
                        SetupPreviewEffect::Physics => model.physics().is_some(),
                    }
                }))
        {
            return Ok(());
        }
        self.resume_setup_effects()
    }

    fn resume_setup_effects(&mut self) -> Result<()> {
        let id = self.active_id().unwrap();
        self.start_setup_trial(id)?;
        self.rebase_setup_trial(id)
    }

    pub fn is_setup_target(&self) -> bool {
        matches!(
            self.edit_target(),
            EditTarget::Setup | EditTarget::SetupPreview
        )
    }

    fn start_setup_trial(&mut self, id: DocumentId) -> Result<()> {
        self.ensure_physics_preview_target(id)?;
        if self.animation().unwrap().setup_trial_active() {
            return Ok(());
        }
        self.remember_cursor();
        self.set_physics_manual(id, true)?;
        let s = self.active_session_mut().unwrap();
        s.document.tabs.mode = crate::timeline::TargetMode::SetupPreview;
        s.document.session.preview.set_setup(false);
        let a = &mut s.animation.playback;
        let PlaybackMode::ManualPhysics(trial) = &mut a.mode else {
            unreachable!()
        };
        trial.cursor = Some(CursorPhysicsPreview::setup_trial(
            &s.document,
            a.physics_preview.bypass,
        ));
        Ok(())
    }

    pub fn setup_effect_enabled(&self, effect: SetupPreviewEffect) -> bool {
        self.document()
            .is_some_and(|doc| doc.tabs.setup_effects.0.contains(&effect))
    }

    pub fn set_setup_effect(
        &mut self,
        id: DocumentId,
        effect: SetupPreviewEffect,
        enabled: bool,
    ) -> Result<()> {
        self.ensure_physics_preview_target(id)?;
        ensure!(self.is_setup_target(), "Switch to Setup to preview effects");
        if enabled == self.setup_effect_enabled(effect) {
            return Ok(());
        }
        let live = self.edit_target() == EditTarget::SetupPreview;
        if live {
            self.cancel_cursor_preview_drag();
        }
        let session = self.active_session_mut().unwrap();
        let effects = &mut session.document.tabs.setup_effects.0;
        effects.retain(|item| *item != effect);
        if enabled {
            effects.push(effect);
        }
        if live {
            self.resume_setup_effects()?;
        }
        Ok(())
    }

    pub(crate) fn preview_setup_expression(
        &mut self,
        id: DocumentId,
        expression_id: String,
    ) -> Result<()> {
        self.ensure_physics_preview_target(id)?;
        ensure!(
            self.document()
                .unwrap()
                .model()
                .expression(&expression_id)
                .is_some(),
            "Expression no longer exists"
        );
        self.start_setup_trial(id)?;
        let a = &mut self.active_session_mut().unwrap().animation.playback;
        let cursor = a.mode.cursor_mut().unwrap();
        cursor.expressions.clear();
        cursor.expressions.push(ExpressionTrigger {
            expression_id,
            time: 0.,
            transition: ExpressionTransition::Immediate,
        });
        self.rebase_setup_trial(id)
    }

    pub(crate) fn remove_setup_expression(
        &mut self,
        id: DocumentId,
        expression: Option<&str>,
    ) -> Result<()> {
        self.ensure_physics_preview_target(id)?;
        let a = &mut self.active_session_mut().unwrap().animation.playback;
        if !a.setup_trial_active() {
            return Ok(());
        }
        a.mode
            .cursor_mut()
            .unwrap()
            .expressions
            .retain(|e| expression.is_some_and(|key| key != e.expression_id));
        self.rebase_setup_trial(id)
    }

    // Changing the live sources must not replay old pointer samples or reset sliders.
    fn rebase_setup_trial(&mut self, id: DocumentId) -> Result<()> {
        let s = self.active_session_mut().unwrap();
        let a = &mut s.animation.playback;
        let cursor = a.mode.cursor_mut().unwrap();
        let effects = &s.document.tabs.setup_effects.0;
        cursor.mouse = effects.contains(&SetupPreviewEffect::Mouse);
        cursor.automatic.breath = effects.contains(&SetupPreviewEffect::Breath);
        cursor.automatic.blink_seed = effects
            .contains(&SetupPreviewEffect::Blink)
            .then(|| cursor.automatic.blink_seed.unwrap_or_else(blink_seed));
        a.physics_preview.bypass = !effects.contains(&SetupPreviewEffect::Physics);
        if effects.is_empty() && cursor.expressions.is_empty() {
            return self.set_physics_manual(id, false);
        }
        cursor.reset();
        a.physics_preview.inputs.clear();
        a.physics_preview.baseline = slider_baseline(&s.document);
        a.time = 0.;
        a.physics_preview.stabilized = false;
        a.rebuild();
        Ok(())
    }

    pub(crate) fn stream_setup_inputs(&mut self, values: &[(String, f32)]) {
        let Some(s) = self.active_session_mut() else {
            return;
        };
        let a = &mut s.animation.playback;
        if !a.setup_trial_active() {
            return;
        }
        let model = s.document.model();
        for (id, value) in values {
            a.physics_preview.inputs.push(PhysicsPreviewInput {
                parameter: id.clone(),
                time: a.time,
                value: model
                    .parameter(id)
                    .and_then(|p| (*value != p.default_value).then_some(*value)),
                cursor: false,
            });
        }
        a.physics_input_changed();
    }
}
