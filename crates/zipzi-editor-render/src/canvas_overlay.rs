//! Ordered canvas geometry shared by Metal, D3D11 and the GPUI fallback.
//! Coordinates and stroke widths are logical pixels, colors are straight RGBA.
use anyhow::{Result, ensure};
use zipzi_editor_core::{
    CanvasGestureKind, GluePointState, OverlayBone, OverlaySnapshot, OverlayVertex,
    OverlayVertexKind as K, ViewportPoint, canvas_style as style,
};

pub type Color = [f32; 4];
pub type Point = [f32; 2];

pub const GLUE_WEIGHT_A: u32 = 0xf54e59;
pub const GLUE_WEIGHT_B: u32 = 0x39bf69;
const BONE_SHAFT_OPACITY: f32 = 0.9;
const BONE_CONTROL_OPACITY: f32 = 0.8;
const BONE_PARENT_LINK_COLOR: Color = [0.92, 0.25, 0.25, 0.9];
const BONE_HANDLE: u32 = 0xff0000;
const PIVOT_RIM_FRACTION: f32 = 0.30;
const ICON_FACE_OPACITY: f32 = 0.45;
/// Logical pixels. Bone shapes and glyphs use this width at every zoom.
pub const BONE_OUTLINE_WIDTH: f32 = 0.50;
pub const BONE_OUTLINE_OPACITY: f32 = 0.60;

#[derive(Clone, Copy, PartialEq, Eq)]
enum BoneLayer {
    Normal,
    Ik,
}

mod bone_geometry;
use bone_geometry::BoneGeometry;

fn rgb_color(rgb: u32, opacity: f32) -> Color {
    [
        ((rgb >> 16) & 255) as f32 / 255.,
        ((rgb >> 8) & 255) as f32 / 255.,
        (rgb & 255) as f32 / 255.,
        opacity,
    ]
}

pub fn glue_weight_color(red: f32, opacity: f32) -> Color {
    let a = rgb_color(GLUE_WEIGHT_A, opacity);
    let b = rgb_color(GLUE_WEIGHT_B, opacity);
    std::array::from_fn(|i| b[i] + (a[i] - b[i]) * red.clamp(0., 1.))
}

