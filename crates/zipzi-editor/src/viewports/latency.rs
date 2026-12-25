//! An opt-in child surface for captured single-viewport drags. GPUI keeps
//! painting underneath and owns all input, idle frames and final commits.
//! The separate automatic benchmark can also pin the layer for profiling.
use super::*;
use ::metal::{CommandQueue, Device, MetalLayer, Texture};
use anyhow::{Context as _, Result};
use block2::RcBlock;
use objc2::{
    msg_send,
    runtime::{AnyObject, Bool},
};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    cell::{Cell, RefCell},
    ptr::NonNull,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use zipzi_editor_core::{ViewportId, ViewportInteractionKind, ViewportInteractionToken};
use zipzi_editor_render::{
    MetalOverlayRenderer, OverlayViewport,
    canvas_overlay::{CanvasDrawList, CanvasOptions, CanvasOverlayCache},
};

type Shared = Arc<(Mutex<Queue>, Condvar)>;
#[derive(Default)]
struct Queue {
    latest: Option<Packet>,
    control: Option<ControlKind>,
    frozen: Option<Packet>,
    pinned: bool,
    outstanding: Vec<(u64, Instant)>,
    phase: Option<DisplayPhase>,
    sequence: u64,
    target: Option<MetalLayer>,
    covered: Option<Arc<AtomicBool>>,
    closed: bool,
    layout: u64,
}

#[derive(Clone, Copy)]
enum ControlKind {
    Solid,
    Frozen,
}

/// Feed the control directly at the benchmark tick. No editor mutation or
/// synthetic "published" event, so it cannot be scored as a live preview.
#[cfg(feature = "benchmark")]
#[derive(Clone)]
pub(crate) struct Control(Shared, std::rc::Rc<Cell<u64>>);

#[cfg(feature = "benchmark")]
impl Control {
    pub(crate) fn tick(&self, input: u64) {
        let (lock, wake) = &*self.0;
        let mut state = lock.lock().unwrap();
        if let Some(mut packet) = state.frozen.clone() {
            self.1.set(input);
            state.pinned = true;
            packet.id = input;
            frame_trace::emit(input, "layer_control", &[]);
            state.offer(packet);
            wake.notify_one();
        }
    }
}

// Estimate phase from actual presentations on this layer, in the same
// QuartzCore time domain as frame_trace::now_ns. A missed refresh, a rate
// change or an old sample disables prediction until cadence is stable again.
#[derive(Default)]
struct DisplayPhase {
    last: u64,
    interval: u64,
    stable: bool,
}

impl DisplayPhase {
    fn observe(&mut self, stamp: u64) {
        if stamp <= self.last {
            return;
        }
        let step = stamp - self.last;
        self.stable =
            (4_000_000..=20_000_000).contains(&step) && step.abs_diff(self.interval) < step / 16;
        self.last = stamp;
        self.interval = step;
    }

    // With two queued drawables we can take a fresher absolute pose in
    // this refresh slot. Leave at least 3 ms for encoding and GPU work.
    fn slack(&self, now: u64, in_flight: usize) -> Option<Duration> {
        if !self.stable || in_flight < 2 {
            return None;
        }
        let age = now.checked_sub(self.last)?;
        if age > self.interval * 2 {
            return None;
        }
        let remaining = self.interval - age % self.interval;
        let nanos = remaining.checked_sub(3_000_000)?.min(3_000_000);
        (nanos >= 300_000).then(|| Duration::from_nanos(nanos))
    }
}

impl Queue {
    fn drawable_finished(&mut self, layout: u64, id: u64, time: f64) {
        // Stale completions can race a resize, release or a new capture.
        if self.layout != layout || self.closed {
            return;
        }
        let Some(slot) = self
            .outstanding
            .iter()
            .position(|(ticket, _)| *ticket == id)
        else {
            return;
        };
        self.outstanding.remove(slot);
        if time.is_finite()
            && time > 0.
            && let Some(phase) = &mut self.phase
        {
            phase.observe((time * 1e9) as u64);
        }
        if time > 0.
            && let Some(active) = &self.covered
        {
            active.store(true, Ordering::SeqCst);
        }
    }

    fn end_coverage(&mut self) {
        self.phase = None;
        if let Some(active) = self.covered.take() {
            active.store(false, Ordering::SeqCst);
        }
    }

