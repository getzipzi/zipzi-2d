//! Resolve canvas operations centrally and map them to native cursor resources.
//! Register artwork once per application; viewport requests only copy a style ID.
use gpui_kit::{App, CursorStyle, CustomCursor, Global, Modifiers, point, size};
use zipzi_editor_core::{
    CanvasGestureKind, CanvasSelectionOperation, DeformerHandle, ManualMeshFeedback, ManualTool,
    OverlaySnapshot, ToolId,
};

#[cfg(test)]
mod tests;

const ROTATION_DIRECTIONS: usize = 32;
const AXIS_DIRECTIONS: usize = ROTATION_DIRECTIONS / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToolCursor {
    Standard(CursorStyle),
    MeshAdd,
    MeshDelete,
    MeshConnect { new_vertex: bool },
    MeshFixEdge,
    Rotate(u8),
    BoneLength(u8),
    BoneScale(u8),
    BoneShear(u8),
    Move,
    BoxSelect(CanvasSelectionOperation),
    Lasso(CanvasSelectionOperation),
    Brush(CanvasSelectionOperation),
}

pub(crate) struct CursorInput<'a> {
    pub(crate) overlay: &'a OverlaySnapshot,
    pub(crate) tool: ToolId,
    pub(crate) manual_tool: Option<ManualTool>,
    pub(crate) modifiers: Modifiers,
    pub(crate) window_active: bool,
    pub(crate) modal: bool,
    pub(crate) panning: bool,
    pub(crate) hand_tool: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct CursorFeedback {
    pub(crate) cursor: Option<ToolCursor>,
    pub(crate) hide_selection_brush: bool,
}

/// One precedence order for navigation, captured operations and idle input routing.
pub(crate) fn resolve(input: CursorInput<'_>) -> CursorFeedback {
    let cursor = resolve_cursor(&input);
    CursorFeedback {
        hide_selection_brush: input.tool.uses_brush()
            && matches!(
                cursor,
                Some(
                    ToolCursor::Move
                        | ToolCursor::BoxSelect(_)
                        | ToolCursor::Standard(CursorStyle::OpenHand | CursorStyle::ClosedHand)
                )
            ),
        cursor,
    }
}

