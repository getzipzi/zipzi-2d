use crate::animation::{ExpressionTrigger, PlaybackMode};
use crate::controller::{Binding, Bindings, ControllerSample};
use crate::{
    AnimationSession, Document, DocumentId, Editor, ViewportBinding, ViewportInteractionKind,
    ViewportInteractionToken, ViewportKind, ViewportPoint,
};
use anyhow::{Result, ensure};
use std::collections::BTreeMap;
use zipzi_animation::ExpressionTransition;
pub use zipzi_core::document::{CursorPreviewAxis, CursorPreviewBinding};

pub type CursorPreviewBindings = BTreeMap<String, CursorPreviewBinding>;

const RETURN_SECONDS: f32 = 0.18;

// The legacy mouse protocol lives here. The binding evaluator has no notion
// of mouse buttons, disabled rows or a physics clock.
fn cursor_targets(bindings: &CursorPreviewBindings, document: &Document) -> Bindings<4> {
    use CursorPreviewAxis::*;
    let model = document.model();
    let targets = bindings
        .iter()
        .filter_map(|(id, b)| {
            let channel = match b.axis {
                X => 0,
                Y => 1,
                RightX => 2,
                RightY => 3,
                Disabled => return None,
            };
            Some(Binding::centered(
                channel,
                id.clone(),
                model.parameter(id)?.into(),
                b.influence_percent,
                b.reversed,
            ))
        })
        .collect();
    Bindings::new(targets).expect("validated document cursor bindings")
}

fn cursor_controller(point: Option<ViewportPoint>, right: bool) -> Option<ControllerSample<4>> {
    let (x, y) = (point.map(|p| p.x), point.map(|p| p.y));
    ControllerSample::signed(if right {
        [None, None, x, y]
    } else {
        [x, y, None, None]
    })
}

pub(crate) struct CursorPhysicsPreview {
    pub(crate) automatic: zipzi_animation::AutomaticEffects,
    pub(super) mouse: bool,
    pub(super) setup: Option<super::setup::SetupTrial>,
    pub(crate) expressions: Vec<ExpressionTrigger>,
    bindings: CursorPreviewBindings,
    targets: Bindings<4>,
    pointer: CursorPointer,
}

#[derive(Default)]
struct CursorPointer {
    right_button: bool,
    dragging: bool,
    point: ViewportPoint,
    sampled: Option<(ViewportPoint, bool)>,
    released_at: Option<f32>,
}

impl CursorPhysicsPreview {
    pub(super) fn setup_trial(document: &Document, bypass: bool) -> Self {
        let bindings = document.cursor_preview_bindings();
        Self {
            automatic: Default::default(),
            mouse: false,
            setup: Some(super::setup::SetupTrial { bypass }),
            expressions: vec![],
            targets: cursor_targets(&bindings, document),
            bindings,
            pointer: CursorPointer::default(),
        }
    }

    pub(super) fn rebase_expression(&mut self) {
        if let Some(mut current) = self.expressions.pop() {
            self.expressions.clear();
            current.time = 0.;
            current.transition = ExpressionTransition::Immediate;
            self.expressions.push(current);
        }
    }

    pub(super) fn reset(&mut self) {
        self.pointer = CursorPointer::default();
    }

    pub(super) fn rebase_clock(&mut self, time: f32) {
        let pointer = &mut self.pointer;
        pointer.released_at = pointer.released_at.map(|released| released - time);
        pointer.sampled = None;
        self.rebase_expression();
    }
}

impl Document {
    pub fn cursor_preview_bindings(&self) -> CursorPreviewBindings {
        self.model().cursor_bindings()
    }

    pub fn has_custom_cursor_preview_bindings(&self) -> bool {
        self.model()
            .editor_state()
            .cursor_preview_bindings
            .is_some()
    }
}

impl Editor {
    pub fn cursor_physics_active(&self) -> bool {
        self.animation()
            .is_some_and(|animation| animation.mode.cursor().is_some_and(|c| c.mouse))
    }

