//! Modeling content, tool input and object menus, independent of workspace layout.
use super::*;
use crate::frame_input::{FrameInput, FrameTicket, Offer};
use zipzi_editor_core::ViewportInteractionToken;

pub struct ModelingViewport {
    pub(crate) surface: Entity<ViewportSurface>,
    _observe: Subscription,
    header: Option<zoom_bar::HeaderState>,
}
impl ModelingViewport {
    pub fn new(
        owner: WeakEntity<EditorView>,
        viewport: zipzi_editor_core::ViewportId,
        window: &mut Window,
        cx: &mut App,
    ) -> Entity<Self> {
        let surface = ViewportSurface::new(
            owner,
            viewport,
            zipzi_editor_core::ViewportKind::Modeling,
            toolbar::ToolbarRegistry::with_defaults(),
            window,
            cx,
        );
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
            header: None,
            surface,
        })
    }

    pub(super) fn content(
        owner: &EditorView,
        viewport: zipzi_editor_core::ViewportId,
    ) -> SurfaceContent {
        let frame = owner.modeling_frame_for(viewport);
        let overlay = benchmark::parameter_overlay::capture(1, || {
            if let Some(a) = owner.audition_active()
                && let Some(frame) = frame
            {
                a.overlay(owner.editor.document().unwrap(), &frame.canvas)
            } else if let Some(draft) = owner.constraint_draft()
                && let Some(frame) =
                    frame.filter(|f| owner.editor.has_presented_frame(Some(f.canvas.version)))
            {
                draft.overlay(owner.editor.document().unwrap(), &frame.canvas)
            } else if let Some(frame) =
                frame.filter(|f| owner.editor.has_presented_frame(Some(f.canvas.version)))
                && let Some(doc) = owner.editor.document()
                && let Some((record, plan)) = owner.inspected_constraint_overlay(doc)
            {
                let mut overlay = doc.constraint_overlay(&frame.canvas, plan, &record, None);
                overlay.feedback.constraint_captured = owner
                    .authoring
                    .path_position
                    .as_ref()
                    .is_some_and(|d| d.captured(&frame.canvas));
                crate::authoring::constraints::path::position_handle(
                    &record,
                    &frame.canvas,
                    plan,
                    &mut overlay,
                );
                overlay
            } else {
                owner
                    .editor
                    .overlay_for_frame(frame.map(|f| f.canvas.version))
            }
        });
        SurfaceContent {
            image: frame.map(|f| (f.image.clone(), f.canvas.transform.metrics)),
            overlay,
            error: owner.viewport_error(viewport).cloned(),
            hand_tool: owner.editor.active_tool() == ToolId::Hand,
            controls: Some(modeling_toolbar::render_secondary),
        }
    }
}
viewport_panel!(ModelingViewport, "dock.modeling_viewport", 260.);

#[derive(Default)]
pub(super) struct MeshInputScheduling {
    preview: FrameInput<ViewportInteractionToken, PreviewDemand>,
    preview_modifiers: (bool, bool),
}

/// All modeling views of the captured document share the dirty scene revision.
/// Request preparation from the current candidate, using each view's own projection.
struct PreviewDemand {
    first_input: u64,
    latest_input: u64,
    updates: u64,
}

impl PreviewDemand {
    fn new(input: u64) -> Self {
        Self {
            first_input: input,
            latest_input: input,
            updates: 1,
        }
    }

    fn merge(previous: Self, latest: &mut Self) {
        latest.first_input = previous.first_input;
        latest.updates += previous.updates;
    }

    fn trace(&self, input: u64, stage: &'static str) {
        frame_trace::emit(
            input,
            stage,
            &[
                ("first_input", self.first_input),
                ("latest_input", self.latest_input),
                ("updates", self.updates),
            ],
        );
    }
}

enum ModelingRefresh {
    Surface,
    Status,
    Overlay,
    Canvas,
    MeshPreview(ViewportInteractionToken),
    PosePreview,
    Document,
}