/// Ownership hues stay independent of selection, hover and the current mesh.
pub fn mesh_edit_color(index: usize) -> Color {
    const COLORS: [u32; 8] = [
        0xff4040, 0x00c8f0, 0xffd900, 0xff40d0, 0x66e638, 0xff8500, 0x5b78ff, 0xba55ff,
    ];
    if let Some(&rgb) = COLORS.get(index) {
        return [
            ((rgb >> 16) & 255) as f32 / 255.,
            ((rgb >> 8) & 255) as f32 / 255.,
            (rgb & 255) as f32 / 255.,
            1.,
        ];
    }
    // Continue around the hue wheel rather than immediately repeating eight colors.
    let hue = (index as f64 * 0.618_033_988_75).fract() as f32 * 6.;
    let chroma = 0.85;
    let x = chroma * (1. - (hue % 2. - 1.).abs());
    let [r, g, b] = match hue as u8 {
        0 => [chroma, x, 0.],
        1 => [x, chroma, 0.],
        2 => [0., chroma, x],
        3 => [0., x, chroma],
        4 => [x, 0., chroma],
        _ => [chroma, 0., x],
    };
    [r + 0.08, g + 0.08, b + 0.08, 1.]
}
const MAX_PRIMITIVES: usize = 128 * 1024 * 1024 / size_of::<CanvasPrimitive>();

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasPalette {
    pub mesh: Color,
    pub image_bounds: Color,
    pub deformer: Color,
    pub deformer_frame: Color,
    pub glue: Color,
    pub mesh_selected: Color,
    pub hollow: Color,
    pub restricted: Color,
    pub restricted_border: Color,
    pub selection_region: Color,
}
impl CanvasPalette {
    pub fn new(dark: bool) -> Self {
        let rgb = |v: u32| {
            [
                ((v >> 16) & 255) as f32 / 255.,
                ((v >> 8) & 255) as f32 / 255.,
                (v & 255) as f32 / 255.,
                1.,
            ]
        };
        Self {
            mesh: rgb(0x909090),
            image_bounds: rgb(if dark { 0x6b91b5 } else { 0x476b8e }),
            deformer: rgb(0x62c878),
            deformer_frame: rgb(if dark { 0x669eff } else { 0x2864dc }),
            glue: rgb(0xffd000),
            mesh_selected: rgb(0xff0000),
            hollow: rgb(0xffffff),
            restricted: rgb(0xb0b0b0),
            restricted_border: rgb(0x505050),
            selection_region: rgb(if dark { 0xb0b0b0 } else { 0x606060 }),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CanvasOptions {
    pub lines: bool,
    pub markers: bool,
}
impl Default for CanvasOptions {
    fn default() -> Self {
        Self {
            lines: true,
            markers: true,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrimitiveKind {
    Line,
    Marker,
    Triangle,
    WeightedTriangle,
    GradientTriangle,
    BoneShaft,
    Capsule,
    BoneJoint,
    IconOutline,
    BoneCircle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CanvasRenderStats {
    pub instances: usize,
    pub upload_bytes: usize,
    pub draw_calls: usize,
    pub cached: bool,
}

/// Four float4s, with exactly the same initialized layout on both GPU backends.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasPrimitive {
    /// Line or bone endpoints; marker center/half size; triangle first two points.
    pub geometry: [f32; 4],
    /// Kind, then line width; marker corner radius/border width;
    /// triangle's third point; shaft half-width, aperture half-width and shoulder distance;
    /// or the circular icon's direction and inner radius.
    pub parameters: [f32; 4],
    pub color: Color,
    /// Shaft tip trim, seat radius, and nose half-width. For a circular icon, the face color.
    pub border: Color,
}
impl CanvasPrimitive {
    pub fn kind(&self) -> PrimitiveKind {
        match self.parameters[0] {
            0. => PrimitiveKind::Line,
            1. => PrimitiveKind::Marker,
            3. => PrimitiveKind::WeightedTriangle,
            4. => PrimitiveKind::GradientTriangle,
            5. => PrimitiveKind::BoneShaft,
            6. => PrimitiveKind::Capsule,
            7. => PrimitiveKind::BoneJoint,
            8. => PrimitiveKind::IconOutline,
            9. => PrimitiveKind::BoneCircle,
            _ => PrimitiveKind::Triangle,
        }
    }
    pub fn bounds(&self) -> [f32; 4] {
        let [x, y, a, b] = self.geometry;
        match self.kind() {
            PrimitiveKind::Line => {
                let r = self.parameters[1] / 2. + 1.;
                [x.min(a) - r, y.min(b) - r, x.max(a) + r, y.max(b) + r]
            }
            PrimitiveKind::BoneShaft | PrimitiveKind::Capsule => {
                let pad = self.parameters[1] + BONE_OUTLINE_WIDTH + 1.;
                [
                    x.min(a) - pad,
                    y.min(b) - pad,
                    x.max(a) + pad,
                    y.max(b) + pad,
                ]
            }
            PrimitiveKind::Marker | PrimitiveKind::BoneJoint | PrimitiveKind::BoneCircle => {
                let pad = if self.kind() == PrimitiveKind::Marker {
                    1.
                } else {
                    1. + BONE_OUTLINE_WIDTH
                };
                [x - a - pad, y - b - pad, x + a + pad, y + b + pad]
            }
            PrimitiveKind::Triangle
            | PrimitiveKind::IconOutline
            | PrimitiveKind::WeightedTriangle
            | PrimitiveKind::GradientTriangle => {
                let [_, c, d, _] = self.parameters;
                [
                    x.min(a).min(c) - 1.,
                    y.min(b).min(d) - 1.,
                    x.max(a).max(c) + 1.,
                    y.max(b).max(d) + 1.,
                ]
            }
        }
    }

    /// Gradient faces share opacity and interpolate between two RGB colors.
    /// `border.xyz` holds the three interpolation factors and `border.w` stores
    /// the second RGB8 color as an exact, integer-valued f32 (24 bits).
    pub fn gradient_color(&self, influence: f32) -> Color {
        let other = rgb_color(self.border[3] as u32, self.color[3]);
        std::array::from_fn(|i| other[i] + (self.color[i] - other[i]) * influence.clamp(0., 1.))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CanvasDrawList {
    pub primitives: Vec<CanvasPrimitive>,
}

/// Per-viewport cache. Unchanged repaints reuse both the instance allocation and
/// the native texture; pointer-only state changes rebuild without model evaluation.
#[derive(Default)]
pub struct CanvasOverlayCache {
    cached: Option<(
        OverlaySnapshot,
        Point,
        CanvasPalette,
        CanvasOptions,
        std::sync::Arc<CanvasDrawList>,
    )>,
}
impl CanvasOverlayCache {
    pub fn prepare(
        &mut self,
        overlay: &OverlaySnapshot,
        extent: Point,
        palette: CanvasPalette,
        options: CanvasOptions,
    ) -> Result<std::sync::Arc<CanvasDrawList>> {
        if let Some((old, e, p, o, list)) = &self.cached {
            if old == overlay && *e == extent && *p == palette && *o == options {
                return Ok(list.clone());
            }
        }
        let capacity = self
            .cached
            .as_ref()
            .map_or(0, |(_, _, _, _, list)| list.primitives.len());
        let list = std::sync::Arc::new(CanvasDrawList::build(
            overlay, extent, palette, options, capacity,
        )?);
        self.cached = Some((overlay.clone(), extent, palette, options, list.clone()));
        Ok(list)
    }
}
impl CanvasDrawList {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn uses_skeletal_shader(&self) -> bool {
        // Tags 5 and up are the skeletal primitives in both native shaders.
        self.primitives
            .iter()
            .any(|primitive| primitive.parameters[0] >= 5.)
    }

    pub fn new(
        overlay: &OverlaySnapshot,
        extent: Point,
        p: CanvasPalette,
        options: CanvasOptions,
    ) -> Result<Self> {
        Self::build(overlay, extent, p, options, 0)
    }

    fn build(
        overlay: &OverlaySnapshot,
        extent: Point,
        p: CanvasPalette,
        options: CanvasOptions,
        capacity: usize,
    ) -> Result<Self> {
        ensure!(
            extent.iter().all(|v| v.is_finite() && *v > 0.),
            "Invalid canvas extent"
        );
        let mut b = Builder {
            list: Self {
                primitives: Vec::with_capacity(capacity),
            },
            extent,
            overflow: false,
        };
        if overlay.glue_weight_opacity > 0. {
            for mesh in &overlay.glue_weight_meshes {
                for (points, influences) in &mesh.triangles {
                    b.push(CanvasPrimitive {
                        geometry: [points[0].x, points[0].y, points[1].x, points[1].y],
                        parameters: [4., points[2].x, points[2].y, 0.],
                        color: rgb_color(GLUE_WEIGHT_A, overlay.glue_weight_opacity),
                        border: [
                            influences[0],
                            influences[1],
                            influences[2],
                            GLUE_WEIGHT_B as f32,
                        ],
                    });
                }
            }
        }
        if let Some(weights) = &overlay.selection_weights {
            for (points, influences) in &weights.triangles {
                b.push(CanvasPrimitive {
                    geometry: [points[0].x, points[0].y, points[1].x, points[1].y],
                    parameters: [3., points[2].x, points[2].y, 0.],
                    color: weights.color,
                    border: [influences[0], influences[1], influences[2], 0.],
                });
            }
        }
        let bones = if options.lines {
            BoneGeometry::prepare(&overlay.bones)
        } else {
            Vec::new()
        };
        if options.lines {
            b.mesh_lines(
                &overlay.lines,
                &overlay.mesh_styles,
                |s| &s.lines,
                1.,
                alpha(p.mesh, 0.45),
                0.9,
                false,
            );
            b.lines(
                &overlay.reference_lines,
                style::IDLE_LINE_WIDTH,
                alpha(p.mesh, 0.5),
            );
            b.dashes(
                &overlay.image_bounds,
                style::IDLE_LINE_WIDTH,
                alpha(p.image_bounds, 0.55),
            );
            b.mesh_lines(
                &overlay.automatic_lines,
                &overlay.mesh_styles,
                |s| &s.automatic_lines,
                style::IDLE_LINE_WIDTH,
                alpha(p.mesh, 0.55),
                0.65,
                true,
            );
            if let Some(o) = overlay.origin_crosshair {
                b.line(
                    [o.x - 10., o.y],
                    [o.x + 10., o.y],
                    1.,
                    [224. / 255., 85. / 255., 85. / 255., 0.6],
                );
                b.line(
                    [o.x, o.y - 10.],
                    [o.x, o.y + 10.],
                    1.,
                    [85. / 255., 181. / 255., 85. / 255., 0.6],
                );
            }
            b.lines(&overlay.guide_lines, 0.5, alpha(p.mesh, 0.18));
            b.mesh_lines(
                &overlay.accent_lines,
                &overlay.mesh_styles,
                |s| &s.accent_lines,
                1.,
                alpha(p.mesh, 0.8),
                1.,
                false,
            );
            b.mesh_lines(
                &overlay.hover_lines,
                &overlay.mesh_styles,
                |s| &s.hover_lines,
                1.,
                p.mesh,
                1.,
                false,
            );
            b.dashes(&overlay.bone_parent_links, 1., BONE_PARENT_LINK_COLOR);
            b.bones(&bones, BoneLayer::Normal);
            for d in &overlay.deformers {
                let opacity = if d.outline_only {
                    if d.hovered {
                        0.75
                    } else {
                        style::WARP_OUTLINE_OPACITY
                    }
                } else if d.hovered {
                    0.5
                } else if d.selected {
                    0.32
                } else {
                    0.2
                };
                let color = if d.kind == zipzi_editor_core::ControlKind::Warp {
                    p.mesh
                } else {
                    p.deformer_frame
                };
                b.lines(
                    &d.lines,
                    style::line_width(d.selected),
                    alpha(color, opacity),
                );
            }
            b.lines(
                &overlay.bezier_lines,
                style::ACTIVE_LINE_WIDTH,
                alpha(p.deformer, 0.28),
            );
            b.lines(&overlay.bezier_tangents, 1., alpha(p.deformer, 0.85));
            b.lines(
                &overlay.gizmo_lines,
                style::IDLE_LINE_WIDTH,
                alpha(p.deformer, 0.45),
            );
            b.lines(&overlay.warp_frame_lines, 1., alpha(p.deformer_frame, 0.95));
            for glue in &overlay.glues {
                b.dashes(
                    &glue.pairs,
                    style::line_width(glue.selected),
                    alpha(p.glue, if glue.hovered { 1. } else { 0.85 }),
                );
            }
            for selected in [false, true] {
                for bone in overlay
                    .rotation_bones
                    .iter()
                    .filter(|b| b.selected == selected)
                {
                    let color = if selected {
                        p.deformer_frame
                    } else {
                        alpha(
                            p.mesh,
                            if bone.hovered {
                                0.65
                            } else {
                                style::ROTATION_IDLE_OPACITY
                            },
                        )
                    };
                    let [a, bone_shoulder, c, d] = bone.points.map(pt);
                    b.triangle(a, bone_shoulder, c, color);
                    b.triangle(a, c, d, color);
                }
            }
        }
        if options.markers {
            let markers = |ownership: Option<Color>| {
                std::array::from_fn::<_, 8, _>(|flags| {
                    let (color, mut border) = control_colors(
                        flags & 1 != 0,
                        flags & 2 != 0,
                        flags & 4 != 0,
                        ownership.unwrap_or(p.mesh_selected),
                        p,
                    );
                    if let Some(tint) = ownership
                        && flags & 4 != 0
                    {
                        border = if flags & 2 != 0 {
                            [
                                tint[0] * 0.5 + 0.5,
                                tint[1] * 0.5 + 0.5,
                                tint[2] * 0.5 + 0.5,
                                1.,
                            ]
                        } else if flags & 1 != 0 {
                            [0.08, 0.08, 0.08, 1.]
                        } else {
                            tint
                        };
                    }
                    let r = style::POINT_RADIUS;
                    color
                        .iter()
                        .chain(&border)
                        .all(|v| v.is_finite())
                        .then_some(CanvasPrimitive {
                            geometry: [0., 0., r, r],
                            parameters: [1., r, 1., 0.],
                            color,
                            border,
                        })
                })
            };
            let mesh_markers: Vec<_> = if overlay.mesh_styles.is_empty() {
                vec![(0..overlay.vertices.len(), markers(None))]
            } else {
                overlay
                    .mesh_styles
                    .iter()
                    .map(|s| {
                        (
                            s.vertices.clone(),
                            markers(Some(mesh_edit_color(s.color_index))),
                        )
                    })
                    .collect()
            };
            for grid in [true, false] {
                for emphasized in [false, true] {
                    for (range, markers) in &mesh_markers {
                        for v in overlay
                            .vertices
                            .get(range.clone())
                            .unwrap_or_default()
                            .iter()
                            .filter(|v| {
                                (v.kind == K::WarpGrid) == grid
                                    && (v.selected || v.hovered) == emphasized
                            })
                        {
                            if v.kind == K::Mesh {
                                let flags = usize::from(v.selected)
                                    | (usize::from(v.hovered) << 1)
                                    | (usize::from(v.editable) << 2);
                                if let Some(mut marker) = markers[flags] {
                                    let [x, y] = pt(v.position);
                                    let r = style::POINT_RADIUS;
                                    if x.is_finite()
                                        && y.is_finite()
                                        && x + r + 1. >= 0.
                                        && y + r + 1. >= 0.
                                        && x - r - 1. <= extent[0]
                                        && y - r - 1. <= extent[1]
                                    {
                                        marker.geometry[0] = x;
                                        marker.geometry[1] = y;
                                        b.push_visible(marker);
                                    }
                                }
                            } else {
                                b.vertex(v, p);
                            }
                        }
                    }
                }
            }
            if let Some(weights) = &overlay.selection_weights {
                for &(position, weight, kind) in &weights.points {
                    let r = if kind == K::WarpGrid {
                        style::WARP_GRID_POINT_RADIUS
                    } else {
                        style::POINT_RADIUS
                    };
                    let mut color = weights.color;
                    for c in &mut color[..3] {
                        *c = 1. - (1. - *c) * weight;
                    }
                    color[3] = 1.;
                    b.marker(
                        pt(position),
                        [r; 2],
                        if kind == K::Mesh { r } else { 0. },
                        1.,
                        color,
                        [0., 0., 0., 1.],
                    );
                }
            }
            for h in &overlay.handles {
                if h.movement {
                    // The application paints Kit's standard Move SVG above this surface.
                    continue;
                }
                b.control(
                    [h.position.x, h.position.y],
                    style::POINT_RADIUS,
                    h.round || h.tangent,
                    h.selected || h.tangent,
                    h.hovered,
                    h.editable,
                    p.deformer,
                    p,
                );
            }
            // Highest-priority coincident endpoint wins. Spatial buckets keep seams linear.
            let mut buckets: [Vec<_>; 16] = std::array::from_fn(|_| Vec::new());
            for v in overlay.glues.iter().flat_map(|g| &g.points) {
                let priority =
                    v.state as usize * 4 + usize::from(v.selected) * 2 + usize::from(v.hovered);
                buckets[priority].push(v);
            }
            let mut cells = std::collections::HashMap::<(i64, i64), usize>::new();
            let mut kept = Vec::<(Point, Option<usize>)>::new();
            for v in buckets.into_iter().flatten().rev() {
                let pos = [v.position.x, v.position.y];
                if !pos.iter().all(|v| v.is_finite()) {
                    continue;
                }
                let cell = ((pos[0] * 2.).floor() as i64, (pos[1] * 2.).floor() as i64);
                if (-1..=1).any(|dx: i64| {
                    (-1..=1).any(|dy: i64| {
                        cells
                            .get(&(cell.0.saturating_add(dx), cell.1.saturating_add(dy)))
                            .is_some_and(|&first| {
                                std::iter::successors(Some(first), |&slot| kept[slot].1).any(
                                    |slot| {
                                        let (p, _) = kept[slot];
                                        (p[0] - pos[0]).hypot(p[1] - pos[1]) < 0.5
                                    },
                                )
                            })
                    })
                }) {
                    continue;
                }
                let previous = cells.insert(cell, kept.len());
                kept.push((pos, previous));
                match v.state {
                    GluePointState::Binding | GluePointState::Editable => b.marker(
                        pos,
                        [style::POINT_RADIUS; 2],
                        0.,
                        1.,
                        if v.selected {
                            p.mesh_selected
                        } else {
                            p.hollow
                        },
                        if v.hovered { p.deformer } else { p.glue },
                    ),
                    GluePointState::Reference => b.marker(
                        pos,
                        [style::POINT_RADIUS; 2],
                        0.,
                        1.,
                        [0.; 4],
                        alpha(p.glue, if v.hovered { 1. } else { 0.4 }),
                    ),
                    GluePointState::Restricted => b.control(
                        pos,
                        style::POINT_RADIUS,
                        false,
                        false,
                        v.hovered,
                        false,
                        p.glue,
                        p,
                    ),
                }
            }
        }
        // IK controls stay above scene geometry. Transient selection feedback follows.
        if options.lines {
            b.bones(&bones, BoneLayer::Ik);
        }
        let restrictions = &overlay.bone_handle_restrictions;
        let handle_color = |reason: &Option<String>| {
            if reason.is_some() {
                p.restricted
            } else {
                rgb_color(BONE_HANDLE, 1.)
            }
        };
        // Keep the selected pivot center with the transform handles, above IK and mesh controls.
        for shape in bones.iter().filter(|shape| shape.bone.selected) {
            let radius = shape.joint_radius * (1. - PIVOT_RIM_FRACTION);
            let opacity = shape
                .bone
                .color
                .map_or(1., |rgba| (rgba as u8) as f32 / 255.);
            b.marker(
                pt(shape.bone.origin),
                [radius; 2],
                radius,
                0.,
                alpha(handle_color(&restrictions.translate), opacity),
                [0.; 4],
            );
        }
        if options.lines {
            // Keep the arrow visible even when the parent tip coincides with a joint.
            for &(child_root, parent_tip) in &overlay.bone_parent_links {
                b.bone_parent_arrowhead(child_root, parent_tip);
            }
        }
        let handle = rgb_color(BONE_HANDLE, 1.);
        if let Some(ring) = overlay.bone_ring {
            if options.lines {
                if let Some(edges) = overlay.bone_scale_edges {
                    let opacity = if overlay.active_gesture == Some(CanvasGestureKind::Rotate) {
                        0.55
                    } else {
                        1.
                    };
                    for ((a, c), restriction) in edges.into_iter().zip([
                        &restrictions.scale_x,
                        &restrictions.scale_y,
                        &restrictions.scale_y,
                    ]) {
                        let handle = handle_color(restriction);
                        b.dashes(&[(a, c)], 0.9, alpha(handle, opacity * 0.62));
                        let (dx, dy) = (c.x - a.x, c.y - a.y);
                        let fraction = (10. / dx.hypot(dy).max(1.)).min(0.26);
                        let at = |t: f32| [a.x + t * dx, a.y + t * dy];
                        b.capsule(
                            at(0.5 - fraction),
                            at(0.5 + fraction),
                            1.25,
                            alpha(handle, opacity),
                        );
                    }
                }
                let origin = pt(ring.origin);
                let [dx, dy] = ring.direction;
                let nub = [origin[0] + ring.radius * dx, origin[1] + ring.radius * dy];
                // Paint the two silhouettes together so the nub joins the ring without a seam.
                for (margin, ink) in [
                    (BONE_OUTLINE_WIDTH, rgb_color(0, BONE_OUTLINE_OPACITY)),
                    (0., handle_color(&restrictions.rotate)),
                ] {
                    let radius = ring.radius + margin;
                    b.marker(
                        origin,
                        [radius; 2],
                        radius,
                        1.75 + 2. * margin,
                        [0.; 4],
                        ink,
                    );
                    let dot = 2.75 + margin;
                    b.marker(nub, [dot; 2], dot, 0., ink, [0.; 4]);
                }
            }
            if options.markers
                && let Some((tip, editable)) = overlay.bone_length_handle
            {
                let [dx, dy] = ring.direction;
                let at = |t: f32| [tip.x - t * dy, tip.y + t * dx];
                b.capsule(
                    at(-3.5),
                    at(3.5),
                    1.25,
                    if editable { handle } else { p.restricted },
                );
            }
        }
        if let Some((a, c)) = overlay.marquee {
            let min = [a.x.min(c.x), a.y.min(c.y)];
            let max = [a.x.max(c.x), a.y.max(c.y)];
            b.marker(
                [(min[0] + max[0]) / 2., (min[1] + max[1]) / 2.],
                [(max[0] - min[0]) / 2., (max[1] - min[1]) / 2.],
                0.,
                0.,
                alpha(p.selection_region, 0.12),
                [0.; 4],
            );
            b.lines(
                &[
                    (a, ViewportPoint { x: c.x, y: a.y }),
                    (ViewportPoint { x: c.x, y: a.y }, c),
                    (c, ViewportPoint { x: a.x, y: c.y }),
                    (ViewportPoint { x: a.x, y: c.y }, a),
                ],
                1.,
                p.selection_region,
            );
        }
        if overlay.lasso.len() >= 2 {
            b.polygon(&overlay.lasso, alpha(p.selection_region, 0.12))?;
            for pair in overlay.lasso.windows(2) {
                b.line(pt(pair[0]), pt(pair[1]), 1., p.selection_region);
            }
            // Keep the legacy eight-pixel closure cadence, including its 4096 bound.
            let first = pt(overlay.lasso[0]);
            let last = pt(*overlay.lasso.last().unwrap());
            let steps = ((first[0] - last[0]).hypot(first[1] - last[1]) / 8.)
                .ceil()
                .clamp(1., 4096.) as usize;
            let at = |t| {
                [
                    last[0] + (first[0] - last[0]) * t,
                    last[1] + (first[1] - last[1]) * t,
                ]
            };
            for i in 0..steps {
                b.line(
                    at(i as f32 / steps as f32),
                    at((i as f32 + 0.5) / steps as f32),
                    1.,
                    alpha(p.selection_region, 0.7),
                );
            }
        }
        if let Some(brush) = overlay.selection_brush {
            let center = pt(brush.position);
            let r = brush.radius;
            if brush.shape == zipzi_editor_core::BrushShape::Circle {
                b.marker(center, [r; 2], r, 1., [0.; 4], p.selection_region);
            } else {
                let h = if brush.shape == zipzi_editor_core::BrushShape::Line {
                    r * 0.1
                } else {
                    r
                };
                let (sin, cos) = brush.angle.to_radians().sin_cos();
                let corners = [[-r, -h], [r, -h], [r, h], [-r, h]]
                    .map(|[x, y]| [center[0] + x * cos - y * sin, center[1] + x * sin + y * cos]);
                for i in 0..4 {
                    b.line(corners[i], corners[(i + 1) % 4], 1., p.selection_region);
                }
            }
            // An erase stroke has a minus sign distinct from ordinary painting.
            if brush.subtract {
                b.line(
                    [center[0] - 4., center[1]],
                    [center[0] + 4., center[1]],
                    1.,
                    p.selection_region,
                );
            }
        }
        ensure!(!b.overflow, "Canvas overlay exceeds instance budget");
        Ok(b.list)
    }
}

fn alpha(mut c: Color, a: f32) -> Color {
    c[3] *= a;
    c
}
fn pt(p: ViewportPoint) -> Point {
    [p.x, p.y]
}

fn control_colors(
    selected: bool,
    hovered: bool,
    editable: bool,
    color: Color,
    p: CanvasPalette,
) -> (Color, Color) {
    let fill = if !editable {
        p.restricted
    } else if selected {
        color
    } else {
        p.hollow
    };
    let border = if hovered {
        p.deformer
    } else if !editable {
        p.restricted_border
    } else if selected {
        color
    } else {
        [0., 0., 0., 1.]
    };
    (fill, border)
}
struct Builder {
    list: CanvasDrawList,
    extent: Point,
    overflow: bool,
}
impl Builder {
    fn mesh_lines(
        &mut self,
        lines: &[(ViewportPoint, ViewportPoint)],
        styles: &[zipzi_editor_core::OverlayMeshStyle],
        range: impl Fn(&zipzi_editor_core::OverlayMeshStyle) -> &std::ops::Range<usize>,
        width: f32,
        fallback: Color,
        opacity: f32,
        dashed: bool,
    ) {
        let mut paint = |lines: &[_], color| {
            if dashed {
                self.dashes(lines, width, color);
            } else {
                self.lines(lines, width, color);
            }
        };
        if styles.is_empty() {
            paint(lines, fallback);
        } else {
            for style in styles {
                if let Some(lines) = lines.get(range(style).clone()) {
                    paint(lines, alpha(mesh_edit_color(style.color_index), opacity));
                }
            }
        }
    }

    fn push(&mut self, p: CanvasPrimitive) {
        if !p
            .geometry
            .iter()
            .chain(&p.parameters)
            .chain(&p.color)
            .chain(&p.border)
            .all(|v| v.is_finite())
        {
            return;
        }
        let bounds = p.bounds();
        if bounds[2] < 0.
            || bounds[3] < 0.
            || bounds[0] > self.extent[0]
            || bounds[1] > self.extent[1]
        {
            return;
        }
        self.push_visible(p);
    }
    fn push_visible(&mut self, p: CanvasPrimitive) {
        if self.list.primitives.len() >= MAX_PRIMITIVES {
            self.overflow = true;
            return;
        }
        self.list.primitives.push(p);
    }
    fn line(&mut self, a: Point, b: Point, width: f32, color: Color) {
        if !width.is_finite() || width <= 0. || a == b {
            return;
        }
        let Some((lo, hi)) = clip_interval(a, b, self.extent, width / 2. + 1.) else {
            return;
        };
        let at = |t: f64| {
            std::array::from_fn(|i| {
                (f64::from(a[i]) + (f64::from(b[i]) - f64::from(a[i])) * t) as f32
            })
        };
        let (a, b) = if lo == 0. && hi == 1. {
            (a, b)
        } else {
            (at(lo), at(hi))
        };
        self.push(CanvasPrimitive {
            geometry: [a[0], a[1], b[0], b[1]],
            parameters: [0., width, 0., 0.],
            color,
            border: [0.; 4],
        });
    }
    fn lines(&mut self, edges: &[(ViewportPoint, ViewportPoint)], width: f32, color: Color) {
        if !width.is_finite() || width <= 0. || !color.iter().all(|v| v.is_finite()) {
            return;
        }
        let [width_limit, height_limit] = self.extent;
        let inside =
            |p: ViewportPoint| p.x >= 0. && p.x <= width_limit && p.y >= 0. && p.y <= height_limit;
        for &(a, b) in edges {
            if a == b {
                continue;
            }
            if inside(a) && inside(b) {
                // In-bounds comparisons also reject non-finite endpoints.
                self.push_visible(CanvasPrimitive {
                    geometry: [a.x, a.y, b.x, b.y],
                    parameters: [0., width, 0., 0.],
                    color,
                    border: [0.; 4],
                });
            } else {
                self.line(pt(a), pt(b), width, color);
            }
        }
    }
    fn dashes(&mut self, edges: &[(ViewportPoint, ViewportPoint)], width: f32, color: Color) {
        for &(a, b) in edges {
            for (a, b) in dashed_segments(pt(a), pt(b), self.extent) {
                self.line(a, b, width, color);
            }
        }
    }
    fn bone_parent_arrowhead(&mut self, child: ViewportPoint, tip: ViewportPoint) {
        let dx = tip.x - child.x;
        let dy = tip.y - child.y;
        let distance = dx.hypot(dy);
        if !distance.is_finite() || distance == 0. {
            return;
        }
        // Cap the head in screen pixels and leave at least half of a short link for the shaft.
        let scale = (distance * 0.5).min(6.) / distance;
        let (back_x, back_y) = (dx * scale, dy * scale);
        let base = [tip.x - back_x, tip.y - back_y];
        let (side_x, side_y) = (-back_y * 0.5, back_x * 0.5);
        self.triangle(
            pt(tip),
            [base[0] + side_x, base[1] + side_y],
            [base[0] - side_x, base[1] - side_y],
            BONE_PARENT_LINK_COLOR,
        );
    }
    fn bones(&mut self, bones: &[BoneGeometry<'_>], layer: BoneLayer) {
        let mut controls = Vec::new();
        for shape in bones
            .iter()
            .filter(|s| s.bone.foreground == (layer == BoneLayer::Ik))
        {
            let bone = shape.bone;
            let o = pt(bone.origin);
            let [r, g, b, a] = bone
                .color
                .unwrap_or(zipzi_core::skeleton::BoneDisplay::DEFAULT_RGBA)
                .to_be_bytes()
                .map(|v| f32::from(v) / 255.);
            let opacity = if shape.length > 0. {
                a * BONE_SHAFT_OPACITY
            } else {
                a * BONE_CONTROL_OPACITY
            };
            let fill = if bone.selected {
                rgb_color(0x00edff, a)
            } else if bone.hovered {
                let toward_white = |channel| channel + (1. - channel) * 0.72;
                [toward_white(r), toward_white(g), toward_white(b), a]
            } else {
                [r, g, b, opacity]
            };
            if shape.width > 0. && shape.length > shape.seat_radius + shape.tip_trim {
                let width = shape.width;
                let [shoulder, opening, nose] =
                    style::bone_profile(shape.length, width, bone.constrained);
                self.push(CanvasPrimitive {
                    geometry: [o[0], o[1], bone.tip.x, bone.tip.y],
                    parameters: [5., width, opening, shoulder],
                    color: fill,
                    border: [shape.tip_trim, shape.seat_radius, nose, 0.],
                });
            }
            if shape.glyph.is_some() || shape.length == 0. {
                let mut control_fill = fill;
                if !bone.selected && !bone.hovered {
                    control_fill[3] = a * BONE_CONTROL_OPACITY;
                }
                controls.push((shape, control_fill));
            } else {
                // Use the same pivot opacity as the zero-length controls.
                let center_opacity = if bone.selected {
                    a
                } else {
                    a * BONE_CONTROL_OPACITY
                };
                self.bone_icon(shape, o, fill, center_opacity);
            }
        }
        // Authored controls remain accessible above the shafts they manipulate.
        controls.sort_by_key(|(shape, _)| shape.bone.icon_order);
        for (shape, fill) in controls {
            let origin = pt(shape.bone.origin);
            self.bone_icon(shape, origin, fill, fill[3]);
        }
    }

    fn capsule(&mut self, a: Point, b: Point, radius: f32, color: Color) {
        self.push(CanvasPrimitive {
            geometry: [a[0], a[1], b[0], b[1]],
            parameters: [6., radius, 0., 0.],
            color,
            border: [0.; 4],
        });
    }

    fn bone_icon(&mut self, shape: &BoneGeometry<'_>, o: Point, fill: Color, center_opacity: f32) {
        let scale = shape.icon_scale;
        let (dir_y, dir_x) = shape.bone.icon_angle.sin_cos();
        let (sin, cos) = (dir_y * scale, dir_x * scale);
        let point = |[x, y]: Point| [o[0] + cos * x - sin * y, o[1] + sin * x + cos * y];
        if let Some(glyph) = shape.glyph {
            if scale == 0. {
                return;
            }
            // Include the outline when culling rotated glyphs near the viewport edge.
            let pad = 8. * (cos.abs() + sin.abs()) + BONE_OUTLINE_WIDTH + 1.;
            if o[0] < -pad
                || o[1] < -pad
                || o[0] > self.extent[0] + pad
                || o[1] > self.extent[1] + pad
            {
                return;
            }
            let face = alpha(fill, ICON_FACE_OPACITY);
            if shape.bone.icon == "circle" {
                // The ring and its notch share one analytic primitive at any zoom.
                self.push(CanvasPrimitive {
                    geometry: [o[0], o[1], shape.seat_radius, shape.seat_radius],
                    parameters: [9., dir_x, dir_y, 5.7 * scale],
                    color: fill,
                    border: face,
                });
                return;
            }
            let Some(mesh) = glyph.mesh(scale) else {
                return;
            };
            let outline = [0., 0., 0., fill[3] * BONE_OUTLINE_OPACITY];
            for &[a, b, c] in &mesh.outline {
                let [a, b, c] = [a, b, c].map(point);
                self.push(CanvasPrimitive {
                    geometry: [a[0], a[1], b[0], b[1]],
                    parameters: [8., c[0], c[1], 0.],
                    color: outline,
                    border: [0.; 4],
                });
            }
            match shape.bone.icon.as_str() {
                "square" => {
                    let [a, b, c, d] =
                        [[-5.2, -5.2], [5.2, -5.2], [5.2, 5.2], [-5.2, 5.2]].map(point);
                    self.triangle(a, b, c, face);
                    self.triangle(d, a, c, face);
                }
                _ => {}
            }
            for &[a, b, c] in &mesh.fill {
                self.triangle(point(a), point(b), point(c), fill);
            }
            return;
        }
        if shape.length == 0. {
            for (a, b) in style::BONE_CROSS_ARMS {
                self.capsule(
                    point(a),
                    point(b),
                    style::BONE_CROSS_ARM_RADIUS * scale,
                    fill,
                );
            }
        }
        self.bone_pivot(shape, o, fill, center_opacity);
    }

    fn bone_pivot(&mut self, shape: &BoneGeometry<'_>, o: Point, fill: Color, center_opacity: f32) {
        let [r, g, b, _] = fill;
        let radius = shape.joint_radius;
        let center = if shape.bone.selected {
            [0.; 4]
        } else {
            [
                0.15 + 0.15 * r,
                0.15 + 0.15 * g,
                0.15 + 0.15 * b,
                center_opacity,
            ]
        };
        self.push(CanvasPrimitive {
            geometry: [o[0], o[1], radius, radius],
            parameters: [7., radius, radius * PIVOT_RIM_FRACTION, 0.],
            color: center,
            border: fill,
        });
    }

    fn marker(
        &mut self,
        center: Point,
        half: Point,
        radius: f32,
        width: f32,
        color: Color,
        border: Color,
    ) {
        if half.iter().any(|v| *v <= 0.) {
            return;
        }
        self.push(CanvasPrimitive {
            geometry: [center[0], center[1], half[0], half[1]],
            parameters: [1., radius, width, 0.],
            color,
            border,
        });
    }
    fn control(
        &mut self,
        center: Point,
        r: f32,
        round: bool,
        selected: bool,
        hovered: bool,
        editable: bool,
        color: Color,
        p: CanvasPalette,
    ) {
        let (fill, border) = control_colors(selected, hovered, editable, color, p);
        self.marker(center, [r; 2], if round { r } else { 0. }, 1., fill, border);
    }
    fn vertex(&mut self, v: &OverlayVertex, p: CanvasPalette) {
        let r = if v.kind == K::WarpGrid {
            style::WARP_GRID_POINT_RADIUS
        } else {
            style::POINT_RADIUS
        };
        let round = matches!(v.kind, K::Mesh | K::RotationCenter | K::RotationTip);
        if !v.editable || !matches!(v.kind, K::WarpGrid | K::Warp) {
            self.control(
                pt(v.position),
                r,
                round,
                v.selected,
                v.hovered,
                v.editable,
                if v.kind == K::Mesh {
                    p.mesh_selected
                } else {
                    p.deformer
                },
                p,
            );
        } else if v.kind == K::WarpGrid {
            self.marker(
                pt(v.position),
                [r; 2],
                0.,
                if v.selected || v.hovered { 1. } else { 0. },
                if v.selected {
                    p.hollow
                } else {
                    alpha(p.mesh, if v.hovered { 1. } else { 0.6 })
                },
                if v.hovered { p.deformer } else { p.mesh },
            );
        } else {
            self.marker(
                pt(v.position),
                [r; 2],
                0.,
                1.,
                if v.selected { p.deformer } else { p.hollow },
                alpha(p.deformer, if v.selected || v.hovered { 1. } else { 0.65 }),
            );
        }
    }
    fn polygon(&mut self, points: &[ViewportPoint], color: Color) -> Result<()> {
        use lyon::{
            math::point,
            path::Path,
            tessellation::{
                BuffersBuilder, FillOptions, FillRule, FillTessellator, FillVertex, VertexBuffers,
            },
        };
        if points.len() < 3 || !points.iter().all(|p| p.x.is_finite() && p.y.is_finite()) {
            return Ok(());
        }
        let mut path = Path::builder();
        path.begin(point(points[0].x, points[0].y));
        for p in &points[1..] {
            path.line_to(point(p.x, p.y));
        }
        path.close();
        let mut geometry: VertexBuffers<Point, u32> = VertexBuffers::new();
        FillTessellator::new().tessellate_path(
            &path.build(),
            &FillOptions::default().with_fill_rule(FillRule::EvenOdd),
            &mut BuffersBuilder::new(&mut geometry, |v: FillVertex<'_>| {
                let p = v.position();
                [p.x, p.y]
            }),
        )?;
        for t in geometry.indices.chunks_exact(3) {
            let [a, b, c] = [
                geometry.vertices[t[0] as usize],
                geometry.vertices[t[1] as usize],
                geometry.vertices[t[2] as usize],
            ];
            self.triangle(a, b, c, color);
        }
        Ok(())
    }
    fn triangle(&mut self, a: Point, b: Point, c: Point, color: Color) {
        self.push(CanvasPrimitive {
            geometry: [a[0], a[1], b[0], b[1]],
            parameters: [2., c[0], c[1], 0.],
            color,
            border: [0.; 4],
        });
    }
}

/// Clip before subdivision so offscreen captures cannot generate unbounded dashes.
fn dashed_segments(a: Point, b: Point, extent: Point) -> impl Iterator<Item = (Point, Point)> {
    let (dx, dy) = (
        f64::from(b[0]) - f64::from(a[0]),
        f64::from(b[1]) - f64::from(a[1]),
    );
    let length = dx.hypot(dy);
    let at = move |d: f64| {
        [
            (f64::from(a[0]) + dx * d / length) as f32,
            (f64::from(a[1]) + dy * d / length) as f32,
        ]
    };
    let clip = if length.is_finite() && length >= 2. {
        clip_interval(a, b, extent, 4.)
    } else {
        None
    };
    clip.into_iter().flat_map(move |(lo, hi)| {
        let start = lo * length;
        let end = hi * length;
        let phase = start.rem_euclid(6.);
        // Visible dash generation is bounded even for a captured pointer far offscreen.
        let count = (((end - start) / 6.).ceil() as usize)
            .saturating_add(1)
            .min(8192);
        (0..count).filter_map(move |i| {
            let s = (i as f64 * 6. - phase).max(0.);
            let e = (i as f64 * 6. - phase + 3.).min(end - start);
            (e > s).then(|| (at(start + s), at(start + e)))
        })
    })
}

fn clip_interval(a: Point, b: Point, extent: Point, padding: f32) -> Option<(f64, f64)> {
    if !a.iter().chain(&b).all(|v| v.is_finite()) {
        return None;
    }
    if [a, b]
        .iter()
        .all(|p| (0..2).all(|i| p[i] >= 0. && p[i] <= extent[i]))
    {
        return Some((0., 1.));
    }
    let (dx, dy) = (
        f64::from(b[0]) - f64::from(a[0]),
        f64::from(b[1]) - f64::from(a[1]),
    );
    let (mut lo, mut hi) = (0_f64, 1_f64);
    for (p, q) in [
        (-dx, f64::from(a[0]) + f64::from(padding)),
        (
            dx,
            f64::from(extent[0]) + f64::from(padding) - f64::from(a[0]),
        ),
        (-dy, f64::from(a[1]) + f64::from(padding)),
        (
            dy,
            f64::from(extent[1]) + f64::from(padding) - f64::from(a[1]),
        ),
    ] {
        if p == 0. {
            if q < 0. {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0. {
                lo = lo.max(t);
            } else {
                hi = hi.min(t);
            }
        }
    }
    (lo <= hi).then_some((lo, hi))
}

#[cfg(test)]
#[path = "canvas_overlay/tests.rs"]
mod tests;