fn resolve_cursor(input: &CursorInput<'_>) -> Option<ToolCursor> {
    use CanvasGestureKind as G;
    use CursorStyle as C;
    use ToolCursor as T;
    let overlay = input.overlay;
    let operation = overlay
        .feedback
        .selection_operation
        .unwrap_or(CanvasSelectionOperation::Replace);
    let selection_only = matches!(
        overlay.feedback.selection_operation,
        Some(CanvasSelectionOperation::Remove | CanvasSelectionOperation::Toggle)
    );
    let standard = |style| Some(T::Standard(style));
    if input.modal {
        return None;
    }
    if input.panning {
        return standard(C::ClosedHand);
    }
    if let Some(gesture) = overlay.feedback.active_gesture.or(overlay
        .feedback
        .bone_handle_hint
        .filter(|_| !input.hand_tool && input.tool != ToolId::BoneWeights))
    {
        let selecting = matches!(
            gesture,
            G::BoxSelect | G::LassoSelect | G::BrushSelect | G::BrushResize | G::BrushInflate
        );
        if !selecting
            && !(gesture == G::Move && selection_only)
            && overlay.feedback.point_unavailable.is_some()
        {
            return standard(C::OperationNotAllowed);
        }
        return match gesture {
            G::MeshAdd => Some(T::MeshAdd),
            G::MeshDelete if overlay.feedback.manual_mesh_delete_unavailable => {
                standard(C::OperationNotAllowed)
            }
            G::MeshDelete => Some(T::MeshDelete),
            G::MeshConnect => Some(T::MeshConnect {
                new_vertex: overlay.feedback.manual_mesh_feedback
                    == Some(ManualMeshFeedback::ConnectNewVertex),
            }),
            G::MeshFixEdge => Some(T::MeshFixEdge),
            G::Rotate => Some(T::Rotate(rotation_direction(overlay))),
            G::BoneShearX | G::BoneShearY => Some(T::BoneShear(axis_direction(
                overlay.feedback.active_handle_radians,
            ))),
            G::BoneLength => Some(T::BoneLength(axis_direction(
                overlay.feedback.active_handle_radians,
            ))),
            G::Scale if overlay.feedback.bone_handle_hint == Some(G::Scale) => Some(T::BoneScale(
                axis_direction(overlay.feedback.active_handle_radians),
            )),
            G::Scale => standard(resize_style(handle_direction(overlay))),
            G::Move if selection_only => standard(C::Arrow),
            G::Move => Some(T::Move),
            G::Unavailable => standard(C::OperationNotAllowed),
            G::Cancelled => standard(C::Arrow),
            G::BoxSelect if input.tool == ToolId::BoneWeights => Some(T::BoxSelect(operation)),
            G::BoxSelect if input.manual_tool.is_none() => standard(C::Arrow),
            G::BoxSelect => Some(T::BoxSelect(operation)),
            G::LassoSelect => Some(T::Lasso(operation)),
            G::BrushSelect => Some(T::Brush(operation)),
            G::BrushWeights | G::BrushGlue | G::BrushInflate => Some(T::Brush(
                overlay
                    .selection_brush
                    .map_or(CanvasSelectionOperation::Replace, |brush| brush.operation),
            )),
            _ => standard(C::Crosshair),
        };
    }
    if input.hand_tool {
        return standard(C::OpenHand);
    }
    if matches!(input.tool, ToolId::BoneWeights | ToolId::Glue) && input.manual_tool.is_none() {
        return if overlay.feedback.point_unavailable.is_some() {
            standard(C::OperationNotAllowed)
        } else if input.tool == ToolId::BoneWeights
            && input.window_active
            && crate::settings::primary_modifier(input.modifiers)
        {
            Some(T::BoxSelect(CanvasSelectionOperation::Add))
        } else if let Some(brush) = overlay.selection_brush {
            Some(T::Brush(brush.operation))
        } else {
            standard(C::Arrow)
        };
    }
    // Painting a selection is available even when the hovered point cannot be edited.
    if input.tool == ToolId::BrushSelect && input.manual_tool.is_none() {
        return if input.window_active && crate::settings::primary_modifier(input.modifiers) {
            if overlay.feedback.point_unavailable.is_some() {
                standard(C::OperationNotAllowed)
            } else {
                Some(T::Move)
            }
        } else {
            Some(T::Brush(
                if overlay.feedback.brush_mode == zipzi_editor_core::BrushMode::Inflate {
                    if input.modifiers.shift {
                        CanvasSelectionOperation::Remove
                    } else {
                        CanvasSelectionOperation::Replace
                    }
                } else if overlay.feedback.brush_mode == zipzi_editor_core::BrushMode::Deform {
                    CanvasSelectionOperation::Replace
                } else {
                    operation
                },
            ))
        };
    }
    if overlay.feedback.point_unavailable.is_some()
        && !(overlay.feedback.active_component.is_some() && selection_only)
    {
        return standard(C::OperationNotAllowed);
    }
    if let Some(tool) = input.manual_tool {
        let cursor = manual_cursor(
            tool,
            overlay.feedback.manual_mesh_feedback,
            overlay.feedback.selection_operation,
            input.modifiers,
        );
        return Some(
            if cursor == T::MeshDelete && overlay.feedback.manual_mesh_delete_unavailable {
                T::Standard(C::OperationNotAllowed)
            } else {
                cursor
            },
        );
    }
    if let Some(handle) = overlay.feedback.active_handle {
        return match handle {
            DeformerHandle::Rotate => Some(T::Rotate(rotation_direction(overlay))),
            DeformerHandle::Scale(_) => standard(resize_style(handle_direction(overlay))),
            DeformerHandle::Move => Some(T::Move),
        };
    }
    if overlay.feedback.active_component.is_some() {
        return if selection_only {
            standard(C::Arrow)
        } else {
            Some(T::Move)
        };
    }
    (input.tool == ToolId::Lasso).then_some(T::Lasso(operation))
}

fn manual_cursor(
    tool: ManualTool,
    feedback: Option<ManualMeshFeedback>,
    operation: Option<CanvasSelectionOperation>,
    modifiers: Modifiers,
) -> ToolCursor {
    use CursorStyle as C;
    use ManualMeshFeedback as F;
    use ToolCursor as T;
    let Some(feedback) = feedback else {
        return T::Standard(C::Arrow);
    };
    if crate::settings::primary_modifier(modifiers) && !modifiers.shift {
        return match feedback {
            F::Vertex => T::MeshConnect { new_vertex: false },
            F::AutomaticEdge => T::MeshFixEdge,
            _ => T::Standard(C::OperationNotAllowed),
        };
    }
    let tool = if crate::settings::primary_modifier(modifiers) && modifiers.shift {
        ManualTool::Delete
    } else {
        tool
    };
    match tool {
        ManualTool::Delete if feedback == F::Empty => T::Standard(C::OperationNotAllowed),
        ManualTool::Delete => T::MeshDelete,
        ManualTool::Create if feedback == F::Vertex => T::MeshConnect { new_vertex: false },
        ManualTool::Create => T::MeshAdd,
        _ if feedback == F::Vertex
            && matches!(
                operation,
                Some(CanvasSelectionOperation::Remove | CanvasSelectionOperation::Toggle)
            ) =>
        {
            T::Standard(C::Arrow)
        }
        _ if feedback == F::Vertex => T::Move,
        _ if !modifiers.shift && !modifiers.alt => T::MeshAdd,
        ManualTool::Lasso => T::Lasso(operation.unwrap_or(CanvasSelectionOperation::Replace)),
        _ => T::BoxSelect(operation.unwrap_or(CanvasSelectionOperation::Replace)),
    }
}

