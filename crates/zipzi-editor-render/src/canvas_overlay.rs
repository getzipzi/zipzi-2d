//! Ordered canvas geometry shared by Metal, D3D11 and the GPUI fallback.
//! Coordinates and stroke widths are logical pixels, colors are straight RGBA.
use anyhow::{Result, ensure};
use std::sync::Arc;
use zipzi_editor_core::{
    CanvasGestureKind, GluePointState, OverlayBone, OverlayGeometry, OverlayOnionEdge,
    OverlaySnapshot, OverlayVertex, OverlayVertexKind as K, ViewportPoint, canvas_style as style,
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
mod layers;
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
    pub object_colors: ObjectOverlayColors,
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

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ObjectOverlayColors {
    pub mesh: Option<Color>,
    pub warp: Option<Color>,
    pub rotation: Option<Color>,
    pub bone: Option<Color>,
}

fn object_rgb([r, g, b]: [u8; 3]) -> Color {
    [
        f32::from(r) / 255.,
        f32::from(g) / 255.,
        f32::from(b) / 255.,
        1.,
    ]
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
            object_colors: ObjectOverlayColors::default(),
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
#[repr(u8)]
pub enum PrimitiveKind {
    Line = 0,
    Marker = 1,
    Triangle = 2,
    WeightedTriangle = 3,
    GradientTriangle = 4,
    BoneShaft = 5,
    Capsule = 6,
    BoneJoint = 7,
    IconOutline = 8,
    BoneCircle = 9,
    VertexColorTriangle = 10,
}

impl PrimitiveKind {
    pub const fn to_tag(self) -> f32 {
        self as u8 as f32
    }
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
    /// triangle's third point and fallback coverage group; shaft half-width, aperture half-width and shoulder distance;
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
            10. => PrimitiveKind::VertexColorTriangle,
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
            | PrimitiveKind::GradientTriangle
            | PrimitiveKind::VertexColorTriangle => {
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

    /// Decode the three straight RGBA colors used by the native triangle shaders.
    /// Vertex-color faces pack RGB8 in `border.xyz` and store alpha in `color.xyz`.
    pub fn triangle_vertex_colors(&self) -> [Color; 3] {
        std::array::from_fn(|vertex| match self.kind() {
            PrimitiveKind::VertexColorTriangle => {
                rgb_color(self.border[vertex] as u32, self.color[vertex])
            }
            PrimitiveKind::GradientTriangle => {
                let other = rgb_color(self.border[3] as u32, self.color[3]);
                let factor = self.border[vertex].clamp(0., 1.);
                std::array::from_fn(|i| other[i] + (self.color[i] - other[i]) * factor)
            }
            PrimitiveKind::WeightedTriangle => alpha(self.color, self.border[vertex]),
            _ => self.color,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CanvasDrawList {
    pub primitives: Vec<CanvasPrimitive>,
    uses_skeletal_shader: bool,
}

/// Per-viewport cache. Unchanged repaints reuse both the instance allocation and
/// the native texture; pointer-only state changes rebuild without model evaluation.
#[derive(Default)]
pub struct CanvasOverlayCache {
    cached: Option<(
        Arc<OverlayGeometry>,
        Arc<[OverlayOnionEdge]>,
        BonePaintState,
        Point,
        CanvasPalette,
        CanvasOptions,
        std::sync::Arc<CanvasDrawList>,
    )>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BonePaintState {
    rotating: bool,
    translate: bool,
    rotate: bool,
    scale_x: bool,
    scale_y: bool,
}

impl BonePaintState {
    fn from_overlay(overlay: &OverlaySnapshot) -> Self {
        let restrictions = &overlay.feedback.bone_handle_restrictions;
        Self {
            rotating: overlay.feedback.active_gesture == Some(CanvasGestureKind::Rotate),
            translate: restrictions.translate.is_some(),
            rotate: restrictions.rotate.is_some(),
            scale_x: restrictions.scale_x.is_some(),
            scale_y: restrictions.scale_y.is_some(),
        }
    }
}
impl CanvasOverlayCache {
    pub fn prepare(
        &mut self,
        overlay: &OverlaySnapshot,
        extent: Point,
        palette: CanvasPalette,
        options: CanvasOptions,
    ) -> Result<std::sync::Arc<CanvasDrawList>> {
        let bone = BonePaintState::from_overlay(overlay);
        if let Some((old, old_onion_skin, b, e, p, o, list)) = &mut self.cached {
            if *b == bone
                && *e == extent
                && *p == palette
                && *o == options
                && Arc::ptr_eq(old_onion_skin, &overlay.onion_skin)
                && (Arc::ptr_eq(old, &overlay.geometry) || **old == *overlay.geometry)
            {
                *old = overlay.geometry.clone();
                return Ok(list.clone());
            }
        }
        let capacity = self
            .cached
            .as_ref()
            .map_or(0, |(_, _, _, _, _, _, list)| list.primitives.len());
        let list = std::sync::Arc::new(CanvasDrawList::build(
            overlay, extent, palette, options, capacity,
        )?);
        self.cached = Some((
            overlay.geometry.clone(),
            overlay.onion_skin.clone(),
            bone,
            extent,
            palette,
            options,
            list.clone(),
        ));
        Ok(list)
    }
}
impl CanvasDrawList {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    pub(crate) fn uses_skeletal_shader(&self) -> bool {
        self.uses_skeletal_shader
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
                uses_skeletal_shader: false,
            },
            extent,
            editing_bone_weights: overlay.editing_bone_weights,
            overflow: false,
        };
        b.onion_skins(&overlay.onion_skin);
        b.weight_fills(overlay);
        let bones = if options.lines {
            BoneGeometry::prepare(&overlay.bones)
        } else {
            Vec::new()
        };
        if options.lines {
            b.scene_lines(overlay, p, &bones);
        }
        if options.markers {
            b.scene_markers(overlay, p);
        }
        // IK controls stay above scene geometry. Transient selection feedback follows.
        if options.lines {
            b.bones(&bones, BoneLayer::Ik, p.object_colors.bone);
        }
        b.bone_handles(overlay, p, &bones, options);
        b.selection_feedback(overlay, p)?;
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
    editing_bone_weights: bool,
    overflow: bool,
}
impl Builder {
    fn onion_skins(&mut self, edges: &[OverlayOnionEdge]) {
        for edge in edges {
            let rgb = (u32::from(edge.color[0]) << 16)
                | (u32::from(edge.color[1]) << 8)
                | u32::from(edge.color[2]);
            let color = rgb_color(rgb, edge.opacity.clamp(0., 1.));
            self.line(pt(edge.points[0]), pt(edge.points[1]), 1.25, color);
        }
    }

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
        let mut end = 0;
        for style in styles {
            let range = range(style).clone();
            if range.is_empty() || range.start < end || range.end > lines.len() {
                continue;
            }
            paint(&lines[end..range.start], fallback);
            let color = style.display_color.map_or_else(
                || {
                    style
                        .color_index
                        .map_or(fallback, |index| alpha(mesh_edit_color(index), opacity))
                },
                |color| {
                    alpha(
                        object_rgb(color),
                        style.color_index.map_or(fallback[3], |_| opacity),
                    )
                },
            );
            end = range.end;
            paint(&lines[range], color);
        }
        paint(&lines[end..], fallback);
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
        self.list.uses_skeletal_shader |= matches!(
            p.kind(),
            PrimitiveKind::BoneShaft
                | PrimitiveKind::Capsule
                | PrimitiveKind::BoneJoint
                | PrimitiveKind::IconOutline
                | PrimitiveKind::BoneCircle
        );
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
            parameters: [PrimitiveKind::Line.to_tag(), width, 0., 0.],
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
                    parameters: [PrimitiveKind::Line.to_tag(), width, 0., 0.],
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
    fn bones(
        &mut self,
        bones: &[BoneGeometry<'_>],
        layer: BoneLayer,
        default_color: Option<Color>,
    ) {
        let mut controls = Vec::new();
        for shape in bones
            .iter()
            .filter(|s| s.bone.foreground == (layer == BoneLayer::Ik))
        {
            let bone = shape.bone;
            let o = pt(bone.origin);
            let [mut r, mut g, mut b, a] = bone
                .color
                .unwrap_or(zipzi_core::skeleton::BoneDisplay::DEFAULT_RGBA)
                .to_be_bytes()
                .map(|v| f32::from(v) / 255.);
            if !self.editing_bone_weights {
                let color = bone.display_color.map(object_rgb).or_else(|| {
                    bone.color
                        .is_none_or(|rgba| {
                            rgba >> 8 == zipzi_core::skeleton::BoneDisplay::DEFAULT_RGBA >> 8
                        })
                        .then_some(default_color)
                        .flatten()
                });
                if let Some([red, green, blue, _]) = color {
                    [r, g, b] = [red, green, blue];
                }
            }
            let opacity = if shape.length > 0. {
                a * BONE_SHAFT_OPACITY
            } else {
                a * BONE_CONTROL_OPACITY
            };
            let transform_selected = bone.selected && !self.editing_bone_weights;
            let highlighted = bone.hovered || (self.editing_bone_weights && bone.selected);
            let fill = if transform_selected {
                rgb_color(0x00edff, a)
            } else if highlighted {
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
                    parameters: [PrimitiveKind::BoneShaft.to_tag(), width, opening, shoulder],
                    color: fill,
                    border: [shape.tip_trim, shape.seat_radius, nose, 0.],
                });
            }
            if shape.glyph.is_some() || shape.length == 0. {
                let mut control_fill = fill;
                if !transform_selected && !highlighted {
                    control_fill[3] = if bone.icon == "ik" {
                        a
                    } else {
                        a * BONE_CONTROL_OPACITY
                    };
                }
                controls.push((shape, control_fill));
            } else {
                // Use the same pivot opacity as the zero-length controls.
                let center_opacity = if transform_selected {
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
            parameters: [PrimitiveKind::Capsule.to_tag(), radius, 0., 0.],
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
                    parameters: [
                        PrimitiveKind::BoneCircle.to_tag(),
                        dir_x,
                        dir_y,
                        5.7 * scale,
                    ],
                    color: fill,
                    border: face,
                });
                return;
            }
            let Some(mesh) = glyph.mesh(scale) else {
                return;
            };
            let face_group = self.triangle_group();
            for &[a, b, c] in &mesh.face {
                self.triangle_in_group(point(a), point(b), point(c), face, face_group);
            }
            let outline = [0., 0., 0., fill[3] * BONE_OUTLINE_OPACITY];
            let outline_group = self.triangle_group();
            for &[a, b, c] in &mesh.outline {
                let [a, b, c] = [a, b, c].map(point);
                self.push(CanvasPrimitive {
                    geometry: [a[0], a[1], b[0], b[1]],
                    parameters: [
                        PrimitiveKind::IconOutline.to_tag(),
                        c[0],
                        c[1],
                        outline_group,
                    ],
                    color: outline,
                    border: [0.; 4],
                });
            }
            match shape.bone.icon.as_str() {
                "square" => {
                    let [a, b, c, d] =
                        [[-5.2, -5.2], [5.2, -5.2], [5.2, 5.2], [-5.2, 5.2]].map(point);
                    let group = self.triangle_group();
                    self.triangle_in_group(a, b, c, face, group);
                    self.triangle_in_group(d, a, c, face, group);
                }
                _ => {}
            }
            let fill_group = self.triangle_group();
            for &[a, b, c] in &mesh.fill {
                self.triangle_in_group(point(a), point(b), point(c), fill, fill_group);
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
        let center = if shape.bone.selected && !self.editing_bone_weights {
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
            parameters: [
                PrimitiveKind::BoneJoint.to_tag(),
                radius,
                radius * PIVOT_RIM_FRACTION,
                0.,
            ],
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
            parameters: [PrimitiveKind::Marker.to_tag(), radius, width, 0.],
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
        let group = self.triangle_group();
        for t in geometry.indices.chunks_exact(3) {
            let [a, b, c] = [
                geometry.vertices[t[0] as usize],
                geometry.vertices[t[1] as usize],
                geometry.vertices[t[2] as usize],
            ];
            self.triangle_in_group(a, b, c, color, group);
        }
        Ok(())
    }

    fn triangle_group(&self) -> f32 {
        // The primitive cap keeps every group exactly representable as f32.
        (self.list.primitives.len() + 1) as f32
    }

    fn triangle(&mut self, a: Point, b: Point, c: Point, color: Color) {
        self.triangle_in_group(a, b, c, color, self.triangle_group());
    }

    fn triangle_in_group(&mut self, a: Point, b: Point, c: Point, color: Color, group: f32) {
        self.push(CanvasPrimitive {
            geometry: [a[0], a[1], b[0], b[1]],
            parameters: [PrimitiveKind::Triangle.to_tag(), c[0], c[1], group],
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