    fn offer(&mut self, packet: Packet) {
        let id = packet.id;
        let texture = packet.model.as_ref() as *const ::metal::TextureRef as u64;
        if let Some(old) = self.latest.replace(packet) {
            frame_trace::emit(old.id, "layer_coalesced", &[("replacement", id)]);
        }
        frame_trace::emit(id, "layer_ready", &[("texture", texture)]);
    }
}

#[derive(Clone)]
struct Packet {
    id: u64,
    solid: bool,
    layout: u64,
    viewport: OverlayViewport,
    model: Texture,
    handles: Arc<CanvasDrawList>,
    background: [f32; 4],
}

struct Handoff {
    start: Instant,
    receipt: Option<(u64, Arc<gpui_apple::metal_renderer::SurfacePresentation>)>,
}

pub(crate) struct Probe {
    device: Device,
    layer: RefCell<MetalLayer>,
    interactive: bool,
    coverage: Option<Arc<AtomicBool>>,
    capture: Cell<Option<ViewportInteractionToken>>,
    handoff: RefCell<Option<Handoff>>,
    last_modeling: Cell<Option<(u64, u64)>>,
    shared: Shared,
    bounds: Cell<Option<(ViewportId, Bounds<Pixels>, f32)>>,
    cache: RefCell<CanvasOverlayCache>,
    control_input: std::rc::Rc<Cell<u64>>,
}

// Layer placement and lifetime are owned exclusively by the window thread.
fn object(layer: &MetalLayer) -> &AnyObject {
    // SAFETY: MetalLayerRef is the borrowed Objective-C CAMetalLayer instance.
    unsafe { &*(layer.as_ref() as *const ::metal::MetalLayerRef as *const AnyObject) }
}

impl Probe {
    pub(super) fn drag_enabled() -> bool {
        static DRAG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *DRAG.get_or_init(|| std::env::var("ZIPZI_DRAG_LAYER").as_deref() == Ok("1"))
    }

    pub(crate) fn start(window: &Window) -> Option<Self> {
        let benchmark = cfg!(feature = "benchmark")
            && frame_trace::enabled()
            && std::env::var("ZIPZI_WINDOW_BENCH").as_deref() == Ok("1")
            && std::env::var("ZIPZI_LAYER_PROBE").as_deref() == Ok("1");
        if !benchmark && !Self::drag_enabled() {
            return None;
        }
        match Self::attach(window, !benchmark) {
            Ok(probe) => Some(probe),
            Err(error) => {
                eprintln!("Metal layer probe disabled: {error:#}");
                None
            }
        }
    }

    #[cfg(feature = "benchmark")]
    pub(crate) fn control(&self) -> Option<Control> {
        self.shared
            .0
            .lock()
            .unwrap()
            .control
            .map(|_| Control(self.shared.clone(), self.control_input.clone()))
    }

    /// Paint a matching marker into the base GPUI frame at its normal cadence.
    /// Preserve the live scene under the marker and never force a draw.
    pub(super) fn paint_control(&self, bounds: Bounds<Pixels>, window: &mut Window) {
        let id = self.control_input.get();
        if id == 0 {
            return;
        }
        let patch = Bounds::new(bounds.origin, size(px(12.), px(12.)));
        window.paint_quad(fill(patch, rgb(((id & 255) as u32) << 16 | 0x264d)));
        frame_trace::emit(id, "window_control_paint", &[]);
    }

    fn target(device: &Device, interactive: bool) -> MetalLayer {
        let layer = MetalLayer::new();
        layer.set_device(device);
        layer.set_pixel_format(::metal::MTLPixelFormat::BGRA8Unorm);
        // A separate experiment allows immediate presentation of the newest
        // drawable. Keep synchronized presentation as the default.
        static IMMEDIATE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        let immediate = interactive
            && *IMMEDIATE
                .get_or_init(|| std::env::var("ZIPZI_DRAG_IMMEDIATE").as_deref() == Ok("1"));
        layer.set_display_sync_enabled(!immediate);
        layer.set_maximum_drawable_count(3);
        layer.set_presents_with_transaction(false);
        // A newly attached target is transparent until the first drawable.
        layer.set_opaque(!interactive);
        layer
    }

