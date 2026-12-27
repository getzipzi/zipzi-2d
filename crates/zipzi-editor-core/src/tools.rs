//! Canvas interaction state machine. Object selection, component selection and
//! write targets are independent; a click never opens a model transaction.
mod access;
mod bone_weights;
mod brush_select;
pub(crate) use brush_select::SelectionStroke;
mod controls;
mod gesture;
mod glue;
mod hand;
mod hints;
mod inflate;
mod input;
mod lasso;
mod manual_mesh;
mod overlay;
pub(crate) mod region;
mod select;
pub(crate) mod selection;
pub use selection::CanvasObjectTarget;
mod transform_constraints;
pub use bone_weights::{BoneWeightControls, BoneWeightMode, WeightPie};
pub use brush_select::{BrushSelectionSettings, BrushShape};
pub use glue::{
    GlueBrushMode, GluePaintControls, OverlayGlueLabel, OverlayGlueWeight, OverlayGlueWeightMesh,
};
pub use hints::{HintAction, InteractionHint};
pub use inflate::BrushMode;
pub use manual_mesh::{ManualGlueControls, ManualMeshEdge, ManualMeshFeedback, ManualTool};

use crate::{
    CanvasScene, ComponentRef, Document, HitTarget, ObjectKind, ObjectRef, ViewportPoint,
    ViewportTransform,
};
use gesture::Gesture;
use std::sync::Arc;
use zipzi_core::state::DocumentState;

pub use overlay::{
    BoneHandleRestrictions, BoneTransformRing, CanvasGestureKind, CanvasSelectionOperation,
    GluePointState, OverlayBone, OverlayDeformer, OverlayGeometry, OverlayGlue, OverlayGluePoint,
    OverlayHandle, OverlayInteractionFeedback, OverlayMeshStyle, OverlayRotationBone,
    OverlaySelectionBrush, OverlaySelectionWeights, OverlaySnapshot, OverlayVertex,
    OverlayVertexKind,
};