impl ViewportSurface {
    pub(crate) fn prepare_brush_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let owner = self.owner.clone();
        let viewport = self.viewport;
        if self.brush_bar.is_none() {
            self.brush_bar = Some(brush_bar::BrushSelectionBar::new(
                owner, viewport, window, cx,
            ));
            cx.notify();
        }
    }

    #[cfg(test)]
    pub(crate) fn mesh_input_pending(&self) -> bool {
        self.modeling()
            .is_some_and(|state| state.mesh_input.preview.has_pending())
    }

    pub(super) fn discard_mesh_input(&mut self) {
        if let Some(state) = self.modeling_mut() {
            state.mesh_input.preview.invalidate();
        }
    }

    fn offer_mesh_preview(
        &mut self,
        token: ViewportInteractionToken,
        trace: u64,
        surface: WeakEntity<Self>,
        window: &mut Window,
    ) -> bool {
        match self
            .modeling_mut()
            .expect("Modeling input")
            .mesh_input
            .preview
            .offer(token, PreviewDemand::new(trace), PreviewDemand::merge)
        {
            Offer::Retained => {
                frame_trace::emit(trace, "mesh_scene_queued", &[]);
                false
            }
            Offer::ApplyNow(demand, ticket) => {
                window.on_next_frame(move |window, cx| {
                    let _ = surface.update(cx, |surface, cx| {
                        surface.flush_mesh_preview(ticket, window, cx);
                    });
                });
                demand.trace(trace, "mesh_scene_leading");
                true
            }
        }
    }

    fn flush_mesh_preview(
        &mut self,
        ticket: FrameTicket<ViewportInteractionToken>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(demand) = self
            .modeling_mut()
            .expect("Modeling input")
            .mesh_input
            .preview
            .take_for_frame(ticket)
        else {
            return;
        };
        if self.interaction != Some(ticket.owner) {
            return;
        }
        if window.has_active_dialog(cx) {
            self.cancel(cx);
            return;
        }
        let _ = self.owner.update(cx, |owner, cx| {
            if owner.modal
                || owner.editor.is_busy()
                || owner.authoring.mesh_generation.is_some()
                || !owner.editor.viewport_interaction_valid(ticket.owner)
            {
                return;
            }
            let trace = demand.latest_input;
            demand.trace(trace, "mesh_frame_begin");
            owner.redraw_canvas_for_input(cx, trace);
            frame_trace::emit(trace, "mesh_frame_end", &[]);
        });
    }

    pub(super) fn modeling_input(
        &mut self,
        input: CanvasInput,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trace = frame_trace::current_input();
        let modifiers = window.modifiers();
        if matches!(
            input,
            CanvasInput::Down { .. } | CanvasInput::BrushResizeDown { .. }
        ) {
            self.navigation.wheel_zoom = None;
        }
        if window.has_active_dialog(cx) {
            self.cancel(cx);
            return;
        }
        let owner = self.owner.clone();
        let surface = cx.weak_entity();
        let surface_id = cx.entity_id();
        let _ = owner.update(cx, |owner, cx| {
            if owner.authoring.mesh_generation.is_some() {
                return;
            }
            if owner.modal
                || owner.editor.is_busy()
                || owner.editor.editing_context()
                    != Some(zipzi_editor_core::EditingContext::Modeling)
            {
                return;
            }
            if self
                .interaction
                .is_some_and(|token| !owner.editor.viewport_interaction_valid(token))
            {
                self.cancel_pointer();
                if !matches!(
                    input,
                    CanvasInput::Down { .. } | CanvasInput::BrushResizeDown { .. }
                ) {
                    return;
                }
            }
            let Some(binding) = self
                .binding(&owner.editor)
                .filter(|binding| binding.kind == zipzi_editor_core::ViewportKind::Modeling)
            else {
                return;
            };
            if matches!(input, CanvasInput::Up { .. })
                && self.interaction.is_none()
                && owner.constraint_draft().is_none()
                && owner.audition_active().is_none()
                && owner.authoring.path_position.is_none()
            {
                return;
            }
            let presented = owner.editor.has_presented_frame(
                owner
                    .modeling_frame_for(self.viewport)
                    .map(|f| f.canvas.version),
            );
            let frame = owner.editor.displayed_modeling_frame(binding).cloned();
            if (presented || owner.authoring.path_position.is_some())
                && let Some(frame) = frame.as_ref()
                && owner.path_position_input(input, frame, cx)
            {
                return;
            }
            if !presented {
                // A revisited tab can retain geometry before its image arrives.
                // Never hit-test controls that the user cannot yet see.
                let editing = self
                    .cancel_pointer()
                    .is_some_and(|token| owner.editor.cancel_viewport_interaction(token))
                    || owner.editor.cancel_gesture_for(binding);
                if editing {
                    owner.redraw(cx);
                } else {
                    // Layout can deliver hover/leave callbacks before the first
                    // image arrives. There is no document edit to reconcile.
                    owner.redraw_canvas(cx);
                }
                return;
            }
            if Self::route_constraint_input(owner, input, frame.as_ref(), modifiers, window, cx) {
                return;
            }
            let moving = matches!(
                input,
                CanvasInput::Move { .. }
                    | CanvasInput::BrushTick { .. }
                    | CanvasInput::Leave
                    | CanvasInput::ModifiersChanged { .. }
            );
            let mesh_token = self
                .interaction
                .filter(|token| owner.editor.mesh_vertex_drag_for(token.binding));
            let preview_move = matches!(
                input,
                CanvasInput::Move {
                    left_down: true,
                    ..
                }
            ) && mesh_token.is_some();
            let release_demand =
                self.modeling_input_barrier(owner, input, preview_move, modifiers, cx);
            let trace_candidate = mesh_token.is_some() && !matches!(input, CanvasInput::Leave);
            if trace_candidate {
                frame_trace::emit(trace, "mesh_candidate_begin", &[]);
            }
            let pose = self
                .interaction
                .filter(|token| token.kind == zipzi_editor_core::ViewportInteractionKind::Pose);
            let pose_move = pose.is_some()
                && matches!(
                    input,
                    CanvasInput::Move {
                        left_down: true,
                        ..
                    }
                );
            let pending_pose_edit = pose_move
                && owner
                    .editor
                    .document()
                    .is_some_and(|doc| doc.has_pending_edit());
            let weight_release = matches!(input, CanvasInput::Up { .. })
                && owner.editor.active_tool() == ToolId::BoneWeights;
            let before_selection = (matches!(input, CanvasInput::Down { .. }) || weight_release)
                .then(|| {
                    owner
                        .editor
                        .document()
                        .and_then(|doc| doc.context().selection.clone())
                });
            // Mouse-up carries the current key state even if Cmd/Ctrl changed during capture.
            if matches!(input, CanvasInput::Up { .. })
                && self.interaction.is_some_and(|t| {
                    t.kind == zipzi_editor_core::ViewportInteractionKind::CreateBone
                })
            {
                owner
                    .editor
                    .sync_bone_pick_modifier(crate::settings::primary_modifier(modifiers));
            }
            let Some(result) = self.dispatch_modeling_gesture(owner, binding, input, modifiers)
            else {
                return;
            };
            if trace_candidate {
                frame_trace::emit(
                    trace,
                    "mesh_candidate_end",
                    &[(
                        "changed",
                        u64::from(result.as_ref().is_ok_and(|update| update.model_changed)),
                    )],
                );
            }
            match result {
                Ok(update) => {
                    owner.sync_viewport_notice(cx);
                    let previous = self.interaction;
                    self.interaction = update.capture;
                    let newly_selected = before_selection.and_then(|before| {
                        let selected = owner.editor.document()?.context().selection.as_ref()?;
                        (Some(selected) != before.as_ref()).then_some(selected.kind)
                    });
                    let selected_weight_mesh = weight_release
                        && newly_selected == Some(zipzi_editor_core::ObjectKind::Mesh);
                    if matches!(input, CanvasInput::Down { .. } | CanvasInput::Up { .. })
                        && update.capture.is_none()
                        && !update.model_changed
                        && (owner.editor.active_tool() == ToolId::Select || selected_weight_mesh)
                        && !owner.editor.manual_active()
                    {
                        owner.reveal_canvas_selection(window, cx);
                    }
                    if previous != self.interaction {
                        self.discard_mesh_input();
                        crate::workspace::status_bar::StatusBar::sync(
                            &owner.feedback.bar,
                            owner,
                            cx,
                        );
                    }
                    if matches!(
                        input,
                        CanvasInput::Down { .. } | CanvasInput::BrushResizeDown { .. }
                    ) {
                        owner.clear_edit_error(cx);
                    }
                    if let Some(demand) = &release_demand {
                        demand.trace(trace, "mesh_scene_release");
                    }
                    if owner.editor.active_tool() == zipzi_editor_core::ToolId::BoneWeights
                        && let Some(bar) = self.brush_bar.as_ref()
                    {
                        App::notify(cx, bar.entity_id());
                    }
                    let refresh = if !update.model_changed
                        && ((moving && owner.editor.bone_chain_active_for(binding))
                            || previous.into_iter().chain(self.interaction).any(|token| {
                                token.kind == zipzi_editor_core::ViewportInteractionKind::CreateBone
                            })) {
                        ModelingRefresh::Surface
                    } else if pose_move
                        && self.interaction == pose
                        && pending_pose_edit
                            == owner
                                .editor
                                .document()
                                .is_some_and(|doc| doc.has_pending_edit())
                    {
                        if update.model_changed {
                            ModelingRefresh::PosePreview
                        } else {
                            ModelingRefresh::Surface
                        }
                    } else if newly_selected == Some(zipzi_editor_core::ObjectKind::Glue)
                        || selected_weight_mesh
                        || pose.is_some()
                        || self.interaction.is_some_and(|token| {
                            token.kind == zipzi_editor_core::ViewportInteractionKind::Pose
                        })
                    {
                        ModelingRefresh::Document
                    } else if update.model_changed || release_demand.is_some() {
                        if !moving {
                            ModelingRefresh::Document
                        } else if preview_move && let Some(token) = self.interaction {
                            ModelingRefresh::MeshPreview(token)
                        } else {
                            ModelingRefresh::Canvas
                        }
                    } else if moving {
                        ModelingRefresh::Overlay
                    } else {
                        ModelingRefresh::Status
                    };
                    self.refresh_modeling_input(
                        refresh, owner, trace, surface_id, surface, modifiers, window, cx,
                    );
                }
                Err(e) => {
                    self.discard_mesh_input();
                    self.interaction = self
                        .interaction
                        .filter(|token| owner.editor.viewport_interaction_valid(*token));
                    owner.set_edit_error(e.to_string(), cx);
                    owner.redraw(cx);
                }
            }
        });
    }
    fn route_constraint_input(
        owner: &mut EditorView,
        input: CanvasInput,
        frame: Option<&zipzi_editor_core::CanvasFrame>,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) -> bool {
        let Some(d) = owner.constraint_draft() else {
            return false;
        };
        let Some(frame) = frame else { return true };
        if d.sketching() {
            owner.path_sketch_input(input, frame, window, cx);
            return true;
        }
        match input {
            CanvasInput::Down { point, shift, .. } => {
                let at = frame.transform.to_model(point);
                let items = d.canvas_picks(&owner.editor, frame, point, shift);
                owner.pick_constraint_object(
                    items.first(),
                    Some([at.x.into(), at.y.into()]),
                    shift,
                    window,
                    cx,
                );
            }
            CanvasInput::Move {
                point,
                left_down: false,
                ..
            } => {
                let items = d.canvas_picks(&owner.editor, frame, point, modifiers.shift);
                owner.hover_constraint(items.into_iter().next(), cx);
            }
            CanvasInput::Leave => owner.hover_constraint(None, cx),
            _ => {}
        }
        true
    }

    fn modeling_input_barrier(
        &mut self,
        owner: &mut EditorView,
        input: CanvasInput,
        preview_move: bool,
        modifiers: Modifiers,
        cx: &mut Context<EditorView>,
    ) -> Option<PreviewDemand> {
        let modifiers_changed = preview_move
            && self
                .modeling_mut()
                .expect("Modeling input")
                .mesh_input
                .preview_modifiers
                != (modifiers.shift, modifiers.alt);
        match input {
            CanvasInput::Up { .. } => self
                .modeling_mut()
                .expect("Modeling input")
                .mesh_input
                .preview
                .drain_for_barrier(),
            CanvasInput::Down { .. }
            | CanvasInput::BrushResizeDown { .. }
            | CanvasInput::Cancel
            | CanvasInput::Move {
                left_down: false, ..
            } => {
                self.modeling_mut()
                    .expect("Modeling input")
                    .mesh_input
                    .preview
                    .invalidate();
                None
            }
            _ => {
                if (modifiers_changed || matches!(input, CanvasInput::ModifiersChanged { .. }))
                    && let Some(demand) = self
                        .modeling_mut()
                        .expect("Modeling input")
                        .mesh_input
                        .preview
                        .drain_for_barrier()
                {
                    demand.trace(demand.latest_input, "mesh_scene_modifier_barrier");
                    owner.redraw_canvas_for_input(cx, demand.latest_input);
                }
                None
            }
        }
    }

    fn dispatch_modeling_gesture(
        &self,
        owner: &mut EditorView,
        binding: zipzi_editor_core::ViewportBinding,
        input: CanvasInput,
        modifiers: Modifiers,
    ) -> Option<anyhow::Result<zipzi_editor_core::ViewportInputUpdate>> {
        Some(match input {
            CanvasInput::BrushResizeDown { point } => owner
                .editor
                .update_canvas_modifiers(
                    binding,
                    modifiers.shift,
                    modifiers.alt,
                    crate::settings::primary_modifier(modifiers),
                )
                .and_then(|_| owner.editor.begin_brush_size_gesture(binding, point)),
            CanvasInput::Down {
                point,
                shift,
                alt,
                primary,
            } => owner
                .editor
                .begin_canvas_gesture(binding, point, shift, alt, primary),
            input @ (CanvasInput::Move { .. } | CanvasInput::Up { .. })
                if self.interaction.is_some() =>
            {
                owner.editor.update_canvas_gesture_with_modifiers(
                    self.interaction.unwrap(),
                    input,
                    modifiers.shift,
                    modifiers.alt,
                )
            }
            input if self.interaction.is_some() => owner
                .editor
                .update_canvas_gesture(self.interaction.unwrap(), input),
            CanvasInput::Move { point, .. } => {
                // The pointer may enter this window with Alt already held.
                // Synchronize access feedback before picking its hovered handle.
                owner
                    .editor
                    .update_canvas_modifiers(
                        binding,
                        modifiers.shift,
                        modifiers.alt,
                        crate::settings::primary_modifier(modifiers),
                    )
                    .and_then(|_| owner.editor.hover_canvas(binding, Some(point)))
                    .map(|_| Default::default())
            }
            CanvasInput::Leave => owner
                .editor
                .hover_canvas(binding, None)
                .map(|_| Default::default()),
            CanvasInput::ModifiersChanged { shift, alt } => owner
                .editor
                .update_canvas_modifiers(
                    binding,
                    shift,
                    alt,
                    crate::settings::primary_modifier(modifiers),
                )
                .map(|_| Default::default()),
            _ => return None,
        })
    }

    fn refresh_modeling_input(
        &mut self,
        refresh: ModelingRefresh,
        owner: &mut EditorView,
        trace: u64,
        surface_id: EntityId,
        surface: WeakEntity<ViewportSurface>,
        modifiers: Modifiers,
        window: &mut Window,
        cx: &mut Context<EditorView>,
    ) {
        let sync_status = |cx: &mut Context<EditorView>, owner: &EditorView| {
            crate::workspace::status_bar::StatusBar::sync(&owner.feedback.bar, owner, cx);
        };
        match refresh {
            ModelingRefresh::Surface => App::notify(cx, surface_id),
            ModelingRefresh::Status => {
                sync_status(cx, owner);
                cx.notify();
            }
            ModelingRefresh::Overlay => {
                sync_status(cx, owner);
                owner.notify_canvas(cx);
            }
            ModelingRefresh::Canvas => owner.redraw_canvas_for_input(cx, trace),
            ModelingRefresh::MeshPreview(token) => {
                self.modeling_mut()
                    .expect("Modeling input")
                    .mesh_input
                    .preview_modifiers = (modifiers.shift, modifiers.alt);
                if self.offer_mesh_preview(token, trace, surface, window) {
                    owner.redraw_canvas_for_input(cx, trace);
                } else {
                    owner.notify_canvas(cx);
                    sync_status(cx, owner);
                }
            }
            ModelingRefresh::PosePreview => {
                owner.refresh_modeling_pose_preview(trace, Some(window), cx)
            }
            ModelingRefresh::Document => owner.redraw(cx),
        }
    }
}