    fn attach(window: &Window, interactive: bool) -> Result<Self> {
        let RawWindowHandle::AppKit(handle) = HasWindowHandle::window_handle(window)
            .map_err(|e| anyhow::anyhow!("{e}"))?
            .as_raw()
        else {
            anyhow::bail!("missing AppKit view")
        };
        let gpu = window
            .metal_context()
            .context("missing shared Metal device")?;
        let layer = Self::target(&gpu.device, interactive);
        let shared = Shared::default();
        if !interactive {
            let mut state = shared.0.lock().unwrap();
            state.target = Some(layer.clone());
            state.control = match std::env::var("ZIPZI_LAYER_CONTROL").as_deref() {
                Ok("solid") => Some(ControlKind::Solid),
                Ok("frozen") => Some(ControlKind::Frozen),
                _ => None,
            };
        }
        let coverage = (interactive
            && std::env::var("ZIPZI_COALESCE_WINDOW").as_deref() == Ok("1"))
        .then(|| {
            let active = Arc::new(AtomicBool::new(false));
            window.observe_external_surface(&active);
            active
        });
        let probe = Self {
            coverage,
            device: gpu.device.clone(),
            layer: RefCell::new(layer),
            interactive,
            capture: Cell::new(None),
            handoff: RefCell::new(None),
            last_modeling: Cell::new(None),
            shared: shared.clone(),
            bounds: Cell::new(None),
            cache: Default::default(),
            control_input: Default::default(),
        };
        // SAFETY: NSView from this live Window owns its backing layer. AppKit
        // geometry changes and attachment run on the window's main thread.
        unsafe {
            let view = handle.ns_view.cast::<AnyObject>().as_ref();
            let parent: *mut AnyObject = msg_send![view, layer];
            anyhow::ensure!(!parent.is_null(), "missing backing layer");
            let layer = probe.layer.borrow();
            let child = object(&layer);
            let _: () = msg_send![child, setHidden: Bool::YES];
            let _: () = msg_send![parent, addSublayer: child];
        }
        let limit = match std::env::var("ZIPZI_LAYER_INFLIGHT").as_deref() {
            Ok("1") => 1,
            Ok("2") => 2,
            _ => 3,
        };
        frame_trace::emit(
            frame_trace::next_id(),
            "viewport_layer_config",
            &[("limit", limit as u64), ("interactive", interactive as u64)],
        );
        std::thread::Builder::new()
            .name("zipzi-layer-probe".into())
            .spawn(move || {
                crate::worker::configure(1);
                let result = objc2::rc::autoreleasepool(|_| Renderer::new(gpu.device, gpu.queue));
                match result {
                    Ok(mut renderer) => renderer.run(shared, limit),
                    Err(error) => {
                        shared.0.lock().unwrap().closed = true;
                        eprintln!("Metal layer unavailable: {error:#}");
                    }
                }
            })?;
        Ok(probe)
    }

    fn eligible(owner: &EditorView) -> Option<ViewportInteractionToken> {
        let editor = &owner.editor;
        let token = editor.current_viewport_interaction()?;
        if owner.modal
            || editor.is_busy()
            || editor.manual_active()
            || owner.authoring.mesh_generation.is_some()
            || editor.active_tool() != zipzi_editor_core::ToolId::Select
            || !matches!(
                token.kind,
                ViewportInteractionKind::Pose | ViewportInteractionKind::Modeling
            )
            || editor.visible_viewport_bindings().as_slice() != [token.binding]
            || editor.viewport_isolated(token.binding)
            || !editor.viewport_interaction_valid(token)
        {
            return None;
        }
        Some(token)
    }

    // A release may reach the UI while an older window drawable is
    // still queued. Keep the child over it until the committed texture
    // has been presented by the window, or an explicit barrier cancels it.
    pub(super) fn finish_drag(
        &self,
        token: Option<ViewportInteractionToken>,
        window: &Window,
        cx: &Context<EditorView>,
    ) {
        let Some(token) = token.filter(|t| Some(*t) == self.capture.get()) else {
            return;
        };
        self.shared.0.lock().unwrap().end_coverage();
        self.shared.1.notify_one();
        self.handoff.replace(Some(Handoff {
            start: Instant::now(),
            receipt: None,
        }));
        Self::poll_handoff(cx.weak_entity(), token, window);
    }

