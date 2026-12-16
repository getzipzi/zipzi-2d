//! Canvas-specific visual language, independent of the application accent.
use gpui_kit::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};
use zipzi_editor_core::ViewportPoint;
use zipzi_editor_render::canvas_overlay::{
    CanvasPalette, CanvasPrimitive, ObjectOverlayColors, PrimitiveKind as K,
};

#[path = "canvas_overlay/bones.rs"]
mod bones;
#[path = "canvas_overlay/strokes.rs"]
mod strokes;
#[cfg(test)]
#[path = "canvas_overlay/tests.rs"]
mod tests;

struct OverlayDiagnostics {
    native: bool,
    batch_edges: bool,
    hide_edges: bool,
}

static DIAGNOSTICS: std::sync::LazyLock<OverlayDiagnostics> = std::sync::LazyLock::new(|| {
    let batch = std::env::var_os("ZIPZI_TRACE_BATCH_MESH_EDGES");
    OverlayDiagnostics {
        native: batch.is_none(),
        batch_edges: batch.as_deref() != Some(std::ffi::OsStr::new("0")),
        hide_edges: std::env::var_os("ZIPZI_TRACE_HIDE_MESH_EDGES").as_deref()
            == Some(std::ffi::OsStr::new("1")),
    }
});

pub(crate) fn native_canvas_overlay() -> bool {
    DIAGNOSTICS.native
}

pub(crate) fn batch_mesh_edges() -> bool {
    DIAGNOSTICS.batch_edges
}

pub(crate) fn hide_mesh_edges() -> bool {
    DIAGNOSTICS.hide_edges
}

