use gpui_kit::{Bounds, Path, PathVertex, Pixels, Point, point, px};
use zipzi_editor_core::ViewportPoint;

// PathBuilder tessellates with u16 indices. Independent straight strokes use four
// vertices each; keep ample headroom and bound the size of each temporary buffer.
const EDGES_PER_PATH: usize = 4096;

/// Paint equally styled mesh edges as disjoint subpaths, before vertex handles.
#[cfg(test)]
pub(crate) fn paint_edges(
    edges: &[(ViewportPoint, ViewportPoint)],
    origin: Point<Pixels>,
    paint: impl FnMut(Path<Pixels>),
) {
    paint_edges_with_width(edges, origin, 1., paint);
}

pub(crate) fn paint_edges_with_width(
    edges: &[(ViewportPoint, ViewportPoint)],
    origin: Point<Pixels>,
    width: f32,
    mut paint: impl FnMut(Path<Pixels>),
) {
    if !width.is_finite() || width <= 0. {
        return;
    }
    // These are independent straight, butt-capped strokes: two solid triangles
    // describe the same geometry as the general Lyon stroke tessellator. Keep
    // the existing chunk boundaries (including overlap/alpha behavior).
    for edges in edges.chunks(EDGES_PER_PATH) {
        let mut path = None;
        let mut minimum = point(f32::INFINITY, f32::INFINITY);
        let mut maximum = point(f32::NEG_INFINITY, f32::NEG_INFINITY);
        for (a, b) in edges {
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let length = dx.hypot(dy);
            if ![a.x, a.y, b.x, b.y, length].into_iter().all(f32::is_finite) || length == 0. {
                continue;
            }
            let normal = point(
                px(-dy / length * width * 0.5),
                px(dx / length * width * 0.5),
            );
            let a = origin + point(px(a.x), px(a.y));
            let b = origin + point(px(b.x), px(b.y));
            let path = path.get_or_insert_with(|| {
                let mut path = Path::new(a + normal);
                path.vertices.reserve(edges.len() * 6);
                path
            });
            // Bound the four stroke corners once instead of performing six
            // dependent Bounds::union operations through push_triangle.
            let corners = [a + normal, b + normal, a - normal, b - normal];
            for corner in corners {
                minimum.x = minimum.x.min(corner.x.as_f32());
                minimum.y = minimum.y.min(corner.y.as_f32());
                maximum.x = maximum.x.max(corner.x.as_f32());
                maximum.y = maximum.y.max(corner.y.as_f32());
            }
            // Preserve the exact triangles, winding, and per-chunk alpha behavior.
            path.vertices.extend([0, 1, 2, 2, 1, 3].map(|i| PathVertex {
                xy_position: corners[i],
                st_position: point(0., 1.),
                content_mask: Default::default(),
            }));
        }
        if let Some(mut path) = path {
            path.bounds = Bounds::from_corners(minimum.map(px), maximum.map(px));
            path.bounds = path.bounds.dilate(px(width.max(1.)));
            paint(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owned_path_scaling_reuses_vertices_and_preserves_geometry() {
        for count in [0, 3, EDGES_PER_PATH * 6] {
            for factor in [0.5, 1., 1.25, 2., 3.] {
                let mut path = Path::new(point(px(-13.25), px(117.75)));
                path.vertices.reserve(count + 16);
                path.order = 7;
                path.color = gpui_kit::rgba(0x12345678).into();
                path.content_mask.bounds = Bounds::from_corners(
                    point(px(-20.5), px(100.25)),
                    point(px(300.75), px(400.5)),
                );
                for i in 0..count / 3 {
                    let x = i as f32 * 0.125 - 100.25;
                    path.push_triangle(
                        (
                            point(px(x), px(0.25)),
                            point(px(x + 2.5), px(7.75)),
                            point(px(x - 3.25), px(-1.5)),
                        ),
                        (point(0., 0.), point(0.5, 0.), point(1., 1.)),
                    );
                }
                for vertex in &mut path.vertices {
                    vertex.content_mask = path.content_mask;
                }
                let expected = path.scale(factor);
                let buffer = path.vertices.as_ptr() as usize;
                let capacity = path.vertices.capacity();
                let scaled = path.into_scaled(factor);
                if count > 0 {
                    assert_eq!(
                        scaled.vertices.as_ptr() as usize,
                        buffer,
                        "owned scaling allocated a second vertex buffer"
                    );
                    assert_eq!(scaled.vertices.capacity(), capacity);
                }
                assert_eq!(scaled.id, expected.id);
                assert_eq!(scaled.order, expected.order);
                assert_eq!(scaled.bounds, expected.bounds);
                assert_eq!(scaled.content_mask, expected.content_mask);
                assert_eq!(scaled.color, expected.color);
                assert_eq!(scaled.vertices.len(), expected.vertices.len());
                for (a, b) in scaled.vertices.iter().zip(&expected.vertices) {
                    assert_eq!(a.xy_position, b.xy_position);
                    assert_eq!(a.st_position, b.st_position);
                    assert_eq!(a.content_mask, b.content_mask);
                }
            }
        }
    }

    #[test]
    fn direct_edges_keep_chunks_and_discard_degenerate_nonfinite_geometry() {
        let a = ViewportPoint { x: 1., y: 2. };
        let b = ViewportPoint { x: 9., y: 4. };
        let mut edges = vec![(a, b); EDGES_PER_PATH + 1];
        edges.extend([(a, a), (a, ViewportPoint { x: f32::NAN, y: 0. })]);
        let mut paths = Vec::new();
        paint_edges(&edges, point(px(0.), px(0.)), |p| paths.push(p));
        assert_eq!(paths.len(), 2);
        assert_eq!(
            paths.iter().map(|p| p.vertices.len()).sum::<usize>(),
            (EDGES_PER_PATH + 1) * 6
        );
        for width in [0., -1., f32::NAN] {
            paint_edges_with_width(&[(a, b)], point(px(0.), px(0.)), width, |_| {
                panic!("invalid stroke painted")
            });
        }
    }
}