    // If the last move has already arrived there may be no new preview
    // after Up. Watch that exact accepted texture on the next window paint.
    // Otherwise the in-flight result will install the receipt in submit().
    pub(super) fn watch_current_mesh(
        &self,
        owner: &EditorView,
        binding: zipzi_editor_core::ViewportBinding,
    ) -> bool {
        let Some((request, id)) = self.last_modeling.get() else {
            return false;
        };
        let Some(frame) = owner.modeling_frame_for(binding.viewport) else {
            return false;
        };
        if frame.canvas.version.binding != binding
            || frame.canvas.version.request != request
            || !owner.editor.accepts_viewport_preview(binding, request)
        {
            return false;
        }
        self.watch_commit(id, &frame.image)
    }

    fn watch_commit(&self, id: u64, texture: &Texture) -> bool {
        let mut pending = self.handoff.borrow_mut();
        let Some(handoff) = pending.as_mut() else {
            return false;
        };
        handoff.receipt = Some((
            id,
            gpui_apple::metal_renderer::SurfacePresentation::watch(texture),
        ));
        frame_trace::emit(id, "drag_commit_texture", &[]);
        true
    }

    fn poll_handoff(
        view: WeakEntity<EditorView>,
        token: ViewportInteractionToken,
        window: &Window,
    ) {
        window.on_next_frame(move |window, cx| {
            let blocked = !window.is_window_active()
                || !window.is_visible()
                || window.has_active_dialog(cx)
                || window.has_active_sheet(cx);
            let Some(owner) = view.upgrade() else {
                return;
            };
            let state = owner.read(cx);
            let Some(probe) = &state.presentation.layer_probe else {
                return;
            };
            if probe.capture.get() != Some(token) {
                return;
            }
            if blocked || !probe.may_handoff(state, token) {
                probe.retire();
                return;
            }
            let complete = probe.handoff.borrow().as_ref().is_some_and(|next| {
                if let Some((id, receipt)) = &next.receipt
                    && receipt.presented()
                {
                    frame_trace::emit(*id, "drag_window_ready", &[]);
                    true
                } else if next.start.elapsed() >= Duration::from_millis(180) {
                    frame_trace::emit(frame_trace::next_id(), "drag_handoff_timeout", &[]);
                    true
                } else {
                    false
                }
            });
            if complete {
                probe.retire();
            } else {
                Self::poll_handoff(view, token, window);
            }
        });
    }

    fn may_handoff(&self, owner: &EditorView, token: ViewportInteractionToken) -> bool {
        self.handoff.borrow().is_some()
            && !owner.modal
            && !owner.editor.is_busy()
            && owner.editor.current_viewport_interaction().is_none()
            && owner.editor.visible_viewport_bindings().as_slice() == [token.binding]
            && !owner.editor.viewport_isolated(token.binding)
    }

    pub(crate) fn check_capture(&self, owner: &EditorView) {
        if self.interactive
            && let Some(token) = self.capture.get()
            && !self.may_handoff(owner, token)
            && Some(token) != Self::eligible(owner)
        {
            self.retire();
        }
    }

    fn retire(&self) {
        if !self.interactive || self.capture.take().is_none() {
            return;
        }
        self.handoff.take();
        self.last_modeling.take();
        self.bounds.set(None);
        let mut state = self.shared.0.lock().unwrap();
        state.layout += 1;
        state.latest = None;
        state.end_coverage();
        state.target = None;
        state.outstanding.clear();
        self.shared.1.notify_one();
        drop(state);
        // SAFETY: Only the UI thread changes the layer tree.
        let layer = self.layer.borrow();
        unsafe {
            let _: () = msg_send![object(&layer), setHidden: Bool::YES];
            layer.remove_all_animations();
        }
        frame_trace::emit(frame_trace::next_id(), "drag_layer_end", &[]);
    }