pub(crate) const SELECTION_DRAG_DISTANCE: f32 = 3.;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolId {
    #[default]
    Select,
    Lasso,
    BrushSelect,
    BoneWeights,
    Glue,
    Hand,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DeformerVisibility {
    pub hide_unselected_warps: bool,
    pub hide_unselected_bone_controls: bool,
    pub ancestors: bool,
    pub all: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameVersion {
    pub binding: crate::ViewportBinding,
    pub scene: u64,
    pub viewport: u64,
    pub request: u64,
}
#[derive(Clone, Debug)]
pub struct CanvasFrame {
    pub version: FrameVersion,
    pub transform: ViewportTransform,
    pub geometry: Arc<CanvasScene>,
}
#[derive(Default)]
pub(crate) struct BrushPresets {
    pub selection: BrushSelectionSettings,
    pub glue: BrushSelectionSettings,
    pub bone: BrushSelectionSettings,
}
impl BrushPresets {
    fn for_tool_mut(&mut self, tool: ToolId) -> &mut BrushSelectionSettings {
        match tool {
            ToolId::Glue => &mut self.glue,
            ToolId::BoneWeights => &mut self.bone,
            _ => &mut self.selection,
        }
    }
}

#[derive(Default)]
pub(crate) struct BrushTools {
    pub(crate) presets: BrushPresets,
    pub(crate) selection_mode: BrushMode,
    pub(crate) glue_mode: GlueBrushMode,
}

#[derive(Default)]
pub(crate) struct BoneWeightTool {
    pub(crate) mode: BoneWeightMode,
    // An empty Animation selection must never fall back to the Modeling mesh.
    animation_selection: Option<Vec<ObjectRef>>,
    active_bone: Option<String>,
    // Only a bone explicitly picked in the hierarchy may be painted before it is bound.
    pending_mesh: Option<String>,
    pub(crate) binding: Option<bone_weights::BindSelection>,
}

#[derive(Default)]
pub(crate) struct WarpTool {
    pub(crate) show_grid: bool,
    pub(crate) whole: bool,
    pub(crate) frames: std::collections::HashMap<
        (crate::ViewportId, ObjectRef),
        crate::warp_frame::WarpFrameState,
    >,
}

#[derive(Default)]
pub struct ToolController {
    pub(crate) shortcut_preset: crate::ShortcutPreset,
    mesh_edit_colors: std::collections::HashMap<ObjectRef, usize>,
    pub(crate) hidden_deformer_viewports:
        std::collections::HashSet<(crate::ViewportId, crate::ControlKind)>,
    pub active: ToolId,
    selection_target: CanvasObjectTarget,
    pub deformer_visibility: DeformerVisibility,
    pub original_points: bool,
    pub(crate) brush_tools: BrushTools,
    pub(crate) bone_weights: BoneWeightTool,
    pub(crate) warp: WarpTool,
    pub(crate) component_weights: std::collections::HashMap<ComponentRef, f32>,
    pub(crate) pointer: Option<(crate::ViewportBinding, ViewportPoint)>,
    pub(crate) components: Vec<ComponentRef>,
    hovered: Option<HitTarget>,
    hovered_binding: Option<crate::ViewportBinding>,
    alt: bool,
    shift: bool,
    gesture: Option<Gesture>,
    manual: Option<manual_mesh::ManualMeshSession>,
    access_cache: std::sync::Mutex<Option<access::AccessCache>>,
    #[cfg(test)]
    access_builds: std::sync::atomic::AtomicUsize,
    #[cfg(test)]
    overlay_builds: std::sync::atomic::AtomicUsize,
}
impl ToolController {
    pub(crate) fn deformer_visibility_for(&self, frame: &CanvasFrame) -> DeformerVisibility {
        DeformerVisibility {
            hide_unselected_warps: self
                .hidden_deformer_viewports
                .contains(&(frame.version.binding.viewport, crate::ControlKind::Warp)),
            hide_unselected_bone_controls: self
                .hidden_deformer_viewports
                .contains(&(frame.version.binding.viewport, crate::ControlKind::Rotation)),
            ..self.deformer_visibility
        }
    }
    pub(crate) fn clear_hover(&mut self) {
        self.hovered = None;
        self.hovered_binding = None;
        self.pointer = None;
    }
    pub(crate) fn set_object_hover(
        &mut self,
        binding: crate::ViewportBinding,
        point: Option<ViewportPoint>,
        object: Option<ObjectRef>,
    ) {
        self.pointer = point.map(|p| (binding, p));
        self.hovered_binding = point.map(|_| binding);
        self.hovered = object.map(HitTarget::Object);
    }
    pub(crate) fn mesh_vertex_drag(&self) -> bool {
        self.manual.is_none()
            && matches!(&self.gesture,
            Some(Gesture::Controls(g)) if matches!(&g.target,
                HitTarget::Component(c) if c.object.kind == crate::ObjectKind::Mesh))
    }
    fn rotation_length_target(&self) -> Option<&crate::ObjectRef> {
        match &self.gesture {
            Some(Gesture::Controls(g)) if g.adjusting_bone_length() => Some(g.target.object()),
            Some(_) => None,
            None if self.alt => self.hovered.as_ref().and_then(|hit| match hit {
                HitTarget::DeformerHandle(object, crate::DeformerHandle::RotationScale) => {
                    Some(object)
                }
                _ => None,
            }),
            None => None,
        }
    }
    pub(crate) fn set_gesture_modifiers(&mut self, shift: bool, alt: bool) -> bool {
        let changed = self.alt != alt || self.shift != shift;
        self.alt = alt;
        self.shift = shift;
        self.gesture
            .as_mut()
            .is_some_and(|g| g.set_modifiers(shift, alt))
            | changed
    }
    pub(crate) fn warp_selection_gizmo(
        &self,
        document: &Document,
        frame: &CanvasFrame,
    ) -> Option<crate::deformer::WarpGizmos> {
        if self.active == ToolId::BoneWeights {
            return None;
        }
        if let Some(Gesture::Controls(gesture)) = &self.gesture {
            if let Some((object, info)) = gesture.frame_preview() {
                if gesture.press.version.binding.viewport == frame.version.binding.viewport {
                    let mut gizmos = gesture.press.warp_selection.clone().unwrap_or_default();
                    if let Some((_, gizmo)) = gizmos.items.iter_mut().find(|(o, _)| o == object) {
                        *gizmo = if gizmos.objects.is_empty() {
                            info.frame.gizmo(frame.transform)
                        } else {
                            info.frame.object_gizmo(frame.transform)
                        };
                    }
                    return Some(gizmos);
                }
            }
        }
        if let Some(frame) = self.object_selection_frame(document, frame) {
            return Some(frame);
        }
        let components: Vec<_> = self
            .components
            .iter()
            .filter(|c| {
                document.context().selections.contains(&c.object)
                    && frame.geometry.in_isolation_scope(&c.object)
                    && frame.geometry.control(&c.object.id).is_some_and(|control| {
                        control.kind == crate::ControlKind::Warp
                            && frame.geometry.control_visible(
                                control,
                                &document.context().selections,
                                self.active,
                                self.deformer_visibility_for(frame),
                            )
                    })
            })
            .cloned()
            .collect();
        let selection = (self.has_selected_points() || !self.warp.whole)
            .then(|| {
                frame
                    .geometry
                    .warp_selection_gizmo(&components, frame.transform)
            })
            .flatten();
        let local = selection.is_some();
        if !local && self.has_selected_points() {
            // An empty collection suppresses the default whole-Warp gizmo.
            return Some(crate::deformer::WarpGizmos::default());
        }
        let items = if let Some(selection) = selection {
            vec![(selection.object, selection.gizmo)]
        } else {
            frame
                .geometry
                .controls
                .iter()
                .filter(|c| {
                    c.kind == crate::ControlKind::Warp
                        && document.context().selections.contains(&c.object)
                        && frame.geometry.control_visible(
                            c,
                            &document.context().selections,
                            self.active,
                            self.deformer_visibility_for(frame),
                        )
                })
                .filter_map(|c| {
                    frame
                        .geometry
                        .deformer_gizmo(c, frame.transform)
                        .map(|g| (c.object.clone(), g))
                })
                .collect()
        };
        Some(crate::deformer::WarpGizmos {
            objects: vec![],
            local,
            adjusting: document
                .context()
                .selections
                .iter()
                .filter(|object| {
                    self.warp_frame_info(document, frame, object)
                        .is_some_and(|info| info.adjusting)
                })
                .cloned()
                .collect(),
            items: items
                .into_iter()
                .filter_map(|(object, gizmo)| {
                    if let Some(state) =
                        self.warp_frame_state(document, frame.version.binding.viewport, &object)
                    {
                        state
                            .info
                            .visible
                            .then(|| (object, state.info.frame.gizmo(frame.transform)))
                    } else {
                        Some((object, gizmo))
                    }
                })
                .collect(),
        })
    }
    pub(crate) fn hovered_binding(&self) -> Option<crate::ViewportBinding> {
        self.hovered_binding
    }
    pub(crate) fn interaction_viewport(&self) -> Option<crate::ViewportId> {
        if let Some(manual) = &self.manual {
            return manual.viewport();
        }
        self.gesture
            .as_ref()
            .map(|press| press.press().version.binding.viewport)
    }
    pub(crate) fn interaction_hints(&self) -> &'static [InteractionHint] {
        if self.gesture.is_none()
            && matches!(
                self.hovered,
                Some(HitTarget::DeformerHandle(
                    _,
                    crate::DeformerHandle::RotationScale
                ))
            )
        {
            return controls::BONE_TIP_HINTS;
        }
        self.gesture
            .as_ref()
            .map_or(controls::HINTS, Gesture::hints)
    }
    pub(crate) fn idle_hints(&self) -> &'static [InteractionHint] {
        if self.active == ToolId::BrushSelect
            && self.brush_tools.selection_mode == BrushMode::Deform
            && !self.manual_active()
        {
            return brush_select::DEFORM_HINTS;
        }
        if self.active == ToolId::BrushSelect
            && self.brush_tools.selection_mode == BrushMode::Inflate
            && !self.manual_active()
        {
            return inflate::HINTS;
        }
        if matches!(
            self.hovered,
            Some(HitTarget::DeformerHandle(
                _,
                crate::DeformerHandle::RotationScale
            ))
        ) {
            controls::BONE_TIP_HINTS
        } else {
            self.active.idle_hints()
        }
    }
    pub(crate) fn reconcile_component_weights(&mut self) {
        let selected: std::collections::HashSet<_> = self.components.iter().collect();
        self.component_weights.retain(|c, _| selected.contains(c));
    }
    pub fn dragging(&self) -> bool {
        self.gesture.is_some() || self.manual.as_ref().is_some_and(|mode| mode.dragging())
    }
    /// Completed poses from this control edit can lag subsequent pointer moves.
    /// The press fixes the authoring target; new gestures still require a current frame.
    pub(crate) fn accepts_drag_frame(&self, version: FrameVersion) -> bool {
        if let Some(manual) = &self.manual {
            return manual.accepts_frame(version);
        }
        self.gesture
            .as_ref()
            .is_some_and(|gesture| gesture.accepts_frame(version))
    }

    /// Clear ordinary tool projections. Document modes have an explicit lifecycle.
    pub fn clear_selection(&mut self) {
        self.components.clear();
        self.component_weights.clear();
        self.warp.frames.clear();
        self.hovered = None;
        self.hovered_binding = None;
        self.pointer = None;
    }
    pub(crate) fn retain_history_selection(
        &mut self,
        document: &Document,
        before: &DocumentState,
        after: &DocumentState,
    ) {
        if before.content_id() == after.content_id() {
            return;
        }
        self.clear_hover();
        self.warp.frames.clear();
        let objects = document.object_state_index();
        let mut compatible = std::collections::HashMap::new();
        // Geometry history keeps the current editor selection. A topology edit
        // can reuse a vertex ID or lattice slot for an entirely different point.
        self.components.retain(|component| {
            if let Some(&keep) = compatible.get(&component.object) {
                return keep;
            }
            let keep = objects.state(&component.object).visible()
                && same_component_layout(before, after, &component.object);
            compatible.insert(component.object.clone(), keep);
            keep
        });
    }
    pub fn reconcile(&mut self, document: &mut Document) {
        self.remember_target(document);
        if self
            .bone_weights
            .binding
            .as_ref()
            .is_some_and(|pick| !pick.current(document, self.weight_mesh(document)))
        {
            self.bone_weights.binding = None;
        }
        if self.bone_weights.pending_mesh.as_ref().is_some_and(|mesh| {
            self.weight_mesh(document)
                .is_none_or(|object| &object.id != mesh)
        }) {
            self.bone_weights.pending_mesh = None;
        }
        if matches!(&self.gesture, Some(Gesture::Glue(g)) if !g.current(document))
            || matches!(&self.gesture, Some(Gesture::BoneWeights(g)) if !g.current(document))
        {
            self.cancel(document);
        }
        if let Some(mode) = &mut self.manual {
            mode.reconcile(document);
        }
        let locks = document.object_state_index();
        let model = document.model();
        let selection = self
            .bone_weights
            .animation_selection
            .as_deref()
            .unwrap_or(&document.context().selections);
        self.components.retain(|c| {
            !locks.is_locked(&c.object)
                && selection.contains(&c.object)
                && match c.object.kind {
                    ObjectKind::Mesh => model.mesh(&c.object.id).is_some(),
                    ObjectKind::Deformer => {
                        model.transform(&c.object.id).is_some()
                            && document.deformer_controls_visible(&c.object.id)
                    }
                    _ => false,
                }
        });
        self.hovered = None;
        self.hovered_binding = None;
        self.reconcile_component_weights();
        self.prune_warp_frames(document);
    }
    pub fn cancel(&mut self, document: &mut Document) -> bool {
        let gesture = self.gesture.take();
        let original = gesture.as_ref().and_then(|g| {
            if let Gesture::Controls(g) = g {
                g.original_frame()
                    .map(|(o, i)| (g.press.version.binding.viewport, o.clone(), i))
            } else {
                None
            }
        });
        let brush = self.brush_tools.presets.for_tool_mut(self.active);
        let changed = gesture.is_some_and(|g| {
            g.cancel(
                document,
                &mut self.components,
                brush,
                &mut self.component_weights,
            )
        }) | self
            .manual
            .as_mut()
            .is_some_and(|mode| mode.cancel(document));
        if let Some((viewport, object, info)) = original {
            self.set_warp_frame(document, viewport, object, info);
        }
        self.hovered = None;
        self.hovered_binding = None;
        self.pointer = None;
        changed
    }
    pub fn set_tool(&mut self, tool: ToolId, document: &mut Document) -> bool {
        let changed = self.cancel(document);
        if tool != ToolId::BoneWeights {
            self.bone_weights.binding = None;
            self.bone_weights.pending_mesh = None;
        }
        let preserve_components = self.active.preserves_components(tool);
        let from_brush = matches!(self.active, ToolId::BrushSelect | ToolId::BoneWeights);
        self.active = tool;
        if !preserve_components || (from_brush && !self.show_points(document)) {
            self.clear_selection();
        } else if matches!(tool, ToolId::BrushSelect | ToolId::BoneWeights) {
            let model = document.model();
            self.components
                .retain(|component| match component.object.kind {
                    ObjectKind::Mesh => true,
                    ObjectKind::Deformer => {
                        crate::warp_bezier::component(component.id).is_none()
                            && model
                                .transform(&component.object.id)
                                .is_some_and(|transform| {
                                    matches!(transform.data, zipzi_core::TransformData::Warp(_))
                                })
                    }
                    _ => false,
                });
        }
        self.reconcile_component_weights();
        changed
    }
    pub fn manual_active(&self) -> bool {
        self.manual.is_some()
    }
    pub fn manual_editable(&self) -> bool {
        self.manual.as_ref().is_some_and(|mode| mode.editable())
    }
    pub fn manual_tool(&self) -> Option<ManualTool> {
        self.manual.as_ref().map(|mode| mode.tool())
    }
    pub fn manual_target(&self) -> Option<&crate::ManualMeshTarget> {
        self.manual.as_ref().map(|mode| mode.target())
    }
    pub fn manual_targets(&self) -> Vec<crate::ManualMeshTarget> {
        self.manual
            .as_ref()
            .map_or_else(Vec::new, |mode| mode.targets())
    }
    pub(crate) fn manual_glue_controls(
        &self,
        document: &Document,
        frame: Option<&CanvasFrame>,
    ) -> Option<ManualGlueControls> {
        self.manual.as_ref()?.glue_controls(document, frame)
    }
    pub(crate) fn set_manual_glue_target(&mut self, target: Option<String>) {
        if let Some(mode) = &mut self.manual {
            mode.set_glue_target(target);
        }
    }
    pub(crate) fn toggle_manual_glue_insert(&mut self) {
        if let Some(mode) = &mut self.manual {
            mode.toggle_glue_insert();
        }
    }
    pub(crate) fn edit_manual_glue(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
        bind: bool,
    ) -> anyhow::Result<bool> {
        self.manual
            .as_mut()
            .map_or(Ok(false), |mode| mode.edit_glue(document, frame, bind))
    }
    pub fn manual_target_at(
        &self,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> Option<&crate::ManualMeshTarget> {
        self.manual
            .as_ref()
            .map(|mode| mode.target_at(frame, point))
    }
    pub fn activate_manual_target(
        &mut self,
        document: &mut Document,
        frame: &CanvasFrame,
        point: ViewportPoint,
    ) -> bool {
        self.manual
            .as_mut()
            .is_some_and(|mode| mode.activate_at(document, frame, point))
    }
    pub fn manual_edge_at(
        &self,
        frame: &CanvasFrame,
        point: crate::ViewportPoint,
    ) -> Option<crate::ManualMeshEdge> {
        self.manual.as_ref()?.edge_at(frame, point)
    }
    pub(crate) fn manual_viewport(&self) -> Option<crate::ViewportId> {
        self.manual.as_ref().and_then(|m| m.edit_viewport())
    }
    pub(crate) fn manual_uv_plane(&self, viewport: crate::ViewportId) -> bool {
        self.manual
            .as_ref()
            .is_some_and(|m| m.source_view() && m.edit_viewport() == Some(viewport))
    }
    pub(crate) fn bind_manual_viewport(&mut self, viewport: crate::ViewportId) {
        if let Some(m) = &mut self.manual {
            m.bind_viewport(viewport);
        }
    }
    pub fn manual_source_view(&self) -> bool {
        self.manual.as_ref().is_some_and(|mode| mode.source_view())
    }
    pub fn toggle_manual_source_view(&mut self) {
        if let Some(mode) = &mut self.manual {
            mode.toggle_source_view();
        }
    }
    pub fn refresh_manual_source(&mut self, document: &Document) -> anyhow::Result<()> {
        if let Some(mode) = &mut self.manual {
            mode.refresh_source(document)?;
        }
        Ok(())
    }
    pub fn after_manual_generation(&mut self, document: &Document) -> anyhow::Result<()> {
        if let Some(mode) = &mut self.manual {
            mode.refresh_source(document)?;
            mode.clear_active_selection();
        }
        Ok(())
    }
    pub fn enter_manual(&mut self, document: &mut Document, targets: Vec<crate::ManualMeshTarget>) {
        self.set_tool(ToolId::Select, document);
        self.clear_selection();
        let colors = targets
            .iter()
            .map(|target| {
                let next = self.mesh_edit_colors.len();
                *self
                    .mesh_edit_colors
                    .entry(target.object.clone())
                    .or_insert(next)
            })
            .collect();
        self.manual = Some(manual_mesh::ManualMeshSession::with_colors(
            targets, document, colors,
        ));
    }
    pub(crate) fn pin_mesh_outlines(&mut self, frame: &crate::CanvasFrame) {
        if let Some(manual) = &mut self.manual {
            manual.pose_reference = manual
                .targets()
                .into_iter()
                .filter_map(|target| {
                    let mesh = frame.geometry.mesh(&target.object.id)?;
                    Some((target.object, mesh.boundary().collect()))
                })
                .collect();
        }
    }
    pub fn manual_color_index(&self, object: &ObjectRef) -> Option<usize> {
        self.mesh_edit_colors.get(object).copied()
    }
    pub fn set_manual_tool(&mut self, tool: ManualTool, document: &mut Document) {
        self.cancel(document);
        if let Some(mode) = &mut self.manual {
            self.active = ToolId::Select;
            mode.set_tool(tool);
        }
    }
    pub fn exit_manual(&mut self, document: &mut Document) {
        self.cancel(document);
        self.manual = None;
    }
    pub fn settle_manual(&mut self, document: &mut Document) -> anyhow::Result<bool> {
        self.manual
            .as_mut()
            .map_or(Ok(false), |mode| mode.settle(document))
    }
    pub fn manual_select_all(&mut self, document: &Document) -> bool {
        if let Some(mode) = &mut self.manual {
            mode.select_all(document);
            return true;
        }
        false
    }
    pub fn manual_delete_selection(&mut self, document: &mut Document) -> anyhow::Result<bool> {
        self.manual
            .as_mut()
            .map_or(Ok(false), |mode| mode.delete_selection(document))
    }
}
fn same_component_layout(
    before: &DocumentState,
    after: &DocumentState,
    object: &ObjectRef,
) -> bool {
    let id = &object.id;
    match object.kind {
        ObjectKind::Mesh => before
            .mesh(id)
            .zip(after.mesh(id))
            .is_some_and(|(old, new)| {
                old.vertex_ids == new.vertex_ids
                    && old.uvs == new.uvs
                    && old.triangles == new.triangles
            }),
        ObjectKind::Deformer => {
            let Some((old, new)) = before.transform(id).zip(after.transform(id)) else {
                return false;
            };
            let Some((old_warp, new_warp)) = old.warp().zip(new.warp()) else {
                return old.rotation().is_some() && new.rotation().is_some();
            };
            if (old_warp.rows, old_warp.columns) != (new_warp.rows, new_warp.columns) {
                return false;
            }
            let default_grid = |transform: &zipzi_core::Transform| {
                transform
                    .warp_authoring
                    .as_ref()
                    .and_then(|s| s.bezier_grid)
                    .map_or((1, 1), |grid| (grid.rows, grid.columns))
            };
            let grid = |bezier: &Option<zipzi_core::WarpBezier>, fallback| {
                bezier
                    .as_ref()
                    .map_or(fallback, |grid| (grid.rows, grid.columns))
            };
            let old_default = default_grid(old);
            let new_default = default_grid(new);
            // A point edit can materialize an implicit controller. Compare
            // its dimensions, including the implicit default, rather than its presence.
            let keyform_grids = |model: &DocumentState, fallback| match model
                .binding_for_scene(id)
                .map(|binding| &binding.track)
            {
                Some(zipzi_core::SceneTrack::Warp { keyforms, .. }) => keyforms
                    .iter()
                    .map(|form| grid(&form.bezier, fallback))
                    .collect::<Vec<_>>(),
                _ => Vec::new(),
            };
            grid(&old_warp.bezier, old_default) == grid(&new_warp.bezier, new_default)
                && keyform_grids(before, old_default) == keyform_grids(after, new_default)
        }
        _ => false,
    }
}

#[derive(Clone, Copy, Debug)]
pub enum CanvasInput {
    /// Elapsed time for a captured continuous brush. Pointer events alone never add time.
    BrushTick {
        elapsed: std::time::Duration,
    },
    /// Start a size-only gesture. The same capture/rollback rules apply as painting.
    BrushResizeDown {
        point: ViewportPoint,
    },
    Down {
        point: ViewportPoint,
        shift: bool,
        alt: bool,
        /// Platform primary modifier (Command on macOS), captured on press.
        primary: bool,
    },
    /// Move with the most recent transform modifiers. Native pointer callers
    /// supply current keys through `update_canvas_gesture_with_modifiers`.
    Move {
        point: ViewportPoint,
        left_down: bool,
    },
    Up {
        point: ViewportPoint,
    },
    /// Transform constraints change immediately, even with a stationary pointer.
    ModifiersChanged {
        shift: bool,
        alt: bool,
    },
    Cancel,
    Leave,
}

/// Guidance for an active viewport navigation capture.
pub fn navigation_hints() -> &'static [InteractionHint] {
    hand::CAPTURE_HINTS
}
