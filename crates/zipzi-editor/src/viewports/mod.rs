//! Both layout slots mount the same viewport. Only the persisted slot ID differs.
pub struct ViewportPanel {
    slot: zipzi_editor_core::PanelKind,
    pub(crate) surface: Entity<ViewportSurface>,
    _observe: Subscription,
    header: Option<zoom_bar::HeaderState>,
    header_width: Pixels,
}
impl ViewportPanel {
    pub fn new(
        owner: WeakEntity<EditorView>,
        viewport: zipzi_editor_core::ViewportId,
        slot: zipzi_editor_core::PanelKind,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let surface = ViewportSurface::new(owner, viewport, window, cx);
        surface.update(cx, |surface, _| {
            surface.object_menu = Some(ViewportSurface::object_menu)
        });
        cx.new(|cx| Self {
            _observe: cx.observe_in(&surface, window, |this: &mut Self, surface, window, cx| {
                let next = ViewportSurface::header_state(&surface, window, cx);
                if this.header != next {
                    this.header = next;
                    cx.notify();
                }
            }),
            slot,
            header: None,
            header_width: px(0.),
            surface,
        })
    }
}
impl EventEmitter<gpui_kit::component::dock::PanelEvent> for ViewportPanel {}
impl Focusable for ViewportPanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.surface.read(cx).focus.clone()
    }
}
impl gpui_kit::component::dock::BasePanel for ViewportPanel {
    fn panel_name(&self) -> &'static str {
        self.slot.name()
    }
    fn closable(&self, _: &App) -> bool {
        false
    }
}
impl gpui_kit::component::dock::Panel for ViewportPanel {
    fn title(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        t!("dock.canvas")
    }
    fn inner_padding(&self, _: &App) -> bool {
        false
    }
}
impl Render for ViewportPanel {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.surface.clone())
    }
}
impl ViewportPanel {
    pub(crate) fn header_state(
        panel: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> (Pixels, Option<zoom_bar::HeaderState>) {
        (
            panel.read(cx).header_width,
            ViewportSurface::header_state(&panel.read(cx).surface.clone(), window, cx),
        )
    }
}
impl crate::docking::header::PanelHeader for ViewportPanel {
    fn render_header(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let surface = self.surface.read(cx);
        let Some(owner) = surface.owner.upgrade() else {
            return div().into_any_element();
        };
        let modal = owner.read(cx).modal || window.has_active_dialog(cx);
        zoom_bar::CanvasZoomBar {
            owner,
            canvas: self.surface.clone(),
            width: self.header_width,
            modal,
        }
        .into_any_element()
    }
    fn header_resized(&mut self, width: Pixels, cx: &mut Context<Self>) {
        self.header_width = width;
        cx.notify();
    }
    fn header_min_width(&self) -> Pixels {
        px(160.)
    }
}

mod brush_bar;
mod brush_tick;
mod context_menu;
mod cursor_preview;
pub(crate) use cursor_preview::setup_preview_menu;
mod input;
mod isolation;
#[cfg(target_os = "macos")]
pub(crate) mod latency;
mod painting;
#[cfg(any(target_os = "macos", target_os = "windows"))]
use painting::CanvasOverlay;
mod animation;
mod background;
#[cfg(any(test, feature = "test-support"))]
mod test_scene;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use test_scene::ViewportScene;
mod edit_target;
mod modeling;
mod modeling_toolbar;
mod navigation;
pub(crate) mod toolbar;
pub(crate) mod zoom_bar;

use super::*;
use gpui_kit::component::{
    ActiveTheme, WindowExt,
    menu::{ContextMenuExt, PopupMenuItem},
};
use zipzi_editor_core::{
    CanvasInput, CommandId, EditorCommand, ToolId, ViewportMetrics, ViewportPoint,
};

pub struct ViewportSurface {
    pub(crate) input_region: crate::input_routing::InputRegion,
    pub(crate) owner: WeakEntity<EditorView>,
    pub(crate) focus: FocusHandle,
    pub(crate) viewport: zipzi_editor_core::ViewportId,
    mode: SurfaceMode,
    last_paint: Option<CanvasPaint>,
    brush_bar: Option<Entity<brush_bar::BrushSelectionBar>>,
    object_menu: Option<
        fn(
            &WeakEntity<EditorView>,
            &WeakEntity<Self>,
            gpui_kit::component::menu::PopupMenu,
            &mut Window,
            &mut Context<gpui_kit::component::menu::PopupMenu>,
        ) -> gpui_kit::component::menu::PopupMenu,
    >,
    pub(crate) toolbar: toolbar::ToolbarRegistry,
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    overlay_renderer: std::rc::Rc<std::cell::RefCell<CanvasOverlay>>,
    overlay_cache:
        std::rc::Rc<std::cell::RefCell<zipzi_editor_render::canvas_overlay::CanvasOverlayCache>>,
    bounds: Bounds<Pixels>,
    #[cfg(test)]
    pub(crate) layout_syncs: usize,
    #[cfg(test)]
    pub(crate) tool_cursor: Option<CursorStyle>,
    #[cfg(test)]
    pub(crate) tool_cursor_kind: Option<crate::tool_cursors::ToolCursor>,
    navigation: navigation::ViewportNavigation,
    interaction: Option<zipzi_editor_core::ViewportInteractionToken>,
    _subscriptions: Vec<Subscription>,
}

/// Only the painted geometry is kept here. The presentation host owns the
/// texture and drops it when the viewport is hidden or its device is reset.
struct CanvasPaint {
    binding: zipzi_editor_core::ViewportBinding,
    geometry: std::sync::Arc<zipzi_editor_core::OverlayGeometry>,
}

impl CanvasPaint {
    fn previous_image<'a>(
        &self,
        state: &'a EditorView,
    ) -> Option<(&'a preview::Image, ViewportMetrics)> {
        let old = self.binding;
        let current = state.editor.viewport_binding(old.viewport)?;
        if current.document != old.document || current.generation <= old.generation {
            return None;
        }
        let frames = state.presentation.viewport_frames.get(&old.viewport)?;
        if frames.error.is_some()
            || (current.kind == zipzi_editor_core::ViewportKind::Animation
                && state.editor.animation().is_some_and(|a| a.error.is_some()))
        {
            return None;
        }
        match old.kind {
            zipzi_editor_core::ViewportKind::Modeling => frames
                .modeling
                .as_ref()
                .filter(|f| f.canvas.version.binding == old)
                .map(|f| (&f.image, f.canvas.transform.metrics)),
            zipzi_editor_core::ViewportKind::Animation => frames
                .animation
                .as_ref()
                .filter(|f| f.state.viewport.binding == old)
                .map(|f| (&f.image, f.state.transform.metrics)),
        }
    }
}