    fn begin(&self, token: ViewportInteractionToken) -> bool {
        self.retire();
        let fresh = Self::target(&self.device, true);
        // Each capture has its own target. A drawable still queued on the
        // previous one cannot cover a later gesture or another document.
        let mut current = self.layer.borrow_mut();
        // SAFETY: Both layers are retained here. AppKit owns the parent.
        unsafe {
            let parent: *mut AnyObject = msg_send![object(&current), superlayer];
            if parent.is_null() {
                return false;
            }
            let _: () = msg_send![object(&fresh), setHidden: Bool::YES];
            let _: () = msg_send![parent, addSublayer: object(&fresh)];
            let _: () = msg_send![object(&current), removeFromSuperlayer];
        }
        {
            let mut queue = self.shared.0.lock().unwrap();
            queue.target = Some(fresh.clone());
            queue.covered = self.coverage.clone();
            queue.phase = (std::env::var("ZIPZI_DISPLAY_PHASE").as_deref() == Ok("1"))
                .then(DisplayPhase::default);
        }
        *current = fresh;
        self.capture.set(Some(token));
        frame_trace::emit(frame_trace::next_id(), "drag_layer_begin", &[]);
        true
    }

    pub(super) fn layout(
        &self,
        owner: &EditorView,
        surface: &ViewportSurface,
        bounds: Bounds<Pixels>,
        scale: f32,
        blocked: bool,
    ) {
        let id = surface.viewport;
        let next = Some((id, bounds, scale));
        if self.interactive {
            if let Some(token) = self.capture.get()
                && self.may_handoff(owner, token)
            {
                if blocked
                    || self.bounds.get() != next
                    || surface.display_options(&owner.editor).transparency_grid
                {
                    self.retire();
                }
                return;
            }
            let Some(token) = Self::eligible(owner).filter(|token| {
                Some(*token) == surface.interaction
                    && token.binding.viewport == id
                    && !blocked
                    && scale > 0.
                    && !bounds.is_empty()
                    && !surface.display_options(&owner.editor).transparency_grid
                    && !self.shared.0.lock().unwrap().closed
            }) else {
                self.retire();
                return;
            };
            if (self.capture.get() != Some(token) || self.bounds.get() != next)
                && !self.begin(token)
            {
                return;
            }
        }
        if self.bounds.replace(next) == next {
            return;
        }
        self.control_input.set(0);
        let mut state = self.shared.0.lock().unwrap();
        state.layout += 1;
        state.latest = None;
        state.frozen = None;
        state.pinned = false;
        drop(state);
        let layer = self.layer.borrow();
        let child = object(&layer);
        // SAFETY: CALayer geometry is in its parent's point coordinate system.
        // Read its orientation rather than assuming a flipped AppKit view.
        unsafe {
            let parent: *mut AnyObject = msg_send![child, superlayer];
            if parent.is_null() || scale <= 0. || bounds.is_empty() {
                let _: () = msg_send![child, setHidden: Bool::YES];
                return;
            }
            let parent_bounds: CGRect = msg_send![parent, bounds];
            let flipped: Bool = msg_send![parent, isGeometryFlipped];
            let y = if flipped.as_bool() {
                bounds.origin.y.as_f32() as f64
            } else {
                parent_bounds.size.height - bounds.bottom().as_f32() as f64
            };
            let frame = CGRect::new(
                CGPoint::new(bounds.origin.x.as_f32() as f64, y),
                CGSize::new(
                    bounds.size.width.as_f32() as f64,
                    bounds.size.height.as_f32() as f64,
                ),
            );
            let _: () = msg_send![child, setFrame: frame];
            layer.set_contents_scale(scale as f64);
            let mut size = layer.drawable_size();
            size.width = (frame.size.width * scale as f64).round().max(1.);
            size.height = (frame.size.height * scale as f64).round().max(1.);
            layer.set_drawable_size(size);
            let _: () = msg_send![child, setHidden: Bool::NO];
            layer.remove_all_animations();
        }
    }