/// The native regression tests paint these same primitives into a headless scene.
pub(crate) trait Painter {
    fn paint_quad(&mut self, quad: gpui_kit::PaintQuad);
    fn paint_path(&mut self, path: gpui_kit::Path, color: Hsla);
    /// Only quads may be emitted inside this scope. GPUI retains their insertion
    /// order, including overlaps, without an individual bounds-tree entry.
    fn quad_layer(&mut self, _bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self))
    where
        Self: Sized,
    {
        paint(self);
    }
}
impl Painter for Window {
    fn paint_quad(&mut self, quad: gpui_kit::PaintQuad) {
        Window::paint_quad(self, quad);
    }
    fn paint_path(&mut self, path: gpui_kit::Path, color: Hsla) {
        Window::paint_path(self, path, color);
    }
    fn quad_layer(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self)) {
        self.paint_layer(bounds, paint);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Palette(CanvasPalette);

impl Palette {
    pub fn new(dark: bool) -> Self {
        Self(CanvasPalette::new(dark))
    }

    pub fn with_object_colors(mut self, colors: ObjectOverlayColors) -> Self {
        self.0.object_colors = colors;
        self
    }

    pub fn with_handle_color(mut self, color: u32) -> Self {
        self.0.bone_handle = [
            (color >> 16) as f32 / 255.,
            ((color >> 8) & 255) as f32 / 255.,
            (color & 255) as f32 / 255.,
            1.,
        ];
        self
    }

    pub fn canvas(self) -> CanvasPalette {
        self.0
    }
}

/// The fallback consumes exactly the same ordered geometry as both native backends.
#[cfg(test)]
pub(crate) fn paint_prepared<P: Painter>(
    list: &zipzi_editor_render::canvas_overlay::CanvasDrawList,
    origin: Point<Pixels>,
    window: &mut P,
) {
    paint_prepared_with_options(list, origin, FallbackOptions::default(), window);
}

pub(crate) struct FallbackOptions {
    pub batch_lines: bool,
}
impl Default for FallbackOptions {
    fn default() -> Self {
        Self { batch_lines: true }
    }
}
pub(crate) fn color(c: [f32; 4]) -> Hsla {
    gpui_kit::Rgba {
        r: c[0],
        g: c[1],
        b: c[2],
        a: c[3],
    }
    .into()
}

pub(crate) fn paint_prepared_with_options<P: Painter>(
    list: &zipzi_editor_render::canvas_overlay::CanvasDrawList,
    origin: Point<Pixels>,
    options: FallbackOptions,
    window: &mut P,
) {
    let point_at = |x, y| origin + point(px(x), px(y));
    for run in list.primitives.chunk_by(|a, b| {
        a.kind() == b.kind()
            && match a.kind() {
                K::Line => a.color == b.color && a.parameters[1] == b.parameters[1],
                K::Triangle | K::IconOutline => {
                    a.color == b.color
                        && (a.color[3] == 1.
                            || (a.parameters[3] != 0. && a.parameters[3] == b.parameters[3]))
                }
                _ => true,
            }
    }) {
        match run[0].kind() {
            K::Marker => {
                let draw = |window: &mut P| {
                    for primitive in run {
                        let [x, y, w, h] = primitive.geometry;
                        window.paint_quad(
                            fill(
                                Bounds::new(point_at(x - w, y - h), size(px(w * 2.), px(h * 2.))),
                                color(primitive.color),
                            )
                            .corner_radii(px(primitive.parameters[1]))
                            .border_widths(px(primitive.parameters[2]))
                            .border_color(color(primitive.border)),
                        );
                    }
                };
                let bounds = run
                    .iter()
                    .map(|p| {
                        let [a, b, c, d] = p.bounds();
                        Bounds::from_corners(point_at(a, b), point_at(c, d))
                    })
                    .reduce(|a, b| a.union(&b))
                    .unwrap();
                window.quad_layer(bounds, draw);
            }
            K::Line => {
                let edges: Vec<_> = run
                    .iter()
                    .map(|p| {
                        let [x, y, a, b] = p.geometry;
                        (ViewportPoint { x, y }, ViewportPoint { x: a, y: b })
                    })
                    .collect();
                let width = run[0].parameters[1];
                let ink = color(run[0].color);
                let mut paint = |path| window.paint_path(path, ink);
                if !options.batch_lines {
                    for edge in &edges {
                        strokes::paint_edges_with_width(
                            std::slice::from_ref(edge),
                            origin,
                            width,
                            &mut paint,
                        );
                    }
                } else {
                    strokes::paint_edges_with_width(&edges, origin, width, paint);
                }
            }
            K::BoneJoint | K::BoneCircle => bones::paint_joints(run, origin, window),
            K::Capsule => bones::paint_capsules(run, origin, window),
            K::BoneShaft => bones::paint_shafts(run, origin, window),
            K::WeightedTriangle | K::GradientTriangle | K::VertexColorTriangle => {
                // Match the native shader's interpolation of premultiplied vertex colors.
                for primitive in run {
                    let [x, y, a, b] = primitive.geometry;
                    let points = [
                        [x, y],
                        [a, b],
                        [primitive.parameters[1], primitive.parameters[2]],
                    ];
                    let colors = primitive
                        .triangle_vertex_colors()
                        .map(|[r, g, b, a]| [r * a, g * a, b * a, a]);
                    let steps = 16;
                    let sample = |i: usize, j: usize| {
                        let u = i as f32 / steps as f32;
                        let v = j as f32 / steps as f32;
                        (
                            [
                                points[0][0] * (1. - u - v) + points[1][0] * u + points[2][0] * v,
                                points[0][1] * (1. - u - v) + points[1][1] * u + points[2][1] * v,
                            ],
                            [u, v],
                        )
                    };
                    let mut paint = |vertices: [([f32; 2], [f32; 2]); 3]| {
                        let p = vertices.map(|(p, _)| point_at(p[0], p[1]));
                        let mut path = strokes::solid_contours();
                        triangle(&mut path, p);
                        let u = vertices.iter().map(|(_, uv)| uv[0]).sum::<f32>() / 3.;
                        let v = vertices.iter().map(|(_, uv)| uv[1]).sum::<f32>() / 3.;
                        let [r, g, b, a] = std::array::from_fn(|i| {
                            colors[0][i] * (1. - u - v) + colors[1][i] * u + colors[2][i] * v
                        });
                        if a > 0.
                            && let Ok(path) = path.build()
                        {
                            window.paint_path(path, color([r / a, g / a, b / a, a]));
                        }
                    };
                    for i in 0..steps {
                        for j in 0..steps - i {
                            paint([sample(i, j), sample(i + 1, j), sample(i, j + 1)]);
                            if i + j + 1 < steps {
                                paint([sample(i + 1, j), sample(i + 1, j + 1), sample(i, j + 1)]);
                            }
                        }
                    }
                }
            }
            K::Triangle | K::IconOutline => {
                let mut path = strokes::solid_contours();
                for p in run {
                    let [x, y, a, b] = p.geometry;
                    triangle(
                        &mut path,
                        [
                            point_at(x, y),
                            point_at(a, b),
                            point_at(p.parameters[1], p.parameters[2]),
                        ],
                    );
                }
                if let Ok(path) = path.build() {
                    window.paint_path(path, color(run[0].color));
                }
            }
        }
    }
}

// Normalize winding so overlapping triangles of either orientation add coverage.
fn triangle(path: &mut gpui_kit::PathBuilder, [a, mut b, mut c]: [Point<Pixels>; 3]) {
    let ab = b - a;
    let ac = c - a;
    if ab.x.as_f32() * ac.y.as_f32() < ab.y.as_f32() * ac.x.as_f32() {
        std::mem::swap(&mut b, &mut c);
    }
    path.move_to(a);
    path.line_to(b);
    path.line_to(c);
    path.close();
}