fn handle_direction(overlay: &OverlaySnapshot) -> u8 {
    let base = match overlay.feedback.active_handle {
        Some(DeformerHandle::Scale(index)) => [1., 2., 3., 0.][index as usize % 4],
        _ => 0.,
    };
    (base + overlay.feedback.active_handle_radians / std::f32::consts::FRAC_PI_4)
        .round()
        .rem_euclid(4.) as u8
}

fn rotation_direction(overlay: &OverlaySnapshot) -> u8 {
    let radians = if overlay.feedback.active_handle_radians.is_finite() {
        overlay.feedback.active_handle_radians
    } else {
        0.
    };
    quantize(radians, ROTATION_DIRECTIONS)
}

fn axis_direction(radians: f32) -> u8 {
    quantize(radians, AXIS_DIRECTIONS)
}

fn quantize(radians: f32, directions: usize) -> u8 {
    let step = std::f32::consts::TAU / ROTATION_DIRECTIONS as f32;
    (radians / step).round().rem_euclid(directions as f32) as u8
}

fn direction_degrees(direction: usize) -> f32 {
    direction as f32 * 360. / ROTATION_DIRECTIONS as f32
}

/// Centered arrows rotate around the same fixed logical hotspot.
fn centered_artwork(
    master: &str,
    direction: usize,
    fallback: CursorStyle,
) -> anyhow::Result<CustomCursor> {
    let degrees = direction_degrees(direction);
    let svg = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><g transform="rotate({degrees} 12 12)">{master}</g></svg>"#
    );
    CustomCursor::from_svg(svg.as_bytes(), size(24, 24), point(12, 12), fallback)
}

fn rotation_artwork(direction: usize) -> anyhow::Result<CustomCursor> {
    centered_artwork(
        include_str!("../assets/cursors/rotate.svg"),
        direction,
        CursorStyle::OpenHand,
    )
}

fn axis_fallback(direction: usize) -> CursorStyle {
    resize_style((direction_degrees(direction) / 45.).round() as u8)
}

fn scale_artwork(direction: usize) -> anyhow::Result<CustomCursor> {
    centered_artwork(
        include_str!("../assets/cursors/scale-axis.svg"),
        direction,
        axis_fallback(direction),
    )
}

fn shear_artwork(direction: usize) -> anyhow::Result<CustomCursor> {
    centered_artwork(
        include_str!("../assets/cursors/shear-axis.svg"),
        direction,
        axis_fallback(direction),
    )
}

fn length_artwork(direction: usize) -> anyhow::Result<CustomCursor> {
    // Rotate the arrow around its precision hotspot, keeping the ruler upright.
    let degrees = direction_degrees(direction);
    let svg = include_str!("../assets/cursors/bone-length-0.svg").replacen(
        "rotate(0 7 7)",
        &format!("rotate({degrees} 7 7)"),
        1,
    );
    CustomCursor::from_svg(
        svg.as_bytes(),
        size(24, 24),
        point(7, 7),
        axis_fallback(direction),
    )
}

fn resize_style(direction: u8) -> CursorStyle {
    match direction % 4 {
        0 => CursorStyle::ResizeLeftRight,
        1 => CursorStyle::ResizeUpLeftDownRight,
        2 => CursorStyle::ResizeUpDown,
        _ => CursorStyle::ResizeUpRightDownLeft,
    }
}