    fn submit(
        &self,
        owner: &EditorView,
        binding: zipzi_editor_core::ViewportBinding,
        id: u64,
        cx: &App,
    ) -> Result<()> {
        let Some((viewport, bounds, scale)) = self.bounds.get() else {
            return Ok(());
        };
        if binding.viewport != viewport || scale <= 0. || bounds.is_empty() {
            return Ok(());
        }
        let mut content = match binding.kind {
            zipzi_editor_core::ViewportKind::Animation => {
                ViewportSurface::animation_content(owner, viewport)
            }
            zipzi_editor_core::ViewportKind::Modeling => {
                ViewportSurface::modeling_content(owner, viewport)
            }
        };
        if self.interactive {
            anyhow::ensure!(content.error.is_none(), "preview failed");
            let display = owner
                .editor
                .viewport_state(binding.document, viewport)
                .map_or_else(Default::default, |state| state.display);
            if !display.origin_crosshair {
                content.overlay.origin_crosshair = None;
            }
            if crate::canvas_overlay::hide_mesh_edges() {
                content.overlay.lines.clear();
            }
        }
        let Some((model, metrics)) = content.image else {
            return Ok(());
        };
        let Some((w, h)) = metrics.physical_size() else {
            return Ok(());
        };
        if (model.width(), model.height()) != (w as u64, h as u64) || metrics.scale_factor != scale
        {
            return Ok(());
        }
        let palette = crate::canvas_overlay::Palette::new(cx.theme().is_dark())
            .with_handle_color(edit_target::handle_color(owner.editor.edit_target()))
            .with_object_colors(crate::theme::overlay_object_colors(cx));
        let handles = self.cache.borrow_mut().prepare(
            &content.overlay,
            [metrics.width, metrics.height],
            palette.canvas(),
            CanvasOptions {
                lines: true,
                markers: true,
            },
        )?;
        let color: gpui_kit::Rgba = crate::theme::viewport_background(cx).into();
        let (lock, wake) = &*self.shared;
        let mut queue = lock.lock().unwrap();
        // Trace IDs are zero outside benchmarks. The queue still needs
        // distinct tickets to retire one drawable per callback.
        if queue.closed {
            anyhow::bail!("renderer has stopped");
        }
        let id = if id == 0 {
            queue.sequence += 1;
            queue.sequence
        } else {
            id
        };
        if self.interactive && binding.kind == zipzi_editor_core::ViewportKind::Modeling {
            let Some(frame) = owner.modeling_frame_for(viewport) else {
                return Ok(());
            };
            let request = frame.canvas.version.request;
            // Modeling permits intermediate frames during a continuous drag.
            // Only the current revision can acknowledge its publication.
            if self.handoff.borrow().is_some()
                && !owner.editor.accepts_viewport_preview(binding, request)
            {
                return Ok(());
            }
            self.last_modeling.set(Some((request, id)));
        }
        self.watch_commit(id, &model);
        let packet = Packet {
            id,
            solid: matches!(queue.control, Some(ControlKind::Solid)),
            model,
            handles,
            layout: queue.layout,
            viewport: OverlayViewport {
                extent: [w, h],
                scale,
                origin: [bounds.origin.x.as_f32(), bounds.origin.y.as_f32()],
            },
            background: [color.r, color.g, color.b, 0.],
        };
        if queue.control.is_some() {
            if !queue.pinned {
                queue.frozen = Some(packet);
            }
            return Ok(());
        }
        queue.offer(packet);
        wake.notify_one();
        Ok(())
    }
}

impl EditorView {
    pub(crate) fn probe_accepted_frame(
        &self,
        binding: zipzi_editor_core::ViewportBinding,
        trace_id: u64,
        cx: &App,
    ) {
        let Some(probe) = &self.presentation.layer_probe else {
            return;
        };
        probe.check_capture(self);
        if probe.interactive && probe.capture.get().is_none() {
            return;
        }
        if self.editor.visible_viewport_bindings().as_slice() == [binding]
            && let Err(error) = probe.submit(self, binding, trace_id, cx)
        {
            probe.retire();
            eprintln!("Layer packet failed: {error:#}");
        }
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let (lock, wake) = &*self.shared;
        let mut queue = lock.lock().unwrap();
        queue.end_coverage();
        queue.closed = true;
        queue.latest = None;
        wake.notify_all();
        drop(queue);
        // SAFETY: Detach on the main thread. The renderer owns a separate retain.
        unsafe {
            let _: () = msg_send![object(self.layer.get_mut()), removeFromSuperlayer];
        }
    }
}

struct Renderer {
    queue: CommandQueue,
    pipeline: ::metal::RenderPipelineState,
    overlay: MetalOverlayRenderer,
}

