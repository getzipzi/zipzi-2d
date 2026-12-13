use gpui_kit::{
    Bounds, FillOptions, FillRule, Path, PathBuilder, PathStyle, Pixels, Point, point, px,
};
use zipzi_editor_core::ViewportPoint;

// Bound temporary path storage and preserve the existing per-chunk alpha behavior.
const EDGES_PER_PATH: usize = 4096;

pub(super) fn solid_contours() -> PathBuilder {
    PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
        fill_rule: FillRule::NonZero,
    }))
}

/// Paint equally styled mesh edges as disjoint subpaths, before vertex handles.
#[cfg(test)]
pub(crate) fn paint_edges(
    edges: &[(ViewportPoint, ViewportPoint)],
    origin: Point<Pixels>,
    paint: impl FnMut(Path),
) {
    paint_edges_with_width(edges, origin, 1., paint);
}

pub(crate) fn paint_edges_with_width(
    edges: &[(ViewportPoint, ViewportPoint)],
    origin: Point<Pixels>,
    width: f32,
    mut paint: impl FnMut(Path),
) {
    if !width.is_finite() || width <= 0. {
        return;
    }
    // A winding fill covers a crossing only once. Start a new source-over
    // draw whenever a butt-capped edge could overlap the current batch.
    for edges in edges.chunks(EDGES_PER_PATH) {
        let mut batch: Option<(Bounds<Pixels>, PathBuilder)> = None;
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
            let extent = normal.map(|p| p.abs());
            let bounds = Bounds::from_corners(a.min(&b) - extent, a.max(&b) + extent);
            if batch
                .as_ref()
                .is_some_and(|(previous, _)| previous.intersects(&bounds))
                && let Some((_, path)) = batch.take()
                && let Ok(path) = path.build()
            {
                paint(path);
            }
            let (previous, path) = batch.get_or_insert_with(|| (bounds, solid_contours()));
            *previous = previous.union(&bounds);
            path.move_to(a + normal);
            path.line_to(b + normal);
            path.line_to(b - normal);
            path.line_to(a - normal);
            path.close();
        }
        if let Some((_, path)) = batch
            && let Ok(path) = path.build()
        {
            paint(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reversed_strokes_keep_butt_caps_and_width_at_fractional_origins() {
        let a = ViewportPoint { x: 1., y: 2. };
        let b = ViewportPoint { x: 9., y: 2. };
        for width in [0.5, 1., 1.25, 2., 3.] {
            let mut paths = vec![];
            paint_edges_with_width(&[(a, b), (b, a)], point(px(-1.25), px(0.5)), width, |p| {
                paths.push(p)
            });
            assert_eq!(paths.len(), 2);
            assert!(paths.iter().all(|p| p.contour_segments().len() == 4));
            for p in paths.iter().flat_map(|p| p.contour_segments().flatten()) {
                assert!(p.x == -0.25 || p.x == 7.75);
                assert_eq!((p.y - 2.5).abs(), width / 2.);
            }
        }
    }

    #[test]
    fn direct_edges_keep_chunks_and_discard_degenerate_nonfinite_geometry() {
        let a = ViewportPoint { x: 1., y: 2. };
        let b = ViewportPoint { x: 9., y: 4. };
        let mut edges: Vec<_> = (0..=EDGES_PER_PATH)
            .map(|i| {
                (
                    ViewportPoint {
                        x: a.x + 10. * i as f32,
                        ..a
                    },
                    ViewportPoint {
                        x: b.x + 10. * i as f32,
                        ..b
                    },
                )
            })
            .collect();
        edges.extend([(a, a), (a, ViewportPoint { x: f32::NAN, y: 0. })]);
        let mut paths = Vec::new();
        paint_edges(&edges, point(px(0.), px(0.)), |p| paths.push(p));
        assert_eq!(paths.len(), 2);
        assert_eq!(
            paths
                .iter()
                .map(|p| p.contour_segments().len())
                .sum::<usize>(),
            (EDGES_PER_PATH + 1) * 4
        );
        for width in [0., -1., f32::NAN] {
            paint_edges_with_width(&[(a, b)], point(px(0.), px(0.)), width, |_| {
                panic!("invalid stroke painted")
            });
        }
    }
}