fn selection_index(operation: CanvasSelectionOperation) -> usize {
    match operation {
        CanvasSelectionOperation::Replace => 0,
        CanvasSelectionOperation::Add => 1,
        CanvasSelectionOperation::Remove => 2,
        CanvasSelectionOperation::Toggle => 3,
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ToolCursors {
    pub(crate) mesh_add: CursorStyle,
    mesh_delete: CursorStyle,
    mesh_connect: CursorStyle,
    mesh_connect_new: CursorStyle,
    mesh_fix: CursorStyle,
    rotate: [CursorStyle; ROTATION_DIRECTIONS],
    bone_length: [CursorStyle; AXIS_DIRECTIONS],
    bone_scale: [CursorStyle; AXIS_DIRECTIONS],
    bone_shear: [CursorStyle; AXIS_DIRECTIONS],
    box_select: [CursorStyle; 4],
    lasso: [CursorStyle; 4],
    brush: [CursorStyle; 3],
}
impl Global for ToolCursors {}

impl ToolCursors {
    pub(crate) fn style(&self, cursor: ToolCursor) -> CursorStyle {
        match cursor {
            ToolCursor::Standard(style) => style,
            ToolCursor::MeshAdd => self.mesh_add,
            ToolCursor::MeshDelete => self.mesh_delete,
            ToolCursor::MeshConnect { new_vertex: false } => self.mesh_connect,
            ToolCursor::MeshConnect { new_vertex: true } => self.mesh_connect_new,
            ToolCursor::MeshFixEdge => self.mesh_fix,
            ToolCursor::Rotate(direction) => self.rotate[direction as usize % ROTATION_DIRECTIONS],
            ToolCursor::BoneLength(direction) => {
                self.bone_length[direction as usize % AXIS_DIRECTIONS]
            }
            ToolCursor::BoneScale(direction) => {
                self.bone_scale[direction as usize % AXIS_DIRECTIONS]
            }
            ToolCursor::BoneShear(direction) => {
                self.bone_shear[direction as usize % AXIS_DIRECTIONS]
            }
            ToolCursor::Move => CursorStyle::Arrow,
            ToolCursor::BoxSelect(operation) => self.box_select[selection_index(operation)],
            ToolCursor::Lasso(operation) => self.lasso[selection_index(operation)],
            ToolCursor::Brush(operation) => self
                .brush
                .get(selection_index(operation))
                .copied()
                .unwrap_or(CursorStyle::Crosshair),
        }
    }

    pub(crate) fn get_or_init(cx: &mut App) -> Self {
        if let Some(cursors) = cx.try_global::<Self>() {
            return *cursors;
        }
        let registration = |artwork: anyhow::Result<CustomCursor>, fallback| {
            artwork
                .map(|cursor| cx.register_custom_cursor(cursor))
                .unwrap_or(fallback)
        };
        let register = |svg: &[u8], fallback| {
            registration(
                CustomCursor::from_svg(svg, size(24, 24), point(7, 7), fallback),
                fallback,
            )
        };
        let box_images = [
            include_bytes!("../assets/cursors/box-select.svg").as_slice(),
            include_bytes!("../assets/cursors/box-add.svg").as_slice(),
            include_bytes!("../assets/cursors/box-remove.svg").as_slice(),
            include_bytes!("../assets/cursors/box-toggle.svg").as_slice(),
        ];
        let lasso_images = [
            include_bytes!("../assets/cursors/lasso.svg").as_slice(),
            include_bytes!("../assets/cursors/lasso-add.svg").as_slice(),
            include_bytes!("../assets/cursors/lasso-remove.svg").as_slice(),
            include_bytes!("../assets/cursors/lasso-toggle.svg").as_slice(),
        ];
        let brush_images = [
            include_bytes!("../assets/cursors/brush-select.svg").as_slice(),
            include_bytes!("../assets/cursors/brush-add.svg").as_slice(),
            include_bytes!("../assets/cursors/brush-remove.svg").as_slice(),
        ];
        let cursors = Self {
            mesh_add: register(
                include_bytes!("../assets/cursors/mesh-add.svg"),
                CursorStyle::Crosshair,
            ),
            mesh_delete: register(
                include_bytes!("../assets/cursors/mesh-delete.svg"),
                CursorStyle::Arrow,
            ),
            mesh_connect: register(
                include_bytes!("../assets/cursors/mesh-connect.svg"),
                CursorStyle::PointingHand,
            ),
            mesh_connect_new: register(
                include_bytes!("../assets/cursors/mesh-connect-new.svg"),
                CursorStyle::PointingHand,
            ),
            mesh_fix: register(
                include_bytes!("../assets/cursors/mesh-fix.svg"),
                CursorStyle::PointingHand,
            ),
            rotate: std::array::from_fn(|i| {
                registration(rotation_artwork(i), CursorStyle::OpenHand)
            }),
            bone_length: std::array::from_fn(|i| registration(length_artwork(i), axis_fallback(i))),
            bone_scale: std::array::from_fn(|i| registration(scale_artwork(i), axis_fallback(i))),
            bone_shear: std::array::from_fn(|i| registration(shear_artwork(i), axis_fallback(i))),
            box_select: box_images.map(|svg| register(svg, CursorStyle::Crosshair)),
            lasso: lasso_images.map(|svg| register(svg, CursorStyle::Crosshair)),
            brush: brush_images.map(|svg| register(svg, CursorStyle::Crosshair)),
        };
        cx.set_global(cursors);
        cursors
    }
}