enum SurfaceMode {
    Modeling(ModelingState),
    Animation(AnimationState),
}

struct ModelingState {
    mesh_input: modeling::MeshInputScheduling,
    brush_tick: Option<(
        zipzi_editor_core::ViewportInteractionToken,
        std::time::Instant,
    )>,
    brush_frame_pending: bool,
}

#[derive(Default)]
struct AnimationState {
    cursor_preview_button: Option<MouseButton>,
}

#[derive(Clone, Copy)]
struct PanGesture {
    position: Point<Pixels>,
    button: MouseButton,
    token: zipzi_editor_core::ViewportInteractionToken,
}

impl ViewportSurface {
    fn new(
        owner: WeakEntity<EditorView>,
        viewport: zipzi_editor_core::ViewportId,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        cx.new(|cx: &mut Context<Self>| {
            let mode = Self::surface_mode(zipzi_editor_core::ViewportKind::Animation);
            let upgraded = owner.upgrade().unwrap();
            let focus = cx.focus_handle();
            let subscriptions = vec![
                cx.observe(&upgraded, |this, owner, cx| {
                    let state = owner.read(cx);
                    if state.modal
                        || this
                            .interaction
                            .is_some_and(|token| !state.editor.viewport_interaction_valid(token))
                        || this
                            .navigation
                            .pan
                            .is_some_and(|pan| !state.editor.viewport_interaction_valid(pan.token))
                    {
                        if let Some(token) = this.cancel_pointer() {
                            owner.update(cx, |owner, _| {
                                owner.editor.cancel_viewport_interaction(token);
                            });
                        }
                    }
                    if this
                        .navigation
                        .wheel_zoom
                        .as_ref()
                        .is_some_and(|zoom| !zoom.valid(owner.read(cx), this.bounds))
                    {
                        this.navigation.wheel_zoom = None;
                    }
                    cx.notify();
                }),
                cx.on_focus_in(&focus, window, |this, _, cx| {
                    let id = cx.entity_id();
                    let owner = this.owner.clone();
                    _ = owner.update(cx, |owner, _| {
                        owner.presentation.focused_viewport = Some(this.viewport);
                        if let Some(dock) = &mut owner.dock {
                            dock.activate_viewport(id);
                        }
                    });
                }),
                cx.on_focus_out(&focus, window, |this, _, _, cx| {
                    this.cancel(cx);
                }),
            ];
            let surface = cx.weak_entity();
            let input_region =
                crate::input_routing::InputRegion::new(focus.clone(), move |editor, _| {
                    ViewportSurface::input_target(editor, viewport)
                })
                .with_capture(move |editor, cx| {
                    let entity = surface.upgrade()?;
                    let token = entity.read(cx).pointer_token()?;
                    let surface = surface.clone();
                    Some(crate::input_routing::CapturedInput::new(
                        crate::input_routing::LocalTarget::Viewport(token.binding),
                        editor.viewport_interaction_valid(token),
                        crate::input_routing::CaptureCancelKey::CommandBinding,
                        move |_, cx| {
                            surface
                                .update(cx, |surface, cx| {
                                    if surface.pointer_token() != Some(token) {
                                        return None;
                                    }
                                    surface.cancel_pointer();
                                    cx.notify();
                                    Some(Box::new(move |owner: &mut EditorView| {
                                        owner.editor.cancel_viewport_interaction(token);
                                    })
                                        as crate::input_routing::CoreCleanup)
                                })
                                .ok()
                                .flatten()
                        },
                    ))
                });
            Self {
                input_region,
                owner,
                viewport,
                mode,
                last_paint: None,
                brush_bar: None,
                object_menu: None,
                focus,
                toolbar: toolbar::ToolbarRegistry::with_defaults(),
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                overlay_renderer: Default::default(),
                overlay_cache: Default::default(),
                bounds: Bounds::default(),
                #[cfg(test)]
                layout_syncs: 0,
                #[cfg(test)]
                tool_cursor: None,
                #[cfg(test)]
                tool_cursor_kind: None,
                navigation: Default::default(),
                interaction: None,
                _subscriptions: subscriptions,
            }
        })
    }
    fn surface_mode(kind: zipzi_editor_core::ViewportKind) -> SurfaceMode {
        match kind {
            zipzi_editor_core::ViewportKind::Modeling => SurfaceMode::Modeling(ModelingState {
                mesh_input: Default::default(),
                brush_tick: None,
                brush_frame_pending: false,
            }),
            zipzi_editor_core::ViewportKind::Animation => {
                SurfaceMode::Animation(AnimationState::default())
            }
        }
    }

