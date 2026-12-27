//! Per-instance GPU state and the window's shared content/render executors.
use crate::*;
use zipzi_editor_core::{ViewportId, ViewportKind};

pub(super) struct PresentationHost {
    #[cfg(target_os = "macos")]
    pub(crate) layer_probe: Option<crate::viewports::latency::Probe>,
    pub(crate) focused_viewport: Option<zipzi_editor_core::ViewportId>,
    pub(crate) frozen_frames: std::collections::HashMap<
        zipzi_editor_core::DocumentId,
        std::collections::HashMap<zipzi_editor_core::ViewportId, presentation::ViewportFrames>,
    >,
    pub(crate) viewport_slots: [zipzi_editor_core::ViewportId; 2],
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) viewport_scene: Option<viewports::ViewportScene>,
    pub(crate) viewport_frames:
        std::collections::HashMap<zipzi_editor_core::ViewportId, presentation::ViewportFrames>,
    pub(crate) pending_commit: Option<zipzi_editor_core::AnimationViewportIdentity>,
    pub(crate) animation_content: Option<animation::AnimationEvaluated>,
    pub(crate) animation_worker: Option<animation::AnimationWorker>,
    pub(crate) _animation_results: Option<Task<()>>,
    pub(crate) animation_anchor: Option<(std::time::Instant, f64)>,
    pub(crate) animation_clock_running: bool,
    pub(crate) requests: Option<preview::RequestSender>,
    pub(crate) gpu_device: Option<preview::Device>,
    pub(crate) _frames: Option<Task<()>>,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) ready_previews:
        Option<worker_queue::MailboxDrain<Option<zipzi_editor_core::ViewportId>, preview::Frame>>,
}