impl Renderer {
    fn new(device: Device, queue: CommandQueue) -> Result<Self> {
        let library = device
            .new_library_with_source(
                include_str!("latency.metal"),
                &::metal::CompileOptions::new(),
            )
            .map_err(anyhow::Error::msg)?;
        let desc = ::metal::RenderPipelineDescriptor::new();
        let vertex = library
            .get_function("fullscreen", None)
            .map_err(anyhow::Error::msg)?;
        let fragment = library
            .get_function("viewport", None)
            .map_err(anyhow::Error::msg)?;
        desc.set_vertex_function(Some(&vertex));
        desc.set_fragment_function(Some(&fragment));
        desc.color_attachments()
            .object_at(0)
            .unwrap()
            .set_pixel_format(::metal::MTLPixelFormat::BGRA8Unorm);
        let pipeline = device
            .new_render_pipeline_state(&desc)
            .map_err(anyhow::Error::msg)?;
        let overlay = MetalOverlayRenderer::new(device)?;
        Ok(Self {
            queue,
            pipeline,
            overlay,
        })
    }

    fn run(&mut self, shared: Shared, limit: usize) {
        let (lock, wake) = &*shared;
        loop {
            let mut state = lock.lock().unwrap();
            while !state.closed {
                if state.latest.is_none() {
                    state = wake.wait(state).unwrap();
                } else if state.outstanding.len() >= limit {
                    // An occluded or discarded drawable might never report a
                    // presentation. A late callback can only retire its own ID.
                    let (id, start) = state.outstanding[0];
                    let left = Duration::from_millis(150).saturating_sub(start.elapsed());
                    if left.is_zero() {
                        state.outstanding.remove(0);
                        frame_trace::emit(id, "layer_timeout", &[]);
                    } else {
                        state = wake.wait_timeout(state, left).unwrap().0;
                    }
                } else {
                    break;
                }
            }
            if state.closed {
                return;
            }
            let layer = state.target.clone().expect("queued frame needs a target");
            let layout = state.layout;
            drop(state);
            if let Err(e) = objc2::rc::autoreleasepool(|_| self.draw(&shared, layer, layout)) {
                let mut queue = shared.0.lock().unwrap();
                queue.end_coverage();
                queue.closed = true;
                eprintln!("Independent layer render failed: {e:#}");
                return;
            }
        }
    }