    pub fn set_physics_cursor(&mut self, document: DocumentId, enabled: bool) -> Result<()> {
        self.ensure_physics_preview_target(document)?;
        if enabled == self.cursor_physics_active() {
            return Ok(());
        }
        let was_manual = self.animation().unwrap().physics_preview.manual;
        self.set_physics_manual(document, enabled)?;
        if enabled {
            if was_manual {
                self.reset_physics_inputs(document)?;
            }
            let session = self.active_session_mut().unwrap();
            let animation = &mut session.animation.playback;
            let PlaybackMode::ManualPhysics(trial) = &mut animation.mode else {
                unreachable!("cursor input requires manual physics");
            };
            let timeline_time = trial.timeline_time;
            let expressions = animation
                .expressions
                .iter()
                .rev()
                .find(|trigger| trigger.time <= timeline_time)
                .map(|trigger| ExpressionTrigger {
                    expression_id: trigger.expression_id.clone(),
                    time: 0.,
                    transition: ExpressionTransition::Immediate,
                })
                .into_iter()
                .collect();
            animation.playing = true;
            let bindings = session.document.cursor_preview_bindings();
            trial.cursor = Some(CursorPhysicsPreview {
                automatic: zipzi_animation::AutomaticEffects {
                    blink_seed: Some(uuid::Uuid::new_v4().as_u128() as u32),
                    breath: true,
                },
                mouse: true,
                setup: None,
                expressions,
                targets: cursor_targets(&bindings, &session.document),
                bindings,
                pointer: CursorPointer::default(),
            });
        }
        Ok(())
    }

    pub fn replace_cursor_preview_bindings(
        &mut self,
        document: DocumentId,
        expected_revision: u64,
        bindings: Option<CursorPreviewBindings>,
    ) -> Result<()> {
        self.ensure_setup_resource(document)?;
        let session = self.active_session_mut().unwrap();
        session
            .document
            .replace_cursor_preview_bindings(expected_revision, bindings)?;
        session.reconcile_animation();
        Ok(())
    }

    pub fn begin_cursor_preview_drag(
        &mut self,
        binding: ViewportBinding,
        point: ViewportPoint,
        right_button: bool,
    ) -> Result<ViewportInteractionToken> {
        self.ensure_physics_preview_target(binding.document)?;
        ensure!(
            binding.kind == ViewportKind::Animation && self.cursor_physics_active(),
            "Cursor preview is inactive"
        );
        let point = self.normalized_cursor_point(binding, point)?;
        let token =
            self.acquire_viewport_interaction(binding, ViewportInteractionKind::CursorPreview)?;
        let cursor = self
            .active_session_mut()
            .unwrap()
            .animation
            .playback
            .mode
            .cursor_mut()
            .unwrap();
        if cursor.pointer.right_button != right_button {
            cursor.pointer.right_button = right_button;
            cursor.pointer.sampled = None;
        }
        self.move_cursor_preview(point);
        Ok(token)
    }

    pub fn update_cursor_preview_drag(
        &mut self,
        token: ViewportInteractionToken,
        point: ViewportPoint,
    ) -> Result<()> {
        ensure!(
            token.kind == ViewportInteractionKind::CursorPreview
                && self.viewport_interaction_valid(token),
            "Cursor preview interaction changed"
        );
        let point = self.normalized_cursor_point(token.binding, point)?;
        self.move_cursor_preview(point);
        Ok(())
    }

    fn normalized_cursor_point(
        &self,
        binding: ViewportBinding,
        point: ViewportPoint,
    ) -> Result<ViewportPoint> {
        ensure!(
            point.x.is_finite() && point.y.is_finite(),
            "Invalid cursor position"
        );
        let metrics = self
            .viewport_metrics(binding.viewport)
            .filter(|metrics| metrics.visible())
            .ok_or_else(|| anyhow::anyhow!("Viewport has no visible area"))?;
        Ok(ViewportPoint {
            x: (2. * (point.x / metrics.width) - 1.).clamp(-1., 1.),
            y: (1. - 2. * (point.y / metrics.height)).clamp(-1., 1.),
        })
    }

    fn move_cursor_preview(&mut self, point: ViewportPoint) {
        let animation = &mut self.active_session_mut().unwrap().animation.playback;
        let cursor = animation.mode.cursor_mut().unwrap();
        cursor.pointer.dragging = true;
        cursor.pointer.point = point;
        cursor.pointer.released_at = None;
        // A drag can resume a trial paused by an earlier playback error.
        animation.playing = true;
    }

