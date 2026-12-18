//! Per-document navigation addressed by runtime viewport identity.
use super::*;

impl Editor {
    pub fn viewport_state(
        &self,
        document: DocumentId,
        viewport: crate::ViewportId,
    ) -> Option<crate::ViewportState> {
        self.entry(document).ok()?.viewport_state(viewport)
    }
    pub(crate) fn ensure_viewport_states(&mut self, viewport: crate::ViewportId) {
        for entry in &mut self.documents {
            entry.ensure_viewport_state(viewport);
        }
    }
    pub(crate) fn invalidate_viewport_state(&mut self, viewport: crate::ViewportId) {
        for entry in &mut self.documents {
            if let Some(session) = entry.session_mut() {
                if let Some(state) = session.views.get_mut(&viewport) {
                    state.revision += 1;
                }
            }
        }
    }
    pub fn viewport_view(&self, binding: crate::ViewportBinding) -> Option<ViewState> {
        self.viewport_binding_valid(binding)
            .then(|| {
                self.viewport_state(binding.document, binding.viewport)
                    .map(|state| state.view)
            })
            .flatten()
    }
    pub fn set_viewport_display(
        &mut self,
        binding: crate::ViewportBinding,
        display: crate::ViewportDisplayOptions,
    ) {
        if self.viewport_binding_valid(binding) {
            let session = self.active_session_mut().unwrap();
            let state = session.views.entry(binding.viewport).or_default();
            let onion_skin_changed = state.display.onion_skin != display.onion_skin;
            state.display = display;
            if binding.kind == crate::ViewportKind::Animation && onion_skin_changed {
                session.animation.playback.refresh_target();
            }
        }
    }
    pub fn ensure_viewport_navigable(&self, binding: crate::ViewportBinding) -> Result<()> {
        ensure!(
            self.viewport_binding_valid(binding),
            "Viewport binding changed"
        );
        ensure!(!self.gesture_active(), "A Modeling gesture is active");
        ensure!(
            self.pose_drag
                .as_ref()
                .is_none_or(|drag| drag.owner.binding != binding),
            "Finish the pose gesture before navigating this viewport"
        );
        Ok(())
    }
    fn navigate_viewport(
        &mut self,
        binding: crate::ViewportBinding,
        update: impl FnOnce(&mut crate::ViewportState, crate::ViewportMetrics),
    ) -> Result<()> {
        self.ensure_viewport_navigable(binding)?;
        let metrics = self.viewport_metrics(binding.viewport).unwrap();
        let session = self.entry_mut(binding.document)?.session_mut().unwrap();
        update(session.view_state_mut(binding.viewport), metrics);
        if binding.kind == crate::ViewportKind::Modeling {
            session.modeling.active_viewport = Some(binding.viewport);
        }
        Ok(())
    }
    pub fn zoom_viewport(
        &mut self,
        binding: crate::ViewportBinding,
        delta: f32,
        focus: Option<crate::ViewportPoint>,
    ) -> Result<()> {
        self.navigate_viewport(binding, |state, metrics| {
            state.set_zoom(state.view.zoom + delta, focus, metrics)
        })
    }
    pub fn set_viewport_zoom(
        &mut self,
        binding: crate::ViewportBinding,
        zoom: f32,
        focus: Option<crate::ViewportPoint>,
    ) -> Result<()> {
        self.navigate_viewport(binding, |state, metrics| {
            state.set_zoom(zoom, focus, metrics)
        })
    }
    pub fn pan_viewport(
        &mut self,
        binding: crate::ViewportBinding,
        delta: crate::ViewportPoint,
    ) -> Result<()> {
        self.navigate_viewport(binding, |state, _| state.pan(delta))
    }
    pub fn reset_viewport(&mut self, binding: crate::ViewportBinding) -> Result<()> {
        self.navigate_viewport(binding, |state, _| state.reset())
    }
    pub fn fit_viewport(&mut self, binding: crate::ViewportBinding) -> Result<()> {
        self.ensure_viewport_navigable(binding)?;
        let metrics = self.viewport_metrics(binding.viewport).unwrap();
        if metrics.visible() {
            let session = self.entry_mut(binding.document)?.session_mut().unwrap();
            session.fit_view(binding.viewport, metrics)?;
            if binding.kind == crate::ViewportKind::Modeling {
                session.modeling.active_viewport = Some(binding.viewport);
            }
        }
        Ok(())
    }
    pub fn zoom_at(&mut self, delta: f32, focus: Option<crate::ViewportPoint>) {
        if let Some(binding) = self.primary_viewport_binding() {
            let _ = self.zoom_viewport(binding, delta, focus);
        }
    }
    pub fn zoom_by(&mut self, delta: f32) {
        self.zoom_at(delta, None);
    }
    pub fn set_zoom_at(&mut self, zoom: f32, focus: Option<crate::ViewportPoint>) {
        if let Some(binding) = self.primary_viewport_binding() {
            let _ = self.set_viewport_zoom(binding, zoom, focus);
        }
    }
    pub fn reset_view(&mut self) {
        if let Some(binding) = self.primary_viewport_binding() {
            let _ = self.reset_viewport(binding);
        }
    }
    pub fn fit_view(&mut self) {
        if let Some(binding) = self.primary_viewport_binding() {
            let _ = self.fit_viewport(binding);
        }
    }
    pub(crate) fn invalidate_primary_presentation(&mut self) {
        self.cancel_gesture();
        self.invalidate_preview();
        self.invalidate_animation();
    }
    pub fn invalidate_preview(&mut self) {
        for viewport in self.viewport_ids() {
            if let Some(state) = self.viewport_presentation_mut(viewport) {
                state.invalidate();
            }
        }
    }
    pub fn set_canvas_metrics(&mut self, metrics: crate::ViewportMetrics) {
        if let Some(viewport) = self.primary_viewport_id() {
            self.set_viewport_metrics(viewport, metrics);
        }
    }
    pub fn canvas_metrics(&self) -> crate::ViewportMetrics {
        self.primary_viewport_id()
            .and_then(|viewport| self.viewport_metrics(viewport))
            .unwrap_or_default()
    }
    pub fn pan_by(&mut self, delta: crate::ViewportPoint) {
        if let Some(binding) = self.primary_viewport_binding() {
            let _ = self.pan_viewport(binding, delta);
        }
    }
}
