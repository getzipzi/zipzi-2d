//! Canvas-specific visual language, independent of the application accent.
use crate::mesh_edges;
use gpui_kit::{Bounds, Hsla, Pixels, Point, Window, fill, point, px, size};
use zipzi_editor_core::ViewportPoint;
use zipzi_editor_render::canvas_overlay::{CanvasPrimitive, PrimitiveKind as K};

#[path = "canvas_overlay/bones.rs"]
mod bones;
#[cfg(test)]
#[path = "canvas_overlay/reference.rs"]
pub(crate) mod reference;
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
    fn paint_path(&mut self, path: gpui_kit::Path<Pixels>, color: Hsla);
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
    fn paint_path(&mut self, path: gpui_kit::Path<Pixels>, color: Hsla) {
        Window::paint_path(self, path, color);
    }
    fn quad_layer(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self)) {
        self.paint_layer(bounds, paint);
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    object_colors: zipzi_editor_render::canvas_overlay::ObjectOverlayColors,
    pub mesh: Hsla,
    pub image_bounds: Hsla,
    pub deformer: Hsla,
    pub deformer_frame: Hsla,
    pub glue: Hsla,
    pub mesh_selected: Hsla,
    pub hollow: Hsla,
    pub restricted: Hsla,
    pub restricted_border: Hsla,
    pub selection_region: Hsla,
}
impl Palette {
    pub fn new(dark: bool) -> Self {
        let p = zipzi_editor_render::canvas_overlay::CanvasPalette::new(dark);
        Self {
            object_colors: Default::default(),
            mesh: color(p.mesh),
            image_bounds: color(p.image_bounds),
            deformer: color(p.deformer),
            deformer_frame: color(p.deformer_frame),
            glue: color(p.glue),
            mesh_selected: color(p.mesh_selected),
            selection_region: color(p.selection_region),
            hollow: color(p.hollow),
            restricted: color(p.restricted),
            restricted_border: color(p.restricted_border),
        }
    }
    pub fn with_object_colors(mut self, cx: &gpui_kit::App) -> Self {
        use crate::theme::ObjectColorKind as Kind;
        let color = |kind: Kind| {
            kind.preference(cx)
                .map(|color| rgba_components(crate::theme::rgb8(color).into()))
        };
        self.object_colors = zipzi_editor_render::canvas_overlay::ObjectOverlayColors {
            mesh: color(Kind::Mesh),
            warp: color(Kind::Warp),
            rotation: color(Kind::Rotation),
            bone: color(Kind::Bone),
        };
        self
    }
    pub fn canvas(self) -> zipzi_editor_render::canvas_overlay::CanvasPalette {
        zipzi_editor_render::canvas_overlay::CanvasPalette {
            object_colors: self.object_colors,
            mesh: rgba_components(self.mesh),
            image_bounds: rgba_components(self.image_bounds),
            deformer: rgba_components(self.deformer),
            deformer_frame: rgba_components(self.deformer_frame),
            glue: rgba_components(self.glue),
            mesh_selected: rgba_components(self.mesh_selected),
            hollow: rgba_components(self.hollow),
            restricted: rgba_components(self.restricted),
            restricted_border: rgba_components(self.restricted_border),
            selection_region: rgba_components(self.selection_region),
        }
    }
    #[cfg(test)]
    pub fn native(self) -> zipzi_editor_render::OverlayStyle {
        zipzi_editor_render::OverlayStyle {
            edge: rgba_components(self.mesh.opacity(0.45)),
            vertex: rgba_components(self.hollow),
            selected: rgba_components(self.mesh_selected),
            restricted: rgba_components(self.restricted),
        }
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
fn rgba_components(color: Hsla) -> [f32; 4] {
    let color: gpui_kit::Rgba = color.into();
    [color.r, color.g, color.b, color.a]
}

fn color(c: [f32; 4]) -> Hsla {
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
                K::Triangle => {
                    a.color == b.color && (a.color[3] == 1. || a.parameters[1] == b.parameters[1])
                }
                K::IconOutline => a.color == b.color,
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
                        mesh_edges::paint_edges_with_width(
                            std::slice::from_ref(edge),
                            origin,
                            width,
                            &mut paint,
                        );
                    }
                } else {
                    mesh_edges::paint_edges_with_width(&edges, origin, width, paint);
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
                        let mut path = gpui_kit::Path::new(p[0]);
                        path.push_triangle(
                            (p[0], p[1], p[2]),
                            (point(0., 1.), point(0., 1.), point(0., 1.)),
                        );
                        path.bounds = path.bounds.dilate(px(1.));
                        let u = vertices.iter().map(|(_, uv)| uv[0]).sum::<f32>() / 3.;
                        let v = vertices.iter().map(|(_, uv)| uv[1]).sum::<f32>() / 3.;
                        let [r, g, b, a] = std::array::from_fn(|i| {
                            colors[0][i] * (1. - u - v) + colors[1][i] * u + colors[2][i] * v
                        });
                        if a > 0. {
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
                let first = run[0].geometry;
                let mut path = gpui_kit::Path::new(point_at(first[0], first[1]));
                for p in run {
                    let [x, y, a, b] = p.geometry;
                    path.push_triangle(
                        (
                            point_at(x, y),
                            point_at(a, b),
                            point_at(p.parameters[1], p.parameters[2]),
                        ),
                        (point(0., 1.), point(0., 1.), point(0., 1.)),
                    );
                }
                path.bounds = path.bounds.dilate(px(1.));
                window.paint_path(path, color(run[0].color));
            }
        }
    }
}