    fn draw(&mut self, shared: &Shared, layer: MetalLayer, layout: u64) -> Result<()> {
        use ::metal::{MTLLoadAction, MTLPrimitiveType, MTLStoreAction, RenderPassDescriptor};
        let start = Instant::now();
        let drawable = layer.next_drawable().context("no drawable")?;
        // Acquire may block. Only now consume the newest matching image + pose.
        let mut state = shared.0.lock().unwrap();
        if state.layout != layout {
            return Ok(());
        }
        // Only wait once, after acquiring the drawable. An offer, release,
        // resize or presentation wakes the worker. Never hold the queue lock
        // across this wait or issue an old packet after a layout change.
        if let Some(phase) = &state.phase
            && let Some(slack) = phase.slack(frame_trace::now_ns(), state.outstanding.len())
            && let Some(id) = state.latest.as_ref().map(|packet| packet.id)
        {
            frame_trace::emit(
                id,
                "phase_window",
                &[("budget_ns", slack.as_nanos() as u64)],
            );
            state = shared.1.wait_timeout(state, slack).unwrap().0;
            if state.closed || state.layout != layout {
                return Ok(());
            }
            frame_trace::emit(
                id,
                "phase_wake",
                &[(
                    "replaced",
                    state.latest.as_ref().is_some_and(|packet| packet.id != id) as u64,
                )],
            );
        }
        let Some(mut packet) = state.latest.take() else {
            return Ok(());
        };
        drop(state);
        let id = packet.id;
        frame_trace::emit(
            id,
            "layer_acquired",
            &[("wait_ns", start.elapsed().as_nanos() as u64)],
        );
        let overlay = if packet.solid {
            None
        } else {
            self.overlay
                .draw_prepared(&self.queue, packet.viewport, packet.handles)?
        };
        packet.background[3] = if overlay.is_some() { 1. } else { 0. };
        let pass = RenderPassDescriptor::new();
        let color = pass.color_attachments().object_at(0).unwrap();
        color.set_texture(Some(drawable.texture()));
        if packet.solid {
            color.set_clear_color(::metal::MTLClearColor::new(
                (id & 255) as f64 / 255.,
                0.15,
                0.3,
                1.,
            ));
            color.set_load_action(MTLLoadAction::Clear);
        } else {
            color.set_load_action(MTLLoadAction::DontCare);
        }
        color.set_store_action(MTLStoreAction::Store);
        let command = self.queue.new_command_buffer();
        let encoder = command.new_render_command_encoder(pass);
        if !packet.solid {
            encoder.set_render_pipeline_state(&self.pipeline);
            encoder.set_fragment_texture(0, Some(&packet.model));
            encoder.set_fragment_texture(1, Some(overlay.as_ref().unwrap_or(&packet.model)));
            encoder.set_fragment_bytes(0, 16, packet.background.as_ptr().cast());
            encoder.draw_primitives(MTLPrimitiveType::Triangle, 0, 3);
        }
        encoder.end_encoding();
        let mut state = shared.0.lock().unwrap();
        if state.closed || packet.layout != state.layout {
            return Ok(());
        }
        state.outstanding.push((id, Instant::now()));
        drop(state);
        let weak = Arc::downgrade(shared);
        let shown = RcBlock::new(move |raw: NonNull<AnyObject>| {
            // SAFETY: Core Animation keeps the MTLDrawable alive while calling this block.
            let time: f64 = unsafe { msg_send![raw.as_ref(), presentedTime] };
            if time > 0. {
                frame_trace::emit_at(id, "layer_presented", (time * 1e9) as u64, &[]);
            } else {
                frame_trace::emit(id, "layer_discarded", &[]);
            }
            if let Some(shared) = weak.upgrade() {
                let mut state = shared.0.lock().unwrap();
                state.drawable_finished(layout, id, time);
                shared.1.notify_one();
            }
        });
        let complete = RcBlock::new(move |raw: NonNull<AnyObject>| {
            // SAFETY: Metal supplies the completed MTLCommandBuffer.
            let time: f64 = unsafe { msg_send![raw.as_ref(), GPUEndTime] };
            if time > 0. {
                frame_trace::emit_at(id, "layer_gpu_end", (time * 1e9) as u64, &[]);
            }
        });
        // SAFETY: Both receivers are borrowed Metal objects. These selectors
        // copy their blocks; no borrowed frame data escapes the current scope.
        unsafe {
            let d = &*(drawable as *const ::metal::MetalDrawableRef as *const AnyObject);
            let c = &*(command as *const ::metal::CommandBufferRef as *const AnyObject);
            let _: () = msg_send![d, addPresentedHandler: &*shown];
            let _: () = msg_send![c, addCompletedHandler: &*complete];
        }
        command.present_drawable(drawable);
        command.commit();
        frame_trace::emit(
            id,
            "layer_submitted",
            &[("overlay", overlay.is_some() as u64)],
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, AtomicBool, Instant, Ordering, Queue};

    #[test]
    fn direct_phase_requires_stable_live_feedback_and_backpressure() {
        let mut phase = super::DisplayPhase::default();
        phase.observe(80_000_000);
        phase.observe(88_000_000);
        assert_eq!(phase.slack(89_000_000, 2), None);
        phase.observe(96_000_000);
        phase.observe(94_000_000);
        assert_eq!(phase.slack(97_000_000, 1), None);
        assert_eq!(
            phase.slack(97_000_000, 2),
            Some(super::Duration::from_millis(3))
        );
        assert_eq!(phase.slack(102_000_000, 2), None);
        assert_eq!(phase.slack(121_000_000, 2), None);
        phase.observe(112_000_000);
        assert_eq!(phase.slack(113_000_000, 2), None);
        let mut q = Queue {
            phase: Some(phase),
            ..Default::default()
        };
        q.end_coverage();
        assert!(q.phase.is_none());
    }

    #[test]
    fn direct_surface_paces_only_after_a_current_presentation_and_stops_at_release() {
        let active = Arc::new(AtomicBool::new(false));
        let mut queue = Queue {
            layout: 2,
            covered: Some(active.clone()),
            outstanding: (1..=3).map(|id| (id, Instant::now())).collect(),
            ..Default::default()
        };
        queue.drawable_finished(1, 1, 1.);
        queue.drawable_finished(2, 1, 0.);
        queue.drawable_finished(2, 1, 1.);
        assert!(!active.load(Ordering::SeqCst));
        assert_eq!(queue.outstanding.len(), 2);
        queue.drawable_finished(2, 2, 2.);
        assert!(active.load(Ordering::SeqCst));
        queue.end_coverage();
        queue.drawable_finished(2, 3, 3.);
        assert!(!active.load(Ordering::SeqCst));
        assert!(queue.outstanding.is_empty());
    }
}
