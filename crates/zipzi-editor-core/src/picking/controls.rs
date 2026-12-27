//! Control display eligibility and viewport-dependent control points.
use super::{CanvasScene, ControlGeometry, ControlKind};
use crate::{
    DeformerVisibility, ObjectRef, OverlayDeformer, ToolId, ViewportPoint, ViewportTransform,
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ControlDisplayMode {
    Hidden,
    Outline,
    Detail,
}

impl CanvasScene {
    pub(crate) fn control_display_mode(
        &self,
        control: &ControlGeometry,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
        components: bool,
    ) -> ControlDisplayMode {
        use ControlDisplayMode::*;
        if !self.control_visible(control, selection, tool, visibility)
            || (!components && control.kind == ControlKind::Glue)
        {
            Hidden
        } else if components
            && (selection.contains(&control.object)
                || visibility.all
                || visibility.ancestors
                    && selection
                        .iter()
                        .any(|r| self.ancestors(r).contains(&control.object)))
        {
            Detail
        } else {
            Outline
        }
    }

    pub(crate) fn control_outline_overlay(
        &self,
        control: &ControlGeometry,
        transform: ViewportTransform,
        display_color: Option<[u8; 3]>,
        selected: bool,
        hovered: bool,
    ) -> Option<OverlayDeformer> {
        let lines = match control.kind {
            ControlKind::Warp => self.warp_outline(control, transform),
            ControlKind::Glue => return None,
        };
        Some(OverlayDeformer {
            display_color,
            outline_only: true,
            kind: control.kind,
            selected,
            hovered,
            lines,
        })
    }

    pub fn control_visible(
        &self,
        c: &ControlGeometry,
        selection: &[ObjectRef],
        tool: ToolId,
        visibility: DeformerVisibility,
    ) -> bool {
        c.enabled
            && c.visible
            && (selection.contains(&c.object)
                || match c.kind {
                    ControlKind::Warp => !visibility.hide_unselected_warps,
                    ControlKind::Glue => {
                        self.topology.glue(&c.object.id).is_some_and(|g| {
                            selection
                                .iter()
                                .any(|r| r.id == g.mesh_a || r.id == g.mesh_b)
                        }) || tool == ToolId::Glue
                    }
                })
    }
    /// Evaluated outer lattice edges shared by painting and picking. No Bezier evaluation.
    pub fn warp_outline(
        &self,
        c: &ControlGeometry,
        t: ViewportTransform,
    ) -> Vec<(ViewportPoint, ViewportPoint)> {
        let Some((rows, columns, _)) = self
            .topology
            .controls
            .get(&c.object.id)
            .and_then(|c| c.warp_shape)
        else {
            return Vec::new();
        };
        let (rows, columns) = (rows as usize, columns as usize);
        let width = columns + 1;
        (0..columns)
            .flat_map(|col| [(col, col + 1), (rows * width + col, rows * width + col + 1)])
            .chain((0..rows).flat_map(|row| {
                [
                    (row * width, (row + 1) * width),
                    (row * width + columns, (row + 1) * width + columns),
                ]
            }))
            .filter_map(|(a, b)| {
                Some((
                    t.to_viewport(*c.points.get(a)?),
                    t.to_viewport(*c.points.get(b)?),
                ))
            })
            .collect()
    }
    pub fn control_points(&self, c: &ControlGeometry, t: ViewportTransform) -> Vec<ViewportPoint> {
        c.points.iter().map(|p| t.to_viewport(*p)).collect()
    }
}
