//! Overlay data and construction from the displayed scene and current gesture.
use super::{CanvasFrame, ToolController};
use crate::picking::ControlDisplayMode;
use crate::{
    ComponentRef, ControlKind, Document, HitTarget, ModelPoint, ObjectKind, ObjectRef,
    ViewportPoint,
};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayVertex {
    pub id: u32,
    pub position: ViewportPoint,
    pub selected: bool,
    pub hovered: bool,
    pub kind: OverlayVertexKind,
    pub editable: bool,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum OverlayVertexKind {
    #[default]
    Mesh,
    WarpGrid,
    Warp,
    RotationCenter,
    RotationTip,
}
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayDeformer {
    pub display_color: Option<[u8; 3]>,
    pub outline_only: bool,
    pub kind: ControlKind,
    pub lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub selected: bool,
    pub hovered: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayBone {
    /// Screen-space radians, including the authored rotation offset.
    pub icon_angle: f32,
    pub icon_size: f32,
    /// Evaluated local Y scale controls shaft width and custom glyph size.
    pub scale_y: f32,
    /// Child-before-parent order for the authored control icons.
    pub icon_order: usize,
    pub constrained: bool,
    /// Logical pixels per model unit for the shaft and joint artwork.
    pub zoom: f32,
    /// IK targets and IK icons are drawn above the other scene controls.
    pub foreground: bool,
    pub color: Option<u32>,
    pub display_color: Option<[u8; 3]>,
    pub icon: String,
    pub origin: ViewportPoint,
    pub tip: ViewportPoint,
    pub selected: bool,
    pub hovered: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayRotationBone {
    pub display_color: Option<[u8; 3]>,
    pub points: [ViewportPoint; 4],
    pub scale: f32,
    pub selected: bool,
    pub hovered: bool,
}
impl OverlayRotationBone {
    pub fn outline(&self) -> [(ViewportPoint, ViewportPoint); 4] {
        std::array::from_fn(|i| (self.points[i], self.points[(i + 1) % 4]))
    }
}
/// Glue endpoints and the selectable binding controls shown during Mesh Edit.
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayGlue {
    pub pairs: Vec<(ViewportPoint, ViewportPoint)>,
    pub points: Vec<OverlayGluePoint>,
    pub selected: bool,
    pub hovered: bool,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GluePointState {
    Reference,
    Restricted,
    Editable,
    Binding,
}
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayGluePoint {
    pub position: ViewportPoint,
    pub state: GluePointState,
    pub selected: bool,
    pub hovered: bool,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoneTransformRing {
    pub origin: ViewportPoint,
    pub radius: f32,
    /// Unit vector pointing toward the bone tip in viewport space.
    pub direction: [f32; 2],
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct BoneHandleRestrictions {
    pub translate: Option<String>,
    pub rotate: Option<String>,
    pub scale_x: Option<String>,
    pub scale_y: Option<String>,
    pub length: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlaySnapshot {
    pub geometry: std::sync::Arc<OverlayGeometry>,
    pub feedback: OverlayInteractionFeedback,
}

impl std::ops::Deref for OverlaySnapshot {
    type Target = OverlayGeometry;

    fn deref(&self) -> &Self::Target {
        &self.geometry
    }
}

impl std::ops::DerefMut for OverlaySnapshot {
    fn deref_mut(&mut self) -> &mut Self::Target {
        std::sync::Arc::make_mut(&mut self.geometry)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayGeometry {
    pub selection_weights: Option<OverlaySelectionWeights>,
    /// Brush footprint in viewport logical pixels, shared by painting and inflation.
    pub selection_brush: Option<OverlaySelectionBrush>,
    pub vertices: Vec<OverlayVertex>,
    /// Per-mesh ownership colors in a multi-mesh topology editing session.
    pub mesh_styles: Vec<OverlayMeshStyle>,
    /// Mesh topology; controls retain their own semantic line groups below.
    pub lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub automatic_lines: Vec<(ViewportPoint, ViewportPoint)>,
    /// Selected mesh and group boundaries.
    pub accent_lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub hover_lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub reference_lines: Vec<(ViewportPoint, ViewportPoint)>,
    /// Source image extent, distinct from editable mesh topology.
    pub image_bounds: Vec<(ViewportPoint, ViewportPoint)>,
    pub deformers: Vec<OverlayDeformer>,
    pub glues: Vec<OverlayGlue>,
    pub glue_weights: Vec<super::OverlayGlueWeight>,
    pub glue_weight_meshes: Vec<super::OverlayGlueWeightMesh>,
    pub glue_weight_opacity: f32,
    /// Bone colors identify skin influences. The active influence uses the normal bone hover highlight.
    pub editing_bone_weights: bool,
    pub weight_pies: Vec<super::WeightPie>,
    /// Normalized bone-weight blend at each displayed vertex, packed as RGBA8.
    pub weight_triangles: Vec<[(ViewportPoint, u32); 3]>,
    pub marquee: Option<(ViewportPoint, ViewportPoint)>,
    /// Sampled freehand path, including the current pointer position.
    pub lasso: Vec<ViewportPoint>,
    /// Local scale frame in end, upper side, lower side order.
    pub bone_scale_edges: Option<[(ViewportPoint, ViewportPoint); 3]>,
    /// Setup length grip position and editability.
    pub bone_length_handle: Option<(ViewportPoint, bool)>,
    /// Topmost transform ring around the selected bone in logical viewport pixels.
    pub bone_ring: Option<BoneTransformRing>,
    pub gizmo_lines: Vec<(ViewportPoint, ViewportPoint)>,
    /// Bezier curves remain a backdrop to the stronger tangent controls.
    pub bezier_lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub bezier_tangents: Vec<(ViewportPoint, ViewportPoint)>,
    /// Outer Warp transform frame, distinct from its lattice and Bezier tangents.
    pub warp_frame_lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub bones: Vec<OverlayBone>,
    /// From each visible child root to its visible parent tip in Create Bones.
    pub bone_parent_links: Vec<(ViewportPoint, ViewportPoint)>,
    pub rotation_bones: Vec<OverlayRotationBone>,
    pub guide_lines: Vec<(ViewportPoint, ViewportPoint)>,
    pub handles: Vec<OverlayHandle>,
    pub origin_crosshair: Option<ViewportPoint>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct OverlayInteractionFeedback {
    /// The operation owned by this viewport's captured gesture, independent of live keys.
    pub active_gesture: Option<CanvasGestureKind>,
    /// Actual selection semantics; captured operations keep their press-time value.
    pub selection_operation: Option<CanvasSelectionOperation>,
    pub brush_mode: super::BrushMode,
    /// Name of the object beneath the pointer in this presented viewport.
    pub hovered_object_label: Option<String>,
    pub manual_mesh_feedback: Option<super::ManualMeshFeedback>,
    /// Referenced Glue endpoints can move and connect, but cannot be deleted.
    pub manual_mesh_delete_unavailable: bool,
    pub constraint_labels: Vec<(ViewportPoint, String)>,
    pub constraint_captured: bool,
    pub glue_labels: Vec<super::OverlayGlueLabel>,
    pub unavailable: Option<String>,
    /// Surface this restriction only after an edit attempt, not during pose previews.
    pub unavailable_on_edit_only: bool,
    pub target_label: Option<String>,
    pub blend_shape_target: bool,
    /// Zero denotes the whole Warp; a positive count denotes the selected controls.
    pub warp_transform_points: Option<usize>,
    pub warp_frame_adjusting: bool,
    pub warp_bezier_mode: Option<zipzi_core::WarpBezierEditMode>,
    pub deformer_keep_children: bool,
    /// Control supplying the hovered or captured handle/component's orientation.
    pub active_control_kind: Option<ControlKind>,
    /// Screen-space frame orientation, or bone-axis direction for Rotation controls.
    pub active_handle_radians: f32,
    /// Context for a hovered control, separate from edit errors and parameter previews.
    pub point_unavailable: Option<String>,
    /// Operation available at the pointer on the selected bone.
    pub bone_handle_hint: Option<CanvasGestureKind>,
    pub bone_handle_restrictions: BoneHandleRestrictions,
    pub rotation_length_adjusting: bool,
    pub interaction_label: Option<String>,
    pub pose_label: Option<String>,
    pub pose_handle_label: Option<(ViewportPoint, String)>,
    pub active_handle: Option<crate::DeformerHandle>,
    /// A component under the pointer, or captured by the current edit.
    pub active_component: Option<ComponentRef>,
}
/// Actual captured canvas operations. Rendering clients choose their own cursor artwork.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasGestureKind {
    BoxSelect,
    LassoSelect,
    BrushSelect,
    BrushResize,
    BrushInflate,
    BrushGlue,
    BrushWeights,
    Move,
    Rotate,
    Scale,
    BoneLength,
    MeshAdd,
    MeshDelete,
    MeshConnect,
    MeshFixEdge,
    Unavailable,
    Cancelled,
}
/// Selection feedback shared by canvas tools, without widget or cursor dependencies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CanvasSelectionOperation {
    Replace,
    Add,
    Remove,
    Toggle,
}
impl From<super::region::SelectionOperation> for CanvasSelectionOperation {
    fn from(operation: super::region::SelectionOperation) -> Self {
        match operation {
            super::region::SelectionOperation::Replace => Self::Replace,
            super::region::SelectionOperation::Add => Self::Add,
            super::region::SelectionOperation::Remove => Self::Remove,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlaySelectionBrush {
    pub position: ViewportPoint,
    pub radius: f32,
    pub operation: CanvasSelectionOperation,
    pub shape: super::BrushShape,
    pub angle: f32,
}
#[derive(Clone, Debug, PartialEq)]
pub struct OverlaySelectionWeights {
    pub color: [f32; 4],
    pub points: Vec<(ViewportPoint, f32, OverlayVertexKind)>,
    pub triangles: Vec<([ViewportPoint; 3], [f32; 3])>,
}
impl OverlaySelectionWeights {
    pub(crate) fn add_mesh(
        &mut self,
        mesh: &crate::picking::MeshGeometry,
        t: crate::ViewportTransform,
        weight: impl Fn(u32) -> f32,
    ) {
        let positions: std::collections::HashMap<_, _> = mesh
            .vertices
            .iter()
            .map(|(id, p)| (*id, t.to_viewport(*p)))
            .collect();
        for &(id, model_position) in &mesh.vertices {
            let position = t.to_viewport(model_position);
            let w = weight(id);
            if w > 0. {
                self.points.push((position, w, OverlayVertexKind::Mesh));
            }
        }
        for ids in mesh.triangles.iter() {
            let w = ids.map(|id| weight(id));
            if w.iter().any(|w| *w > 0.) {
                if let [Some(a), Some(b), Some(c)] = ids.map(|id| positions.get(&id).copied()) {
                    self.triangles.push(([a, b, c], w));
                }
            }
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct OverlayHandle {
    pub movement: bool,
    /// A Bezier tangent endpoint, distinct from transform-frame handles.
    pub tangent: bool,
    pub rotation: bool,
    pub position: ViewportPoint,
    pub round: bool,
    pub hovered: bool,
    pub selected: bool,
    pub editable: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OverlayMeshStyle {
    pub object: ObjectRef,
    pub color_index: Option<usize>,
    pub display_color: Option<[u8; 3]>,
    pub vertices: std::ops::Range<usize>,
    pub lines: std::ops::Range<usize>,
    pub automatic_lines: std::ops::Range<usize>,
    pub accent_lines: std::ops::Range<usize>,
    pub hover_lines: std::ops::Range<usize>,
}

impl OverlayMeshStyle {
    fn for_display_color(object: &ObjectRef, color: [u8; 3]) -> Self {
        Self {
            object: object.clone(),
            color_index: None,
            display_color: Some(color),
            vertices: 0..0,
            lines: 0..0,
            automatic_lines: 0..0,
            accent_lines: 0..0,
            hover_lines: 0..0,
        }
    }
}
impl ToolController {
    pub(super) fn brush_footprint(
        &self,
        frame: &CanvasFrame,
        settings: super::BrushSelectionSettings,
        operation: CanvasSelectionOperation,
    ) -> Option<OverlaySelectionBrush> {
        let (binding, pointer) = self.pointer?;
        if binding != frame.version.binding {
            return None;
        }
        let position = match &self.gesture {
            Some(super::gesture::Gesture::BrushSelect(g)) if g.resizing => g.press.point,
            _ => pointer,
        };
        Some(OverlaySelectionBrush {
            position,
            radius: settings.diameter / 2.,
            shape: settings.shape,
            angle: settings.angle,
            operation,
        })
    }

    fn overlay_selection<'a>(
        &self,
        document: &'a Document,
        scene: &crate::CanvasScene,
    ) -> std::borrow::Cow<'a, [ObjectRef]> {
        if scene.isolation_scope.is_some() {
            std::borrow::Cow::Owned(
                document
                    .context()
                    .selections
                    .iter()
                    .filter(|object| scene.in_isolation_scope(object))
                    .cloned()
                    .collect(),
            )
        } else {
            std::borrow::Cow::Borrowed(&document.context().selections)
        }
    }

    /// Status queries share the edit capabilities, without producing screen geometry.
    pub(crate) fn notice(&self, document: &Document, frame: &CanvasFrame) -> Option<String> {
        if let Some(manual) = &self.manual {
            return manual.diagnostic().map(str::to_owned);
        }
        if self.active == super::ToolId::Glue {
            return self
                .glue_paint_controls(document, Some(frame))
                .and_then(|controls| controls.diagnostic)
                .map(|status| status.message);
        }
        let scene = &frame.geometry;
        let selection = self.overlay_selection(document, scene);
        if let Err(error) = document.ensure_editable(&selection) {
            return Some(error.to_string());
        }
        if self.active == super::ToolId::BoneWeights || self.rotation_length_target().is_some() {
            return None;
        }
        let access = self.edit_access(document, scene, &selection);
        let meshes = selection
            .iter()
            .filter(|r| r.kind == ObjectKind::Mesh && scene.mesh_visible(&r.id));
        let controls = scene
            .controls
            .iter()
            .filter(|c| {
                c.kind != ControlKind::Glue
                    && selection.contains(&c.object)
                    && scene.control_visible(
                        c,
                        &selection,
                        self.active,
                        self.deformer_visibility_for(frame),
                    )
            })
            .map(|c| &c.object);
        meshes
            .chain(controls)
            .filter_map(|r| access.object(r))
            .filter_map(|object| {
                object
                    .restriction
                    .as_ref()
                    .map(|reason| (reason, object.on_edit_only))
            })
            .last()
            .filter(|(_, on_edit_only)| !on_edit_only)
            .map(|(reason, _)| reason.to_string())
    }

    pub(crate) fn hover_hint(&self, document: &Document, frame: &CanvasFrame) -> Option<String> {
        if self.hovered_binding != Some(frame.version.binding) {
            return None;
        }
        let target = self.hovered.as_ref()?;
        if self.rotation_length_target() == Some(target.object()) {
            return document
                .ensure_editable(std::slice::from_ref(target.object()))
                .err()
                .map(|e| e.to_string());
        }
        let selection = self.overlay_selection(document, &frame.geometry);
        let access = self.edit_access(document, &frame.geometry, &selection);
        match target {
            HitTarget::Component(component) => access.probe(component)?.err().map(str::to_owned),
            HitTarget::DeformerHandle(..) | HitTarget::RotationHandle(..) => access
                .object_restriction(target.object())
                .map(str::to_owned),
            _ => None,
        }
    }

    pub fn overlay(&self, document: &Document, frame: &CanvasFrame) -> OverlaySnapshot {
        self.overlay_for_mode(document, frame, None)
    }

    pub(crate) fn overlay_for_mode(
        &self,
        document: &Document,
        frame: &CanvasFrame,
        create_bones: Option<&crate::viewport::BoneChain>,
    ) -> OverlaySnapshot {
        if let Some(manual) = &self.manual {
            return manual.overlay(document, frame, self.shift, self.alt);
        }
        #[cfg(test)]
        self.overlay_builds
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        #[cfg(feature = "bench-instrumentation")]
        let _span = zipzi_core::benchmark::span("overlay.total");
        let scene = &frame.geometry;
        let model = document.model();
        let display_color = |object: &ObjectRef| {
            crate::property::display_color::read(&model, object.kind, &object.id)
        };
        let t = frame.transform;
        let weight_controls = (self.active == super::ToolId::BoneWeights
            && self.bone_weights.binding.is_none())
        .then(|| self.bone_weight_controls(document))
        .flatten();
        let visibility = self.deformer_visibility_for(frame);
        let deformer_handles = !matches!(
            self.active,
            super::ToolId::BrushSelect | super::ToolId::BoneWeights
        );
        let warp_selection = deformer_handles
            .then(|| self.warp_selection_gizmo(document, frame))
            .flatten();
        let selection = self.overlay_selection(document, scene);
        let selection = selection.as_ref();
        let hovered_target = self
            .hovered
            .clone()
            .filter(|_| self.hovered_binding == Some(frame.version.binding));
        let mut out = OverlaySnapshot {
            geometry: crate::OverlayGeometry {
                editing_bone_weights: self.active == super::ToolId::BoneWeights,
                ..Default::default()
            }
            .into(),
            feedback: crate::OverlayInteractionFeedback {
                active_gesture: self
                    .gesture
                    .as_ref()
                    .filter(|g| g.press().version.binding == frame.version.binding)
                    .map(super::gesture::Gesture::kind),
                ..Default::default()
            },
            ..Default::default()
        };
        if (self.active == super::ToolId::Select
            || weight_controls.is_some()
            || self.bone_weights.binding.is_some())
            && !scene.skeleton.bones.is_empty()
        {
            let states = document.object_state_index();
            let mut selected_bones: HashSet<_> = selection
                .iter()
                .filter(|o| o.kind == ObjectKind::Bone)
                .collect();
            for slot in selection.iter().filter(|o| o.kind == ObjectKind::Slot) {
                if let Some((bone, mesh)) = scene.skeleton.slots.get(&slot.id) {
                    selected_bones.insert(bone);
                    if let Some(mesh) = mesh
                        .as_ref()
                        .filter(|id| scene.mesh_visible(id))
                        .and_then(|id| scene.mesh(id))
                    {
                        out.accent_lines.extend(
                            mesh.boundary()
                                .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                        );
                    }
                }
            }
            let mut endpoints = std::collections::HashMap::new();
            let hovered_bone = if let Some(controls) = &weight_controls {
                self.pointer
                    .filter(|(binding, _)| {
                        *binding == frame.version.binding
                            && self.gesture.is_none()
                            && !self.alt
                            && !self.shift
                    })
                    .and_then(|(_, p)| self.weight_bone_hit(document, frame, controls, p))
            } else {
                hovered_target.as_ref().map(|hit| hit.object().clone())
            };
            for bone in &scene.skeleton.bones {
                let object = &bone.object;
                let selected = if let Some(pick) = &self.bone_weights.binding {
                    if !pick.available.contains(&object.id) {
                        continue;
                    }
                    pick.chosen.contains(&object.id) || pick.bound.contains(&object.id)
                } else if let Some(controls) = &weight_controls {
                    if !controls.colors.contains_key(&object.id) {
                        continue;
                    }
                    controls.active == object.id
                } else {
                    selected_bones.contains(object)
                };
                if (self.bone_weights.binding.is_some()
                    || !visibility.hide_unselected_bone_controls
                    || selected)
                    && scene.in_isolation_scope(object)
                    && states.state(object).visible()
                {
                    let mut shape =
                        bone.overlay(t, selected, hovered_bone.as_ref() == Some(object));
                    shape.display_color = display_color(object);
                    if let Some(controls) = &weight_controls
                        && let Some(&rgb) = controls.colors.get(&object.id)
                    {
                        shape.color = Some(rgb << 8 | shape.color.unwrap_or(255) & 255);
                    }
                    if create_bones.is_some() {
                        endpoints.insert(bone.object.id.as_str(), (shape.origin, shape.tip));
                    }
                    out.bones.push(shape);
                }
            }
            if let Some(chain) = create_bones {
                chain.add_parent_links(frame, &endpoints, &mut out);
            }
        }
        out.feedback.glue_labels = self.glue_labels(document, frame);
        if self.active == super::ToolId::Glue {
            let model = document.model();
            if let Some(glue) =
                super::glue::active_glue(document).and_then(|object| model.glue(&object.id))
            {
                if let Some(reason) = self
                    .glue_paint_controls(document, Some(frame))
                    .and_then(|controls| controls.diagnostic)
                {
                    out.feedback.point_unavailable = Some(reason.message);
                }
                if out
                    .feedback
                    .glue_labels
                    .iter()
                    .any(|label| label.object.id == glue.id)
                {
                    out.glue_weight_meshes = self.glue_weight_meshes(glue, frame);
                    out.glue_weights = glue
                        .pairs
                        .iter()
                        .filter_map(|pair| {
                            Some(super::OverlayGlueWeight {
                                a: super::glue::endpoint(
                                    frame,
                                    glue.mesh_a_id.as_str(),
                                    pair.vertex_a?,
                                )?,
                                b: super::glue::endpoint(
                                    frame,
                                    glue.mesh_b_id.as_str(),
                                    pair.vertex_b?,
                                )?,
                                weights: [pair.weight_a, pair.weight_b],
                            })
                        })
                        .collect();
                }
            }
            let settings = self.brush_tools.presets.glue;
            out.glue_weight_opacity = settings.color[3];
            let operation = if self.shift {
                CanvasSelectionOperation::Remove
            } else {
                CanvasSelectionOperation::Replace
            };
            out.selection_brush =
                self.brush_footprint(frame, settings, operation)
                    .filter(|brush| {
                        out.feedback.point_unavailable.is_none()
                            && super::glue::active_glue(document).is_some()
                            && !out
                                .feedback
                                .glue_labels
                                .iter()
                                .any(|label| label.hit(brush.position))
                    });
        }
        out.feedback.selection_operation = if let Some(gesture) = self
            .gesture
            .as_ref()
            .filter(|g| g.press().version.binding == frame.version.binding)
        {
            gesture.selection_operation()
        } else if self.active == super::ToolId::BrushSelect {
            (self.brush_tools.selection_mode == super::BrushMode::Select).then(|| {
                super::region::SelectionOperation::from_modifiers(self.shift, self.alt).into()
            })
        } else if let Some(HitTarget::Component(component)) = &hovered_target {
            let rotation_center = component.id == 0
                && scene
                    .control(&component.object.id)
                    .is_some_and(|control| control.kind == ControlKind::Rotation);
            if self.alt && !rotation_center {
                Some(CanvasSelectionOperation::Remove)
            } else if self.shift && self.components.contains(component) {
                Some(CanvasSelectionOperation::Toggle)
            } else {
                None
            }
        } else if self.active == super::ToolId::Lasso {
            let operation = super::region::SelectionOperation::from_modifiers(self.shift, self.alt);
            Some(
                if operation == super::region::SelectionOperation::Add
                    && matches!(&hovered_target, Some(HitTarget::Object(object)) if selection.contains(object))
                    && !Self::component_surface(
                        scene,
                        selection,
                        hovered_target.as_ref(),
                        &document.object_state_index(),
                    )
                {
                    CanvasSelectionOperation::Toggle
                } else {
                    operation.into()
                },
            )
        } else {
            None
        };
        out.highlight_object(
            &model,
            scene,
            t,
            hovered_target.as_ref().map(HitTarget::object),
            selection,
            self.active,
            visibility,
        );
        out.feedback.warp_frame_adjusting = deformer_handles
            && (self
                .gesture
                .as_ref()
                .is_some_and(|g| g.press().adjust_frame)
                || warp_selection
                    .as_ref()
                    .is_some_and(|g| !g.adjusting.is_empty()));
        if self.original_points {
            out.feedback.interaction_label =
                Some("Editing original points · Glue preview remains active".into());
        }
        let origin_pt = ModelPoint::default();
        out.origin_crosshair = Some(t.to_viewport(origin_pt));
        let active_target = self
            .gesture
            .as_ref()
            .filter(|press| press.press().version.binding == frame.version.binding)
            .and_then(|p| p.target())
            .or(hovered_target.as_ref());
        if deformer_handles
            && active_target.is_some_and(|target| {
                scene
                    .control(&target.object().id)
                    .is_some_and(|control| control.kind == ControlKind::Warp)
            })
        {
            let local = matches!(active_target, Some(HitTarget::Component(_)))
                || self
                    .gesture
                    .as_ref()
                    .map_or(warp_selection.as_ref().is_some_and(|g| g.local), |g| {
                        g.press().warp_selection.as_ref().is_some_and(|g| g.local)
                    });
            let components = self
                .gesture
                .as_ref()
                .map_or(self.components.as_slice(), |g| {
                    g.press().components.as_slice()
                });
            out.feedback.warp_transform_points = Some(if local {
                components
                    .iter()
                    .filter(|c| {
                        scene
                            .control(&c.object.id)
                            .is_some_and(|control| control.kind == ControlKind::Warp)
                    })
                    .count()
            } else {
                0
            });
            if local
                && (matches!(active_target, Some(HitTarget::Component(c))
                    if crate::warp_bezier::component(c.id).is_some())
                    || components
                        .iter()
                        .any(|c| crate::warp_bezier::component(c.id).is_some()))
            {
                out.feedback.warp_bezier_mode = active_target
                    .and_then(|hit| {
                        document
                            .model()
                            .transform(&hit.object().id)
                            .and_then(|t| t.warp_authoring.as_ref().map(|s| s.edit_mode))
                    })
                    .filter(|mode| *mode != zipzi_core::WarpBezierEditMode::Local);
            }
        }
        out.feedback.active_component = active_target.and_then(|hit| match hit {
            HitTarget::Component(component) => Some(component.clone()),
            _ => None,
        });
        out.feedback.deformer_keep_children = active_target.is_some_and(|target| {
            scene
                .control(&target.object().id)
                .is_some_and(|c| matches!(c.kind, ControlKind::Warp | ControlKind::Rotation))
        }) && self
            .gesture
            .as_ref()
            .is_some_and(|g| g.press().keep_children)
            && !out.feedback.warp_frame_adjusting;
        out.feedback.active_handle = active_target.and_then(|hit| match hit {
            HitTarget::DeformerHandle(_, handle) => Some(*handle),
            HitTarget::RotationHandle(_) => Some(crate::DeformerHandle::Rotate),
            _ => None,
        });
        out.feedback.rotation_length_adjusting = match self.gesture.as_ref() {
            Some(super::gesture::Gesture::Controls(g)) => g.adjusting_bone_length(),
            Some(_) => false,
            None => {
                self.alt && out.feedback.active_handle == Some(crate::DeformerHandle::RotationScale)
            }
        };
        let active_control = active_target.and_then(|hit| scene.control(&hit.object().id));
        out.feedback.active_control_kind = active_control.map(|control| control.kind);
        out.feedback.active_handle_radians = active_control
            .and_then(|control| scene.gizmo_for_selection(control, t, warp_selection.as_ref()))
            .map_or(0., |g| g.frame_angle);
        let access = self.edit_access(document, scene, selection);
        if let Some(component) = &out.feedback.active_component {
            if let Some(Err(reason)) = access.probe(component) {
                out.feedback.point_unavailable = Some(reason.into());
            }
        } else if let Some(target) = active_target {
            if matches!(
                target,
                HitTarget::DeformerHandle(..) | HitTarget::RotationHandle(..)
            ) {
                out.feedback.point_unavailable = if out.feedback.rotation_length_adjusting {
                    document
                        .ensure_editable(std::slice::from_ref(target.object()))
                        .err()
                        .map(|e| e.to_string())
                } else {
                    access
                        .object_restriction(target.object())
                        .map(str::to_owned)
                };
            }
        }
        let mut projected_vertices = Vec::new();
        for r in selection {
            #[cfg(feature = "bench-instrumentation")]
            let _span = zipzi_core::benchmark::span("overlay.selected_geometry");
            if r.kind == ObjectKind::Mesh {
                if let Some(m) = scene.mesh(&r.id).filter(|_| scene.mesh_visible(&r.id)) {
                    let line_start = out.lines.len();
                    let accent_start = out.accent_lines.len();
                    projected_vertices.clear();
                    projected_vertices.extend(m.vertices.iter().map(|(_, p)| t.to_viewport(*p)));
                    out.accent_lines.extend(
                        m.boundary()
                            .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                    );
                    out.lines.extend(m.edges.iter().filter_map(|&(a, b)| {
                        Some((*projected_vertices.get(a)?, *projected_vertices.get(b)?))
                    }));
                    if let Some(color) = display_color(r) {
                        let mut style = OverlayMeshStyle::for_display_color(r, color);
                        style.lines = line_start..out.lines.len();
                        style.accent_lines = accent_start..out.accent_lines.len();
                        out.mesh_styles.push(style);
                    }
                    let uniform = access.uniform_editable(r);
                    let object = access.object(r).unwrap();
                    let hovered_id = hovered_target.as_ref().and_then(|hit| match hit {
                        HitTarget::Component(c) if &c.object == r => Some(c.id),
                        _ => None,
                    });
                    for (&(id, _), &position) in m.vertices.iter().zip(&projected_vertices) {
                        let editable =
                            uniform.unwrap_or_else(|| access.probe_vertex(object, id).is_ok());
                        out.vertices.push(OverlayVertex {
                            id,
                            position,
                            selected: object.selected_ids.contains(&id),
                            hovered: hovered_id == Some(id),
                            kind: OverlayVertexKind::Mesh,
                            editable,
                        });
                    }
                    describe_edit(&mut out, &access, r);
                }
            } else if matches!(r.kind, ObjectKind::Part | ObjectKind::Offscreen) {
                let members = scene.member_meshes(r);
                for m in &members {
                    out.accent_lines.extend(
                        m.boundary()
                            .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                    );
                }
                if let Some([x0, y0, x1, y1]) = crate::picking::bounds(
                    members
                        .iter()
                        .flat_map(|m| m.vertices.iter().map(|(_, p)| *p)),
                ) {
                    add_rect(
                        &mut out.accent_lines,
                        t.to_viewport(ModelPoint { x: x0, y: y0 }),
                        t.to_viewport(ModelPoint { x: x1, y: y1 }),
                    );
                }
            }
        }
        let mut outlined_meshes: HashSet<&str> = selection
            .iter()
            .filter(|r| r.kind == ObjectKind::Mesh)
            .map(|r| r.id.as_str())
            .collect();
        for control in &scene.controls {
            #[cfg(feature = "bench-instrumentation")]
            let _span = zipzi_core::benchmark::span("overlay.controls");
            let display =
                scene.control_display_mode(control, selection, self.active, visibility, true);
            if display == ControlDisplayMode::Hidden {
                continue;
            }
            let selected = selection.contains(&control.object);
            let detail = display == ControlDisplayMode::Detail;
            let points = if control.kind == ControlKind::Warp && !detail {
                Vec::new()
            } else {
                scene.control_points(control, t)
            };
            let hovered = control.kind != ControlKind::Rotation
                && hovered_target
                    .as_ref()
                    .is_some_and(|h| h.object() == &control.object);
            if control.kind == ControlKind::Glue {
                let mut glue_points = Vec::new();
                let glue = scene.topology.glue(&control.object.id);
                if let Some(g) = glue {
                    let endpoints = [&g.mesh_a, &g.mesh_b].map(|mesh| {
                        let object = ObjectRef::new(ObjectKind::Mesh, mesh);
                        let hovered_id = out
                            .feedback
                            .active_component
                            .as_ref()
                            .filter(|component| component.object == object)
                            .map(|component| component.id);
                        (scene.mesh(mesh), access.object(&object), hovered_id)
                    });
                    glue_points.reserve(g.pairs.len().saturating_mul(2));
                    for &(a, b) in &g.pairs {
                        for ((mesh, object, hovered_id), slot) in endpoints.into_iter().zip([a, b])
                        {
                            let Some(&(id, position)) = mesh.and_then(|m| m.vertices.get(slot))
                            else {
                                continue;
                            };
                            let selected = object.is_some_and(|o| o.selected_ids.contains(&id));
                            let hovered = hovered_id == Some(id);
                            let restriction = object.map(|o| access.probe_vertex(o, id));
                            let state = match restriction {
                                None => GluePointState::Reference,
                                Some(Ok(())) => GluePointState::Editable,
                                Some(Err(reason)) => {
                                    if hovered {
                                        out.feedback.point_unavailable = Some(reason.into());
                                    }
                                    GluePointState::Restricted
                                }
                            };
                            glue_points.push(OverlayGluePoint {
                                position: t.to_viewport(position),
                                state,
                                selected,
                                hovered,
                            });
                        }
                    }
                }
                out.glues.push(OverlayGlue {
                    points: glue_points,
                    pairs: control
                        .edges
                        .iter()
                        .filter_map(|&(a, b)| Some((*points.get(a)?, *points.get(b)?)))
                        .collect(),
                    selected,
                    hovered,
                });
                if (selected || hovered)
                    && let Some(glue) = glue
                {
                    for id in [&glue.mesh_a, &glue.mesh_b] {
                        // An explicitly selected mesh already has its own outline.
                        if outlined_meshes.insert(id.as_str()) {
                            if let Some(mesh) = scene.mesh(id) {
                                out.reference_lines.extend(
                                    mesh.boundary()
                                        .map(|(a, b)| (t.to_viewport(a), t.to_viewport(b))),
                                );
                            }
                        }
                    }
                }
                continue;
            }
            let color = display_color(&control.object);
            if control.kind == ControlKind::Warp && !detail {
                out.deformers
                    .extend(scene.control_outline_overlay(control, t, color, selected, hovered));
                continue;
            }
            let mut deformer = OverlayDeformer {
                display_color: color,
                outline_only: false,
                kind: control.kind,
                lines: Vec::new(),
                selected,
                hovered,
            };
            let adjusting_frame = deformer_handles
                && control.kind == ControlKind::Warp
                && self
                    .warp_frame_state(document, frame.version.binding.viewport, &control.object)
                    .is_some_and(|state| state.info.adjusting);
            if let Some(bezier) = (selected && deformer_handles)
                .then(|| scene.bezier(&control.object.id))
                .flatten()
            {
                out.bezier_lines.extend(
                    bezier
                        .curves
                        .iter()
                        .map(|(a, b)| (t.to_viewport(*a), t.to_viewport(*b))),
                );
                for (i, p) in bezier.anchors.iter().enumerate() {
                    let id = crate::warp_bezier::component_id(i, 0);
                    let c = ComponentRef {
                        object: control.object.clone(),
                        id,
                    };
                    out.vertices.push(OverlayVertex {
                        id,
                        position: t.to_viewport(*p),
                        selected: access.component_selected(&c),
                        hovered: hovered_target == Some(HitTarget::Component(c.clone())),
                        kind: OverlayVertexKind::Warp,
                        editable: !adjusting_frame && matches!(access.probe(&c), Some(Ok(()))),
                    });
                }
                for (id, a, b) in &bezier.handles {
                    let c = ComponentRef {
                        object: control.object.clone(),
                        id: *id,
                    };
                    out.bezier_tangents
                        .push((t.to_viewport(*a), t.to_viewport(*b)));
                    out.handles.push(OverlayHandle {
                        movement: false,
                        tangent: true,
                        rotation: false,
                        position: t.to_viewport(*b),
                        round: true,
                        editable: !adjusting_frame && matches!(access.probe(&c), Some(Ok(()))),
                        selected: access.component_selected(&c),
                        hovered: hovered_target == Some(HitTarget::Component(c.clone())),
                    });
                }
            }
            {
                if control.kind != ControlKind::Rotation {
                    deformer.lines.extend(
                        control
                            .edges
                            .iter()
                            .filter_map(|&(a, b)| Some((*points.get(a)?, *points.get(b)?))),
                    );
                }
                if control.kind == ControlKind::Rotation && (!selected || !deformer_handles) {
                    if let Some(gizmo) = scene.deformer_gizmo(control, t) {
                        out.rotation_bones.push(
                            scene.rotation_bone_overlay(
                                control,
                                t,
                                &gizmo.outline,
                                color,
                                selected,
                                !selected
                                    && hovered_target
                                        .as_ref()
                                        .is_some_and(|hit| hit.object() == &control.object),
                            ),
                        );
                    }
                }
                if selected {
                    for (i, p) in points.iter().enumerate() {
                        // The bone tip is the scale handle, not a second rotation component.
                        if control.kind == ControlKind::Rotation && i == 1 {
                            continue;
                        }
                        let c = ComponentRef {
                            object: control.object.clone(),
                            id: i as u32,
                        };
                        out.vertices.push(OverlayVertex {
                            id: i as u32,
                            kind: match (control.kind, i) {
                                (ControlKind::Rotation, 0) => OverlayVertexKind::RotationCenter,
                                (ControlKind::Rotation, _) => OverlayVertexKind::RotationTip,
                                _ => OverlayVertexKind::WarpGrid,
                            },
                            editable: !adjusting_frame && matches!(access.probe(&c), Some(Ok(()))),
                            position: *p,
                            selected: access.component_selected(&c)
                                || (control.kind == ControlKind::Rotation
                                    && i == 1
                                    && self.gesture.as_ref().is_some_and(|p| {
                                        p.target()
                                            == Some(&HitTarget::RotationHandle(
                                                control.object.clone(),
                                            ))
                                    })),
                            hovered: hovered_target == Some(HitTarget::Component(c.clone()))
                                || (i == 1
                                    && hovered_target
                                        == Some(HitTarget::RotationHandle(control.object.clone()))),
                        });
                    }
                }
            }
            out.deformers.push(deformer);
            if selected {
                describe_edit(&mut out, &access, &control.object);
                if self.warp.show_grid && control.kind == ControlKind::Warp {
                    // Completed drag frames can retain a different lattice size.
                    // Sample their points using their own captured topology.
                    if let Some(shape) = scene
                        .topology
                        .controls
                        .get(&control.object.id)
                        .and_then(|t| t.warp_shape)
                    {
                        out.guide_lines
                            .extend(crate::deformer::sample_grid(control, shape, t));
                    }
                }
                if let Some(gizmo) = (deformer_handles
                    && (control.kind == ControlKind::Rotation
                        || !warp_selection
                            .as_ref()
                            .is_some_and(|s| !s.objects.is_empty())))
                .then(|| scene.gizmo_for_selection(control, t, warp_selection.as_ref()))
                .flatten()
                {
                    if control.kind == ControlKind::Rotation {
                        out.rotation_bones.push(scene.rotation_bone_overlay(
                            control,
                            t,
                            &gizmo.outline,
                            color,
                            true,
                            false,
                        ));
                    } else {
                        out.warp_frame_lines.extend(gizmo.outline);
                    }
                    let adjusting_length = out.feedback.rotation_length_adjusting;
                    out.handles
                        .extend(
                            gizmo
                                .handles
                                .into_iter()
                                .map(|(kind, position)| OverlayHandle {
                                    movement: kind == crate::DeformerHandle::Move,
                                    tangent: false,
                                    rotation: control.kind == ControlKind::Rotation,
                                    position,
                                    editable: if adjusting_length
                                        && control.kind == ControlKind::Rotation
                                    {
                                        document
                                            .ensure_editable(std::slice::from_ref(&control.object))
                                            .is_ok()
                                    } else {
                                        access.object_editable(&control.object)
                                    },
                                    round: matches!(kind, crate::DeformerHandle::Rotate),
                                    selected: !adjusting_length
                                        && self.gesture.as_ref().is_some_and(|p| {
                                            p.target()
                                                == Some(&HitTarget::DeformerHandle(
                                                    control.object.clone(),
                                                    kind,
                                                ))
                                        }),
                                    hovered: hovered_target
                                        == Some(HitTarget::DeformerHandle(
                                            control.object.clone(),
                                            kind,
                                        )),
                                }),
                        );
                }
            }
        }
        if let Some(frames) = warp_selection.as_ref().filter(|s| !s.objects.is_empty()) {
            for (object, gizmo) in &frames.items {
                let editable = frames.objects.iter().all(|o| access.object_editable(o));
                out.warp_frame_lines.extend(gizmo.outline.iter().copied());
                out.handles
                    .extend(gizmo.handles.iter().map(|(kind, position)| OverlayHandle {
                        movement: *kind == crate::DeformerHandle::Move,
                        tangent: false,
                        rotation: false,
                        position: *position,
                        editable,
                        round: matches!(kind, crate::DeformerHandle::Rotate),
                        selected: self.gesture.as_ref().is_some_and(|g| {
                            g.target() == Some(&HitTarget::DeformerHandle(object.clone(), *kind))
                        }),
                        hovered: hovered_target
                            == Some(HitTarget::DeformerHandle(object.clone(), *kind)),
                    }));
            }
        }
        if let Some(p) = self
            .gesture
            .as_ref()
            .filter(|press| press.press().version.binding == frame.version.binding)
        {
            p.overlay(&mut out);
        }
        if let Err(error) = document.ensure_editable(selection) {
            out.feedback.unavailable = Some(error.to_string());
            out.feedback.unavailable_on_edit_only = false;
        }
        if self.active == super::ToolId::BrushSelect {
            out.feedback.brush_mode = self.brush_tools.selection_mode;
            if !matches!(self.gesture, Some(super::gesture::Gesture::Controls(_))) {
                let operation = match &self.gesture {
                    Some(super::gesture::Gesture::Inflate(g)) if g.shrinking => {
                        CanvasSelectionOperation::Remove
                    }
                    Some(super::gesture::Gesture::Inflate(_)) => CanvasSelectionOperation::Replace,
                    Some(g) => g.press().operation.into(),
                    None if self.brush_tools.selection_mode == super::BrushMode::Select => {
                        super::region::SelectionOperation::from_modifiers(self.shift, self.alt)
                            .into()
                    }
                    None if self.brush_tools.selection_mode == super::BrushMode::Inflate
                        && self.shift =>
                    {
                        CanvasSelectionOperation::Remove
                    }
                    None => CanvasSelectionOperation::Replace,
                };
                out.selection_brush =
                    self.brush_footprint(frame, self.brush_tools.presets.selection, operation);
            }
        }
        if self.active == super::ToolId::BoneWeights {
            if let Some(c) = weight_controls {
                self.weight_overlay(document, frame, &document.model(), &c, &mut out);
            }
        } else if !self.component_weights.is_empty() {
            let mut weights = OverlaySelectionWeights {
                color: self.brush_tools.presets.selection.color,
                points: Vec::new(),
                triangles: Vec::new(),
            };
            let selected: std::collections::HashSet<_> = self.components.iter().collect();
            let weight = |object: &ObjectRef, id| {
                let c = ComponentRef {
                    object: object.clone(),
                    id,
                };
                if selected.contains(&c) {
                    self.component_weights.get(&c).copied().unwrap_or(1.)
                } else {
                    0.
                }
            };
            for object in selection {
                if object.kind == ObjectKind::Mesh && scene.mesh_visible(&object.id) {
                    if let Some(mesh) = scene.mesh(&object.id) {
                        weights.add_mesh(mesh, t, |id| weight(object, id));
                    }
                } else if let Some(control) = scene
                    .control(&object.id)
                    .filter(|c| c.kind == ControlKind::Warp && c.enabled && c.visible)
                {
                    for (id, p) in control.points.iter().enumerate() {
                        let w = weight(object, id as u32);
                        if w > 0. {
                            weights.points.push((
                                t.to_viewport(*p),
                                w,
                                OverlayVertexKind::WarpGrid,
                            ));
                        }
                    }
                    if let Some((rows, columns, _)) = scene
                        .topology
                        .controls
                        .get(&object.id)
                        .and_then(|c| c.warp_shape)
                    {
                        let (rows, columns) = (rows as usize, columns as usize);
                        for y in 0..rows {
                            for x in 0..columns {
                                let a = y * (columns + 1) + x;
                                let b = a + 1;
                                let c = a + columns + 1;
                                let d = c + 1;
                                for ids in [[a, b, c], [b, d, c]] {
                                    let w = ids.map(|id| weight(object, id as u32));
                                    if w.iter().any(|w| *w > 0.) {
                                        weights.triangles.push((
                                            ids.map(|id| t.to_viewport(control.points[id])),
                                            w,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }
            out.selection_weights = Some(weights);
        }
        out
    }
}
fn describe_edit(out: &mut OverlaySnapshot, access: &super::access::EditAccess, r: &ObjectRef) {
    if let Some(object) = access.object(r) {
        if let Some(reason) = &object.restriction {
            out.feedback.unavailable = Some(reason.to_string());
            out.feedback.unavailable_on_edit_only = object.on_edit_only;
        } else if let Some(label) = &object.label {
            out.feedback.target_label = Some(label.clone());
            out.feedback.blend_shape_target = object.blend_shape;
        }
    }
}
fn add_rect(lines: &mut Vec<(ViewportPoint, ViewportPoint)>, a: ViewportPoint, b: ViewportPoint) {
    let c = ViewportPoint { x: b.x, y: a.y };
    let d = ViewportPoint { x: a.x, y: b.y };
    lines.extend([(a, c), (c, b), (b, d), (d, a)]);
}

impl OverlaySnapshot {
    pub(crate) fn highlight_object(
        &mut self,
        model: &zipzi_core::state::DocumentState,
        scene: &crate::CanvasScene,
        transform: crate::ViewportTransform,
        hovered: Option<&ObjectRef>,
        selection: &[ObjectRef],
        tool: crate::ToolId,
        visibility: crate::DeformerVisibility,
    ) {
        let Some(object) = hovered else {
            return;
        };
        if scene.index.get(object).is_none()
            || !scene.in_isolation_scope(object)
            || (object.kind == ObjectKind::Mesh && !scene.mesh_visible(&object.id))
            || scene
                .control(&object.id)
                .is_some_and(|control| !scene.control_visible(control, selection, tool, visibility))
        {
            return;
        }
        self.feedback.hovered_object_label = Some(scene.index.name(object).to_owned());
        if object.kind == ObjectKind::Mesh
            && let Some(mesh) = scene.mesh(&object.id)
        {
            let start = self.hover_lines.len();
            self.hover_lines.extend(
                mesh.boundary()
                    .map(|(a, b)| (transform.to_viewport(a), transform.to_viewport(b))),
            );
            if let Some(color) =
                crate::property::display_color::read(model, object.kind, &object.id)
            {
                let mut style = OverlayMeshStyle::for_display_color(object, color);
                style.hover_lines = start..self.hover_lines.len();
                self.mesh_styles.push(style);
            }
        }
    }

    pub(crate) fn animation_mesh_outline(
        &mut self,
        object: &ObjectRef,
        lines: impl Iterator<Item = (ViewportPoint, ViewportPoint)>,
        color: Option<[u8; 3]>,
    ) {
        let start = self.lines.len();
        self.lines.extend(lines);
        if let Some(color) = color {
            let mut style = OverlayMeshStyle::for_display_color(object, color);
            style.lines = start..self.lines.len();
            self.mesh_styles.push(style);
        }
    }
}