    fn kind(&self) -> zipzi_editor_core::ViewportKind {
        match self.mode {
            SurfaceMode::Modeling(_) => zipzi_editor_core::ViewportKind::Modeling,
            SurfaceMode::Animation(_) => zipzi_editor_core::ViewportKind::Animation,
        }
    }

    fn modeling(&self) -> Option<&ModelingState> {
        match &self.mode {
            SurfaceMode::Modeling(state) => Some(state),
            SurfaceMode::Animation(_) => None,
        }
    }

    fn modeling_mut(&mut self) -> Option<&mut ModelingState> {
        match &mut self.mode {
            SurfaceMode::Modeling(state) => Some(state),
            SurfaceMode::Animation(_) => None,
        }
    }

    #[cfg(test)]
    pub(crate) fn brush_bar_id(&self) -> Option<EntityId> {
        self.brush_bar.as_ref().map(Entity::entity_id)
    }

    fn cursor_preview_button(&self) -> Option<MouseButton> {
        match &self.mode {
            SurfaceMode::Modeling(_) => None,
            SurfaceMode::Animation(state) => state.cursor_preview_button,
        }
    }

    pub(crate) fn binding(&self, editor: &Editor) -> Option<zipzi_editor_core::ViewportBinding> {
        editor
            .viewport_binding(self.viewport)
            .filter(|binding| binding.kind == self.kind())
    }
    fn display_options(&self, editor: &Editor) -> zipzi_editor_core::ViewportDisplayOptions {
        editor
            .active_id()
            .and_then(|document| editor.viewport_state(document, self.viewport))
            .map_or_else(Default::default, |state| state.display)
    }