    pub(crate) fn release_cursor_preview(&mut self, document: DocumentId) {
        if self.active_id() == Some(document)
            && let Some(session) = self.active_session_mut()
            && let Some(cursor) = session.animation.playback.mode.cursor_mut()
        {
            cursor.pointer.dragging = false;
            cursor.pointer.released_at = Some(session.animation.playback.time);
        }
    }

    pub(super) fn cancel_cursor_preview_drag(&mut self) {
        if let Some(token) = self
            .viewport_interaction
            .filter(|t| t.kind == ViewportInteractionKind::CursorPreview)
        {
            self.cancel_viewport_interaction(token);
        }
    }
}

impl AnimationSession {
    pub fn has_cursor_preview_bindings(&self) -> bool {
        self.mode.cursor().is_some_and(|cursor| {
            cursor
                .bindings
                .values()
                .any(|binding| binding.axis != CursorPreviewAxis::Disabled)
        })
    }

    pub(crate) fn reconcile_cursor_bindings(&mut self, document: &Document) {
        let Some(cursor) = self.mode.cursor_mut() else {
            return;
        };
        // A model edit can also change a mapped parameter's range or default.
        cursor.pointer.sampled = None;
        let bindings = document.cursor_preview_bindings();
        cursor.targets = cursor_targets(&bindings, document);
        if cursor.bindings == bindings {
            return;
        }
        for id in cursor.bindings.iter().filter_map(|(id, binding)| {
            (binding.axis != CursorPreviewAxis::Disabled
                && bindings
                    .get(id)
                    .is_none_or(|new| new.axis == CursorPreviewAxis::Disabled))
            .then_some(id)
        }) {
            self.physics_preview.push_cursor_input(id, self.time, None);
        }
        cursor.bindings = bindings;
        self.physics_input_changed();
    }

    pub(crate) fn sample_cursor_preview(&mut self, document: &Document) {
        let Some(cursor) = self.mode.cursor_mut() else {
            return;
        };
        if !cursor.mouse {
            return;
        }
        let Some((point, active)) = cursor.pointer.sample(self.time) else {
            return;
        };
        let Some(controller) =
            cursor_controller(active.then_some(point), cursor.pointer.right_button)
        else {
            return;
        };
        let mut changed = false;
        for (id, value) in cursor.targets.live(controller) {
            // Releasing the mouse uncovers the slider's current input. A true
            // release (None) also lets automatic blinking resume at defaults.
            let value = value.or_else(|| {
                cursor.setup.as_ref()?;
                let value = *document.session.preview_values().get(id)?;
                (value != document.model().parameter(id)?.default_value).then_some(value)
            });
            changed |= self.physics_preview.push_cursor_input(id, self.time, value);
        }
        if changed {
            self.physics_input_changed();
        }
    }
}

impl CursorPointer {
    fn sample(&mut self, time: f32) -> Option<(ViewportPoint, bool)> {
        let mut point = self.point;
        if let Some(released_at) = self.released_at {
            let remaining = (1. - (time - released_at) / RETURN_SECONDS).clamp(0., 1.);
            let weight = remaining * remaining;
            point.x *= weight;
            point.y *= weight;
            if remaining == 0. {
                self.point = ViewportPoint::default();
                self.released_at = None;
            }
        }
        let active = self.dragging || self.released_at.is_some();
        let sample = (point, active);
        if self.sampled == Some(sample) {
            return None;
        }
        self.sampled = Some(sample);
        Some(sample)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cursor_preview_return_can_be_interrupted_without_a_late_release() {
        let mut p = CursorPointer {
            point: ViewportPoint { x: 1., y: -1. },
            released_at: Some(0.),
            ..Default::default()
        };
        let (point, active) = p.sample(0.09).unwrap();
        assert!(active);
        assert_eq!((point.x, point.y), (0.25, -0.25));
        p.dragging = true;
        p.released_at = None;
        p.point = ViewportPoint::default();
        assert!(p.sample(0.12).unwrap().1);
        assert!(p.sample(0.19).is_none());
        p.dragging = false;
        p.released_at = Some(0.20);
        assert!(!p.sample(0.4).unwrap().1);
        assert!(p.sample(0.5).is_none());
    }
}
