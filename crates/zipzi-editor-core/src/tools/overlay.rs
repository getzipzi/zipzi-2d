//! Overlay data and construction from the displayed scene and current gesture.
use super::{CanvasFrame, ToolController};
mod modeling;
use crate::{ComponentRef, ControlKind, Document, HitTarget, ObjectKind, ObjectRef, ViewportPoint};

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
    pub onion_skin: std::sync::Arc<[OverlayOnionEdge]>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayOnionEdge {
    pub points: [ViewportPoint; 2],
    pub color: [u8; 3],
    pub opacity: f32,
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
        &'a self,
        document: &'a Document,
        scene: &crate::CanvasScene,
    ) -> std::borrow::Cow<'a, [ObjectRef]> {
        let selection = self
            .bone_weights
            .animation_selection
            .as_deref()
            .unwrap_or(&document.context().selections);
        if scene.isolation_scope.is_some() {
            std::borrow::Cow::Owned(
                selection
                    .iter()
                    .filter(|object| scene.in_isolation_scope(object))
                    .cloned()
                    .collect(),
            )
        } else {
            std::borrow::Cow::Borrowed(selection)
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

    /// Both workspaces show the selected mesh's edges and a stronger boundary.
    /// Callers reuse the projected positions for their own vertex controls.
    pub(crate) fn selected_mesh(
        &mut self,
        object: &ObjectRef,
        mesh: &crate::MeshGeometry,
        transform: crate::ViewportTransform,
        color: Option<[u8; 3]>,
        projected: &mut Vec<ViewportPoint>,
    ) {
        let start = self.lines.len();
        let boundary = self.accent_lines.len();
        projected.clear();
        projected.extend(mesh.vertices.iter().map(|(_, p)| transform.to_viewport(*p)));
        self.accent_lines.extend(
            mesh.boundary()
                .map(|(a, b)| (transform.to_viewport(a), transform.to_viewport(b))),
        );
        self.lines.extend(
            mesh.edges
                .iter()
                .filter_map(|&(a, b)| Some((*projected.get(a)?, *projected.get(b)?))),
        );
        if let Some(color) = color {
            let mut style = OverlayMeshStyle::for_display_color(object, color);
            style.lines = start..self.lines.len();
            style.accent_lines = boundary..self.accent_lines.len();
            self.mesh_styles.push(style);
        }
    }
}