    fn origin_crosshair_available(
        &self,
        owner: &EditorView,
        kind: zipzi_editor_core::ViewportKind,
    ) -> bool {
        use zipzi_editor_core::ViewportKind;
        let ready = match kind {
            ViewportKind::Animation => owner.animation_frame_for(self.viewport).is_some(),
            ViewportKind::Modeling => owner.editor.has_presented_frame(
                owner
                    .modeling_frame_for(self.viewport)
                    .map(|frame| frame.canvas.version),
            ),
        };
        // Display preferences stay available while the same viewport is
        // showing its previous pose. Picking still requires a live frame.
        ready
            || self
                .last_paint
                .as_ref()
                .and_then(|paint| paint.previous_image(owner))
                .is_some()
    }
    pub(crate) fn command(
        &self,
        editor: &Editor,
        id: CommandId,
        source: zipzi_editor_core::CommandSource,
    ) -> zipzi_editor_core::Command {
        self.binding(editor)
            .map(|binding| editor.command_for_viewport(id, binding, source))
            .unwrap_or(zipzi_editor_core::Command {
                id,
                target: zipzi_editor_core::CommandTarget::Unavailable,
                source,
            })
    }
    pub(crate) fn benchmark_center(&self) -> Option<Point<Pixels>> {
        (self.bounds.size.width > px(0.) && self.bounds.size.height > px(0.))
            .then(|| self.bounds.center())
    }
    pub(crate) fn benchmark_bounds(&self) -> Option<Bounds<Pixels>> {
        self.benchmark_center().map(|_| self.bounds)
    }
    pub fn hand_tool(&self, cx: &App) -> bool {
        self.owner
            .upgrade()
            .is_some_and(|owner| owner.read(cx).editor.active_tool() == ToolId::Hand)
    }
    pub(super) fn sync_status_bar(&self, cx: &mut App) {
        if let Some(owner) = self.owner.upgrade() {
            crate::workspace::status_bar::StatusBar::sync_owner(&owner, cx);
        }
    }
    fn pointer_token(&self) -> Option<zipzi_editor_core::ViewportInteractionToken> {
        self.interaction
            .or_else(|| self.navigation.pan.map(|pan| pan.token))
    }
    pub fn cancel_pointer(&mut self) -> Option<zipzi_editor_core::ViewportInteractionToken> {
        self.discard_mesh_input();
        let token = self.pointer_token();
        self.interaction = None;
        match &mut self.mode {
            SurfaceMode::Modeling(state) => state.brush_tick = None,
            SurfaceMode::Animation(state) => state.cursor_preview_button = None,
        }
        self.navigation.wheel_zoom = None;
        self.navigation.pan = None;
        token
    }
}
impl Focusable for ViewportSurface {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for ViewportSurface {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let _span = benchmark::parameter_overlay::ui_span("ui.viewport_render");
        let Some(owner) = self.owner.upgrade() else {
            return div().into_any_element();
        };
        let editor = &owner.read(cx).editor;
        if let Some(binding) = editor.viewport_binding(self.viewport)
            && binding.kind != self.kind()
        {
            self.cancel_pointer();
            self.mode = Self::surface_mode(binding.kind);
        }
        // A worker result can arrive after this UI frame has started. Adopt it
        // before deriving both the image and its overlay from the displayed pose.
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        if let Some(frame) = owner.read(cx).take_ready_preview(self.viewport) {
            owner.update(cx, |owner, cx| {
                owner.latch_ready_preview(frame, Some(window), cx)
            });
        }
        // Create the controls only when a brush is active, in either layout.
        if self.brush_bar.is_none() && owner.read(cx).editor.active_tool().uses_brush() {
            self.prepare_brush_bar(window, cx);
        }
        let dialog = window.has_active_dialog(cx);
        let state = owner.read(cx);
        let painting = !dialog
            && !state.modal
            && !state.editor.manual_active()
            && state.editor.active_tool().uses_brush();
        let hand_tool = state.editor.active_tool() == ToolId::Hand;
        let SurfaceContent {
            image,
            mut overlay,
            error,
            controls,
        } = match &self.mode {
            SurfaceMode::Modeling(_) => ViewportSurface::modeling_content(state, self.viewport),
            SurfaceMode::Animation(_) => ViewportSurface::animation_content(state, self.viewport),
        };
        if matches!(self.mode, SurfaceMode::Modeling(_))
            && !dialog
            && !state.modal
            && let Some(dock) = &state.dock
            && dock.bone_tree.read(cx).has_influence_hover()
            && dock.displayed(zipzi_editor_core::PanelKind::BoneTree, cx)
            && let Some(frame) = state.modeling_frame_for(self.viewport)
        {
            dock.bone_tree
                .read(cx)
                .preview_influence(state, &frame.canvas, &mut overlay);
        }
        let display = self.display_options(&state.editor);
        if !display.origin_crosshair {
            overlay.origin_crosshair = None;
        }
        if crate::canvas_overlay::hide_mesh_edges() {
            overlay.lines.clear();
        }
        let generation_panel = state
            .authoring
            .mesh_generation
            .as_ref()
            .filter(|panel| panel.read(cx).viewport == self.viewport)
            .cloned();
        let active = state.editor.active_id();
        let show_target = active.is_some();
        let modal = state.modal || dialog;
        let mut cursor_feedback = crate::tool_cursors::resolve(crate::tool_cursors::CursorInput {
            overlay: &overlay,
            tool: state.editor.active_tool(),
            manual_tool: state
                .editor
                .manual_for_viewport(self.viewport)
                .then(|| state.editor.manual_tool())
                .flatten(),
            modifiers: window.modifiers(),
            window_active: window.is_window_active(),
            modal: modal || generation_panel.is_some() || state.editor.is_busy(),
            panning: self.navigation.pan.is_some(),
            hand_tool,
        });
        let creation_cursor = !hand_tool
            && !crate::settings::primary_modifier(window.modifiers())
            && generation_panel.is_none()
            && self
                .binding(&state.editor)
                .is_some_and(|binding| state.editor.bone_chain_active_for(binding));
        if (creation_cursor
            || (self.kind() == zipzi_editor_core::ViewportKind::Animation
                && state.editor.cursor_physics_active()))
            && !modal
            && !state.editor.is_busy()
            && self.navigation.pan.is_none()
        {
            let style = if creation_cursor && overlay.bones.iter().any(|bone| bone.hovered) {
                CursorStyle::Arrow
            } else {
                CursorStyle::Crosshair
            };
            cursor_feedback.cursor = Some(crate::tool_cursors::ToolCursor::Standard(style));
        }
        if cursor_feedback.hide_selection_brush {
            overlay.selection_brush = None;
        }
        let cursor = cursor_feedback
            .cursor
            .map(|cursor| state.tool_cursors.style(cursor));
        #[cfg(test)]
        {
            self.tool_cursor = cursor;
            self.tool_cursor_kind = cursor_feedback.cursor;
        }
        if modal {
            self.cancel_pointer();
        }
        let capture = self.navigation.pan.is_some()
            || self.interaction.is_some()
            || overlay.feedback.constraint_captured;
        let palette = crate::canvas_overlay::Palette::new(cx.theme().is_dark())
            .with_handle_color(edit_target::handle_color(state.editor.edit_target()))
            .with_object_colors(crate::theme::overlay_object_colors(cx));
        let muted = cx.theme().muted_foreground;
        let object_menu = self.object_menu.filter(|_| {
            self.kind() != zipzi_editor_core::ViewportKind::Animation
                || !state.editor.cursor_physics_active()
        });
        let menu_owner = owner.downgrade();
        let menu_canvas = cx.weak_entity();
        let hover_name = overlay
            .feedback
            .pose_label
            .clone()
            .or_else(|| overlay.feedback.hovered_object_label.clone());
        let hover_name = if overlay.feedback.pivot_inverse_blocked {
            Some(t!("editor.bone_inverse_blocked").to_string())
        } else if let Some(mode) = self
            .binding(&state.editor)
            .and_then(|b| state.editor.bone_transform(b))
        {
            let label = match mode {
                zipzi_editor_core::BoneTransform::Translate => t!("editor.bone_translate"),
                zipzi_editor_core::BoneTransform::Rotate => t!("editor.bone_rotate"),
                zipzi_editor_core::BoneTransform::Scale => t!("editor.bone_scale"),
                zipzi_editor_core::BoneTransform::Shear => t!("editor.bone_shear"),
            };
            Some(hover_name.map_or_else(|| label.to_string(), |text| format!("{label} · {text}")))
        } else {
            hover_name
        };
        let pose_handle_label = overlay
            .feedback
            .pose_handle_label
            .filter(|_| show_target && overlay.feedback.point_unavailable.is_none())
            .and_then(|(position, kind)| {
                edit_target::handle_label(&state.editor, kind)
                    .map(|(text, color)| (position, text, color))
            });
        let constraint_labels = overlay.feedback.constraint_labels.clone();
        let glue_controls = painting::glue_markers(&overlay, cx);
        let move_handles = painting::move_handles(&overlay, palette);
        // Switching targets invalidates picking immediately. Until the worker
        // delivers the new pose, paint the last image and its matching geometry
        // together, without exposing either to tools, hit testing or inspectors.
        let mut held = false;
        let image = if image.is_some() {
            self.last_paint = self.binding(&state.editor).map(|binding| CanvasPaint {
                binding,
                geometry: overlay.geometry.clone(),
            });
            image
        } else if error.is_none()
            && let Some(previous) = &self.last_paint
            && let Some((image, metrics)) = previous.previous_image(state)
        {
            held = true;
            overlay = zipzi_editor_core::OverlaySnapshot {
                geometry: previous.geometry.clone(),
                ..Default::default()
            };
            Some((image.clone(), metrics))
        } else {
            self.last_paint = None;
            None
        };
        let body = div()
            .id("canvas-body")
            .test_support()
            .when_some(cursor, |e, cursor| e.cursor(cursor))
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .bg(crate::theme::viewport_background(cx))
            // A brush shortcut changes input modality without moving the footprint.
            .when(painting, |body| {
                body.hover_listener_mode(HoverListenerMode::InputModalityIndependent)
            })
            .map(|element| self.bind_input(element, capture, cx))
            .when(capture, |body| {
                body.when_some(cursor, |body, cursor| {
                    body.child(
                        canvas(
                            |_, _, _| (),
                            move |_, _, window, _| {
                                // Captured gestures own the cursor beyond the canvas hitbox.
                                window.set_window_cursor_style(cursor);
                            },
                        )
                        .absolute()
                        .size_full(),
                    )
                })
            })
            .when(display.transparency_grid, |body| {
                body.child(background::transparency_grid(cx))
            })
            .children(image.map(|(image, metrics)| {
                div()
                    .id(if held {
                        "canvas-held-image"
                    } else {
                        "canvas-image"
                    })
                    .test_support()
                    .absolute()
                    .left_0()
                    .top_0()
                    .w(px(metrics.width))
                    .h(px(metrics.height))
                    .child(preview::element(image, self.kind()))
            }))
            .when(active.is_none(), |e| {
                e.child(
                    div()
                        .id("canvas-welcome")
                        .test_support()
                        .absolute()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("editor.welcome")),
                )
            })
            .children(error.map(|e| div().absolute().p_4().child(e)))
            .child(self.overlay_element(overlay, palette, capture, cx))
            .children(constraint_labels.into_iter().map(|(at, label)| {
                div()
                    .absolute()
                    .left(px(at.x + 5.))
                    .top(px(at.y + 5.))
                    .px_1()
                    .rounded_sm()
                    .bg(cx.theme().background)
                    .text_xs()
                    .child(label)
            }))
            .children(pose_handle_label.map(|(position, label, color)| {
                div()
                    .id("pose-handle-label")
                    .test_support()
                    .absolute()
                    .left(px(position.x + 10.))
                    .top(px((position.y - 16.).max(0.)))
                    .px_1()
                    .rounded_sm()
                    .bg(color)
                    .text_color(white())
                    .text_xs()
                    .child(label)
            }))
            .children(move_handles)
            .children(glue_controls)
            .children(hover_name.map(|name| {
                div()
                    .id("hovered-object-name")
                    .test_support()
                    .aria_label(name.clone())
                    .absolute()
                    .bottom_2()
                    .left_2()
                    .max_w_full()
                    .px_2()
                    .py_1()
                    .rounded_sm()
                    .bg(cx.theme().background)
                    .text_color(cx.theme().foreground)
                    .text_xs()
                    .truncate()
                    .child(name)
            }))
            .when(
                generation_panel.is_none() && !self.toolbar.items().is_empty(),
                |element| {
                    element.child(toolbar::CanvasToolbar {
                        owner: owner.clone(),
                        canvas: cx.entity(),
                        modal,
                        items: self.toolbar.items(),
                    })
                },
            )
            .children(controls.map(|render| render(self, modal, cx)))
            .children(generation_panel.map(|panel| {
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .px(crate::ui::compact::rem(32.))
                    .flex()
                    .justify_center()
                    .child(panel.clone())
            }))
            // Include our own occluding toolbar/controls in the viewport region.
            // Later popup layers can still occlude the entire region.
            .child(self.input_region.marker())
            .map(|e| {
                if let Some(handler) = object_menu {
                    e.context_menu(move |menu, window, cx| {
                        handler(&menu_owner, &menu_canvas, menu, window, cx)
                    })
                    .into_any_element()
                } else {
                    e.into_any_element()
                }
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            // The focused container owns keyboard dispatch; the canvas body is
            // its child and is outside the focus node's modifier-event path.
            .on_modifiers_changed(cx.listener(Self::modifiers_changed))
            .key_context(if modal {
                "ZipziViewport ZipziModal"
            } else {
                "ZipziViewport"
            })
            .child(body)
            .into_any_element()
    }
}

impl ViewportSurface {
    pub(crate) fn header_state(
        panel: &Entity<Self>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<zoom_bar::HeaderState> {
        let dialog = window.has_active_dialog(cx);
        panel.read(cx).owner.upgrade().map(|owner| {
            let owner = owner.read(cx);
            zoom_bar::state(owner, panel.read(cx), owner.modal || dialog)
        })
    }
}

pub(super) struct SurfaceContent {
    image: Option<(preview::Image, ViewportMetrics)>,
    overlay: zipzi_editor_core::OverlaySnapshot,
    error: Option<String>,
    controls: Option<fn(&ViewportSurface, bool, &mut Context<ViewportSurface>) -> AnyElement>,
}

impl SurfaceContent {
    fn navigation(image: Option<(preview::Image, ViewportMetrics)>, error: Option<String>) -> Self {
        Self {
            image,
            error,
            overlay: Default::default(),
            controls: None,
        }
    }
}