impl Default for PresentationHost {
    fn default() -> Self {
        Self {
            #[cfg(target_os = "macos")]
            layer_probe: None,
            focused_viewport: None,
            frozen_frames: Default::default(),
            viewport_slots: std::array::from_fn(|_| ViewportId::new()),
            #[cfg(any(test, feature = "test-support"))]
            viewport_scene: None,
            viewport_frames: Default::default(),
            pending_commit: None,
            animation_content: None,
            animation_worker: None,
            _animation_results: None,
            animation_anchor: None,
            animation_clock_running: false,
            requests: None,
            gpu_device: None,
            _frames: None,
            #[cfg(any(target_os = "macos", target_os = "windows"))]
            ready_previews: None,
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct ViewportFrames {
    pub modeling: Option<preview::Presented>,
    pub animation: Option<animation::Presented>,
    pub error: Option<String>,
    pub stats: (u64, u64, u64),
}
impl EditorView {
    pub(crate) fn focused_viewport_id(&self, window: &Window, cx: &App) -> Option<ViewportId> {
        let surfaces = self
            .dock
            .as_ref()
            .map(|dock| dock.viewport_surfaces().cloned().collect::<Vec<_>>())
            .unwrap_or_default();
        #[cfg(any(test, feature = "test-support"))]
        let surfaces = {
            let mut surfaces = surfaces;
            if let Some(scene) = &self.presentation.viewport_scene {
                surfaces.extend(scene.surfaces.iter().cloned());
            }
            surfaces
        };
        surfaces.into_iter().find_map(|surface| {
            let surface = surface.read(cx);
            (surface.focus.is_focused(window)
                && self.editor.viewport_binding(surface.viewport).is_some())
            .then_some(surface.viewport)
        })
    }

    pub(crate) fn viewport_surface(
        &self,
        viewport: ViewportId,
        cx: &App,
    ) -> Option<Entity<viewports::ViewportSurface>> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(scene) = &self.presentation.viewport_scene {
            if let Some(surface) = scene
                .surfaces
                .iter()
                .find(|surface| surface.read(cx).viewport == viewport)
            {
                return Some(surface.clone());
            }
        }
        self.dock
            .as_ref()?
            .viewport_surfaces()
            .find(|surface| surface.read(cx).viewport == viewport)
            .cloned()
    }
    pub(crate) fn viewport_displayed(
        &self,
        viewport: ViewportId,
        window: &Window,
        cx: &App,
    ) -> bool {
        if !window.is_visible() {
            return false;
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(scene) = &self.presentation.viewport_scene {
            return scene.instances.contains(&viewport);
        }
        self.dock
            .as_ref()
            .is_some_and(|dock| dock.visible_viewports(cx).contains(&viewport))
    }
    pub(crate) fn modeling_frame_for(&self, viewport: ViewportId) -> Option<&preview::Presented> {
        self.presentation
            .viewport_frames
            .get(&viewport)?
            .modeling
            .as_ref()
            .filter(|frame| {
                self.editor.active_id() == Some(frame.canvas.version.binding.document)
                    && (self.editor.is_busy()
                        || self
                            .editor
                            .viewport_binding_valid(frame.canvas.version.binding))
            })
    }
    pub(crate) fn animation_frame_for(
        &self,
        viewport: ViewportId,
    ) -> Option<&animation::Presented> {
        self.presentation
            .viewport_frames
            .get(&viewport)?
            .animation
            .as_ref()
            .filter(|frame| {
                self.editor.active_id() == Some(frame.state.identity.document)
                    && (self.editor.is_busy()
                        || self
                            .editor
                            .can_display_animation_viewport(frame.state.viewport))
            })
    }
    pub(crate) fn modeling_frame(&self) -> Option<&preview::Presented> {
        self.modeling_frame_for(self.editor.primary_viewport_id()?)
    }
    pub(crate) fn animation_frame(&self) -> Option<&animation::Presented> {
        self.animation_frame_for(self.editor.primary_viewport_id()?)
    }
    pub(crate) fn viewport_error(&self, viewport: ViewportId) -> Option<&String> {
        self.presentation
            .viewport_frames
            .get(&viewport)?
            .error
            .as_ref()
    }
    pub(crate) fn render_error(&self) -> Option<String> {
        self.editor
            .primary_viewport_id()
            .and_then(|id| self.viewport_error(id))
            .cloned()
    }
    pub(crate) fn reset_viewport_images(&mut self) {
        self.presentation.viewport_frames.clear();
        self.presentation.animation_content = None;
    }

    pub(crate) fn connect_preview(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.presentation.pending_commit = None;
        self.presentation._frames = None;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        {
            self.presentation.ready_previews = None;
        }
        self.presentation.requests = None;
        self.reset_viewport_images();
        self.editor.invalidate_animation();
        self.presentation.frozen_frames.clear();
        self.editor.invalidate_preview();
        #[cfg(any(test, feature = "test-support"))]
        if cx.is_test() {
            // Logic tests deliver frames manually. Native acceptance windows
            // provide a real Metal context and must run the preview worker.
            #[cfg(target_os = "macos")]
            if window.metal_context().is_none() {
                return;
            }
            #[cfg(not(target_os = "macos"))]
            return;
        }
        let (requests, frames, device) = match preview::start(window) {
            Ok(connection) => connection,
            Err(error) => {
                for viewport in self.presentation.viewport_slots {
                    self.presentation
                        .viewport_frames
                        .entry(viewport)
                        .or_default()
                        .error = Some(error.to_string());
                }
                return;
            }
        };
        if self.presentation.animation_worker.is_none() {
            self.init_animation(cx);
        }
        #[cfg(target_os = "macos")]
        {
            self.presentation.layer_probe = crate::viewports::latency::Probe::start(window);
        }
        self.presentation.gpu_device = device;
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if !std::env::var("ZIPZI_PREVIEW_LATCH").is_ok_and(|value| value == "0") {
            self.presentation.ready_previews = Some(frames.drain_handle());
        }
        self.presentation._frames = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(frame) = frames.recv().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.receive_viewport_frame_in(frame, Some(window), cx)
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
        self.presentation.requests = Some(requests);
        self.redraw(cx);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn receive_viewport_frame(&mut self, frame: preview::Frame, cx: &mut Context<Self>) {
        self.receive_viewport_frame_in(frame, None, cx);
    }

    pub(crate) fn receive_viewport_frame_in(
        &mut self,
        frame: preview::Frame,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        self.apply_viewport_frame(frame, window, false, cx);
    }

    fn apply_viewport_frame(
        &mut self,
        mut frame: preview::Frame,
        window: Option<&mut Window>,
        rendering: bool,
        cx: &mut Context<Self>,
    ) {
        frame_trace::emit(frame.trace_id, "ui_received", &[]);
        let Some(binding) = frame.binding else {
            if let Err(error) = frame.image {
                for binding in self.editor.visible_viewport_bindings() {
                    self.presentation
                        .viewport_frames
                        .entry(binding.viewport)
                        .or_default()
                        .error = Some(error.clone());
                }
                workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
                self.notify_canvas(cx);
            }
            return;
        };
        if !self.editor.viewport_binding_valid(binding) {
            return;
        }
        if let Some(state) = frame.animation.take() {
            if self.presentation.pending_commit == Some(state.viewport) {
                self.presentation.pending_commit = None;
            }
            if state.viewport.binding != binding {
                return;
            }
            match frame.image {
                Ok(image) => {
                    if !self.editor.present_animation_canvas(
                        state.viewport,
                        state.snapshot.clone(),
                        state
                            .geometry
                            .clone()
                            .map(|geometry| (geometry, state.transform)),
                    ) {
                        frame_trace::emit(frame.trace_id, "rejected", &[]);
                        return;
                    }
                    let previous = self
                        .presentation
                        .viewport_frames
                        .entry(binding.viewport)
                        .or_default();
                    let changed = previous.animation.as_ref().is_none_or(|frame| {
                        !std::sync::Arc::ptr_eq(&frame.state.snapshot, &state.snapshot)
                    });
                    // A fresh physics sample can share an unchanged drawable pose.
                    // Keep the inspector live without rebuilding unrelated pose panels.
                    let physics_only = changed
                        && previous.animation.as_ref().is_some_and(|frame| {
                            frame
                                .state
                                .drawable_frame
                                .as_ref()
                                .zip(state.drawable_frame.as_ref())
                                .is_some_and(|(a, b)| std::sync::Arc::ptr_eq(a, b))
                                && frame.state.snapshot == state.snapshot
                        });
                    previous.animation = Some(animation::Presented { image, state });
                    previous.stats = frame.stats;
                    previous.error = None;
                    frame_trace::emit(frame.trace_id, "accepted", &[]);
                    #[cfg(target_os = "macos")]
                    self.probe_accepted_frame(binding, frame.trace_id, cx);
                    self.sync_animation_clock(cx);
                    workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
                    if changed && !physics_only {
                        self.notify_animation(cx);
                    } else {
                        // The rendering surface already owns this update. Reading
                        // it back through notify_viewport would borrow it twice.
                        if !rendering {
                            self.notify_viewport(binding.viewport, cx);
                        }
                        if physics_only && let Some(dock) = &self.dock {
                            dock.notify_displayed(&[zipzi_editor_core::PanelKind::Properties], cx);
                        }
                    }
                }
                Err(error) => {
                    if self.editor.accepts_animation_viewport_error(state.viewport) {
                        self.presentation
                            .viewport_frames
                            .entry(binding.viewport)
                            .or_default()
                            .error = Some(error);
                        workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
                        if !rendering {
                            self.notify_viewport(binding.viewport, cx);
                        }
                    }
                }
            }
            return;
        }
        let trace_id = frame.trace_id;
        if !self.install_modeling_frame(frame) {
            return;
        }
        #[cfg(target_os = "macos")]
        self.probe_accepted_frame(binding, trace_id, cx);
        self.sync_viewport_notice(cx);
        workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
        frame_trace::emit(trace_id, "preview_frame_refresh", &[]);
        self.notify_viewport(binding.viewport, cx);
        self.notify_adopted_pose_panels(binding, window, cx);
    }

    /// Adopt the new pose before updating dependent views. The inspector owns its
    /// active field while scrubbing; a canvas gesture needs the inspector synced too.
    pub(crate) fn refresh_modeling_pose_preview(
        &mut self,
        input: u64,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if !self.request_preview_for_input(input) {
            self.notify_canvas(cx);
            if self.editor.canvas_modeling_pose_preview() {
                self.notify_modeling_pose_panels(window, cx);
            }
        }
    }

    fn notify_adopted_pose_panels(
        &mut self,
        binding: zipzi_editor_core::ViewportBinding,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if self.editor.canvas_modeling_pose_preview()
            && self.editor.viewport_interaction_binding() == Some(binding)
        {
            self.notify_modeling_pose_panels(window, cx);
        }
    }

    fn notify_modeling_pose_panels(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) {
        use zipzi_editor_core::PanelKind;
        if let Some(dock) = &self.dock {
            let keyform = self
                .editor
                .document()
                .is_some_and(|doc| doc.previews_bone_keyform_values());
            if dock.displayed(PanelKind::Properties, cx) {
                let synced = window.is_some_and(|window| {
                    dock.properties.update(cx, |panel, cx| {
                        panel.sync_modeling_pose_in_place(
                            &self.editor,
                            &mut self.authoring.property_forms,
                            window,
                            cx,
                        )
                    })
                });
                if !synced {
                    App::notify(cx, dock.properties.entity_id());
                }
            }
            if keyform || self.editor.edit_target() == zipzi_editor_core::EditTarget::Setup {
                return;
            }
            for kind in [PanelKind::Keyforms, PanelKind::DrawOrder] {
                if dock.displayed(kind, cx) {
                    App::notify(cx, dock.document_panels[&kind].entity_id());
                }
            }
        }
    }

    fn install_modeling_frame(&mut self, frame: preview::Frame) -> bool {
        let Some(binding) = frame
            .binding
            .filter(|binding| self.editor.viewport_binding_valid(*binding))
        else {
            return false;
        };
        match frame.image {
            Ok(image) => {
                let Some(canvas) = frame.canvas else {
                    return false;
                };
                if canvas.version.binding != binding {
                    return false;
                }
                if !self.editor.present_frame(canvas.clone()) {
                    frame_trace::emit(frame.trace_id, "rejected", &[]);
                    return false;
                }
                let state = self
                    .presentation
                    .viewport_frames
                    .entry(binding.viewport)
                    .or_default();
                state.modeling = Some(preview::Presented { image, canvas });
                state.stats = frame.stats;
                state.error = None;
                frame_trace::emit(frame.trace_id, "accepted", &[]);
            }
            Err(error) => {
                if !self
                    .editor
                    .accepts_viewport_preview(binding, frame.revision)
                {
                    return false;
                }
                self.presentation
                    .viewport_frames
                    .entry(binding.viewport)
                    .or_default()
                    .error = Some(error);
            }
        }
        true
    }
    pub(crate) fn notify_viewport(&self, viewport: ViewportId, cx: &mut Context<Self>) {
        if let Some(dock) = &self.dock {
            for surface in dock.viewport_surfaces() {
                if surface.read(cx).viewport == viewport {
                    App::notify(cx, surface.entity_id());
                }
            }
        }
        #[cfg(any(test, feature = "test-support"))]
        if let Some(scene) = &self.presentation.viewport_scene {
            for surface in &scene.surfaces {
                if surface.read(cx).viewport == viewport {
                    App::notify(cx, surface.entity_id());
                }
            }
        }
    }
    /// Pose-only inputs may retain the current canvas when new modeling work
    /// has been enqueued successfully; navigation uses immediate invalidation.
    pub(crate) fn request_preview_for_input(&mut self, input: u64) -> bool {
        self.request_edit_preview(input, false, false)
    }

    pub(super) fn request_edit_preview(
        &mut self,
        input: u64,
        motion_commit: bool,
        playback: bool,
    ) -> bool {
        let mut requested = false;
        let mut failed = false;
        let bindings = self.editor.visible_viewport_bindings();
        for binding in bindings
            .iter()
            .copied()
            .filter(|binding| binding.kind == ViewportKind::Modeling)
        {
            let trace_id = frame_trace::next_id();
            frame_trace::emit(trace_id, "scene_begin", &[("input", input)]);
            let artwork = self.constraint_artwork();
            let preview = self.editor.preview_modeling_artwork(binding, artwork);
            frame_trace::emit(trace_id, "scene_end", &[]);
            match preview {
                Ok(Some(preview)) => {
                    let Some(canvas) = preview.canvas else {
                        continue;
                    };
                    let Some((width, height)) = canvas.transform.metrics.physical_size() else {
                        continue;
                    };
                    frame_trace::emit(
                        trace_id,
                        "request",
                        &[
                            ("revision", preview.revision),
                            ("width", width as u64),
                            ("height", height as u64),
                        ],
                    );
                    requested = true;
                    failed |= !self.send_viewport_request(preview::Request {
                        binding,
                        trace_id,
                        revision: preview.revision,
                        transform: canvas.transform,
                        canvas: Some(canvas),
                        animation: None,
                        scene: zipzi_editor_core::ViewportScene::Full(preview.scene),
                        target: preview::Target { width, height },
                    });
                }
                Ok(None) => {}
                Err(error) => {
                    failed = true;
                    self.presentation
                        .viewport_frames
                        .entry(binding.viewport)
                        .or_default()
                        .error = Some(error.to_string())
                }
            }
        }
        let animation_visible = bindings.iter().any(|binding| {
            binding.kind == ViewportKind::Animation
                && self
                    .editor
                    .viewport_metrics(binding.viewport)
                    .is_some_and(|metrics| metrics.visible())
        });
        if animation_visible {
            let direct = self.editor.animation_request().is_some_and(|mut request| {
                if playback {
                    self.editor.configure_playback_capture(&mut request);
                }
                self.queue_animation(request, input, motion_commit)
            });
            if !direct
                && let Some(content) = self
                    .presentation
                    .animation_content
                    .clone()
                    .filter(|content| self.editor.animation_content_valid(content.identity))
            {
                self.render_animation(content, frame_trace::next_id());
            }
        } else if let Some(worker) = &mut self.presentation.animation_worker {
            if worker.suspend() {
                // The cancelled request must not suppress its replacement when
                // a hidden viewport returns before any content was delivered.
                self.editor.invalidate_animation_requests();
                self.presentation.animation_content = None;
            }
        }
        requested && !failed
    }
    pub(crate) fn send_viewport_request(&mut self, request: preview::Request) -> bool {
        let binding = request.binding;
        if self
            .presentation
            .requests
            .as_ref()
            .is_none_or(|requests| requests.send(request).is_err())
        {
            self.presentation
                .viewport_frames
                .entry(binding.viewport)
                .or_default()
                .error = Some(t!("editor.preview_stopped").into_owned());
            return false;
        }
        true
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn take_ready_preview(&self, viewport: ViewportId) -> Option<preview::Frame> {
        if !self.editor.viewport_binding(viewport).is_some_and(|b| {
            b.kind == ViewportKind::Modeling
                || self.presentation.pending_commit.is_some_and(|commit| {
                    commit.binding == b && self.editor.accepts_animation(commit.content)
                })
                || self
                    .editor
                    .animation()
                    .is_some_and(|a| a.previewing_physics_property())
        }) {
            return None;
        }
        self.presentation
            .ready_previews
            .as_ref()?
            .try_take(Some(viewport))
    }

    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn latch_ready_preview(
        &mut self,
        frame: preview::Frame,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        let binding = frame.binding;
        frame_trace::emit(frame.trace_id, "preview_latched", &[]);
        // A physics sample or commit can finish during the window draw.
        // Apply the normal identity and geometry checks before deriving the
        // viewport image and overlay together. Never wait for a result.
        if frame.animation.is_some() {
            self.apply_viewport_frame(frame, window, true, cx);
            return;
        }
        frame_trace::emit(frame.trace_id, "ui_received", &[]);
        #[cfg(target_os = "macos")]
        let trace_id = frame.trace_id;
        if self.install_modeling_frame(frame) {
            #[cfg(target_os = "macos")]
            if let Some(binding) = binding {
                self.probe_accepted_frame(binding, trace_id, cx);
            }
            // This viewport is already rendering the adopted pose. Async
            // delivery still notifies when a result arrives after this point.
            self.sync_viewport_notice(cx);
            workspace::status_bar::StatusBar::sync(&self.feedback.bar, self, cx);
            if let Some(binding) = binding {
                self.notify_adopted_pose_panels(binding, window, cx);
            }
        }
    }
}
