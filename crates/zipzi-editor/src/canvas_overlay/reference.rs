//! Reference painter used by the native overlay parity tests.
use super::*;
use gpui_kit::{FillOptions, FillRule, PathBuilder, PathStyle, rgb, rgba};
use zipzi_editor_core::{
    GluePointState, OverlaySnapshot, OverlayVertex, OverlayVertexKind, canvas_style as style,
};

const GLUE_MARKER_RADIUS: f32 = style::POINT_RADIUS;

pub(crate) fn paint_lines(
    overlay: &OverlaySnapshot,
    bounds: Bounds<Pixels>,
    p: Palette,
    tessellated_edges: bool,
    window: &mut impl Painter,
) {
    let mut lines = |edges: &[(ViewportPoint, ViewportPoint)], width, color| {
        let paint = |path| window.paint_path(path, color);
        if tessellated_edges {
            mesh_edges::paint_edges_with_width_tessellated(edges, bounds.origin, width, paint);
        } else {
            mesh_edges::paint_edges_with_width(edges, bounds.origin, width, paint);
        }
    };
    lines(
        &overlay.reference_lines,
        style::IDLE_LINE_WIDTH,
        p.mesh.opacity(0.5),
    );
    let image_bounds: Vec<_> = overlay
        .image_bounds
        .iter()
        .flat_map(|&(a, b)| {
            dashed_segments(
                a,
                b,
                [bounds.size.width.as_f32(), bounds.size.height.as_f32()],
            )
        })
        .collect();
    lines(
        &image_bounds,
        style::IDLE_LINE_WIDTH,
        p.image_bounds.opacity(0.55),
    );
    let automatic: Vec<_> = overlay
        .automatic_lines
        .iter()
        .flat_map(|&(a, b)| {
            dashed_segments(
                a,
                b,
                [bounds.size.width.as_f32(), bounds.size.height.as_f32()],
            )
        })
        .take(100_000)
        .collect();
    lines(&automatic, style::IDLE_LINE_WIDTH, p.mesh.opacity(0.55));
    if let Some(origin) = overlay.origin_crosshair {
        let size = 10.;
        let x_axis = [(
            ViewportPoint {
                x: origin.x - size,
                y: origin.y,
            },
            ViewportPoint {
                x: origin.x + size,
                y: origin.y,
            },
        )];
        let y_axis = [(
            ViewportPoint {
                x: origin.x,
                y: origin.y - size,
            },
            ViewportPoint {
                x: origin.x,
                y: origin.y + size,
            },
        )];
        lines(&x_axis, 1.0, rgb(0xe05555).opacity(0.6).into());
        lines(&y_axis, 1.0, rgb(0x55b555).opacity(0.6).into());
    }
    lines(&overlay.guide_lines, 0.5, p.mesh.opacity(0.18));
    // Hover raises contrast rather than widening the outline over the artwork.
    lines(&overlay.accent_lines, 1., p.mesh.opacity(0.8));
    lines(&overlay.hover_lines, 1., p.mesh);
    for deformer in &overlay.deformers {
        let width = style::line_width(deformer.selected);
        let alpha = if deformer.outline_only {
            if deformer.hovered {
                0.75
            } else {
                style::WARP_OUTLINE_OPACITY
            }
        } else if deformer.hovered {
            0.5
        } else if deformer.selected {
            0.32
        } else {
            0.2
        };
        let color = if deformer.kind == zipzi_editor_core::ControlKind::Warp {
            p.mesh
        } else {
            p.deformer_frame
        };
        lines(&deformer.lines, width, color.opacity(alpha));
    }
    lines(
        &overlay.bezier_lines,
        style::ACTIVE_LINE_WIDTH,
        p.deformer.opacity(0.28),
    );
    lines(&overlay.bezier_tangents, 1., p.deformer.opacity(0.85));
    lines(
        &overlay.gizmo_lines,
        style::IDLE_LINE_WIDTH,
        p.deformer.opacity(0.45),
    );
    lines(
        &overlay.warp_frame_lines,
        1.,
        p.deformer_frame.opacity(0.95),
    );
    for glue in &overlay.glues {
        let color = p.glue;
        let dashed: Vec<_> = glue
            .pairs
            .iter()
            .flat_map(|&(a, b)| {
                dashed_segments(
                    a,
                    b,
                    [bounds.size.width.as_f32(), bounds.size.height.as_f32()],
                )
            })
            .collect();
        lines(
            &dashed,
            style::line_width(glue.selected),
            color.opacity(if glue.hovered { 1. } else { 0.85 }),
        );
    }
    // Subdue unselected bones so the artwork remains visible beneath them.
    // Selected bones paint last, matching their priority in hit testing.
    for selected in [false, true] {
        for bone in overlay
            .rotation_bones
            .iter()
            .filter(|b| b.selected == selected)
        {
            let color = if bone.selected {
                p.deformer_frame
            } else {
                p.mesh.opacity(if bone.hovered {
                    0.65
                } else {
                    style::ROTATION_IDLE_OPACITY
                })
            };
            if let Some(path) = polygon_fill_path(
                bone.points
                    .iter()
                    .map(|p| bounds.origin + point(px(p.x), px(p.y))),
            ) {
                window.paint_path(path, color);
            }
        }
    }
}

/// Clip before subdivision: extreme zoom or offscreen pairs cannot allocate unbounded dashes.
pub(super) fn dashed_segments(
    a: ViewportPoint,
    b: ViewportPoint,
    extent: [f32; 2],
) -> Vec<(ViewportPoint, ViewportPoint)> {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let length = dx.hypot(dy);
    if !length.is_finite() || length < 2. {
        return Vec::new();
    }
    let mut lo = 0_f32;
    let mut hi = 1_f32;
    for (p, q) in [
        (-dx, a.x + 4.),
        (dx, extent[0] + 4. - a.x),
        (-dy, a.y + 4.),
        (dy, extent[1] + 4. - a.y),
    ] {
        if p == 0. {
            if q < 0. {
                return Vec::new();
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
    if lo > hi {
        return Vec::new();
    }
    let start = lo * length;
    let end = hi * length;
    let position = |distance: f32| ViewportPoint {
        x: a.x + dx * (distance / length),
        y: a.y + dy * (distance / length),
    };
    // Iterate by a bounded integer count rather than adding to a large float.
    let phase = start.rem_euclid(6.);
    let count = ((end - start) / 6.).ceil() as usize + 1;
    (0..count)
        .filter_map(|i| {
            let from = (i as f32 * 6. - phase).max(0.);
            let to = (i as f32 * 6. - phase + 3.).min(end - start);
            (to > from).then(|| (position(start + from), position(start + to)))
        })
        .collect()
}

/// Shapes identify controls; selection and hover never change their extent.
fn marker(
    center: Point<Pixels>,
    r: f32,
    round: bool,
    solid: bool,
    hovered: bool,
    color: Hsla,
    p: Palette,
    window: &mut impl Painter,
) {
    let r = px(r);
    window.paint_quad(
        fill(
            Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
            if solid { color } else { p.hollow },
        )
        .corner_radii(if round { r } else { px(0.) })
        .border_widths(px(1.))
        .border_color(if hovered {
            p.deformer
        } else if solid {
            color
        } else {
            rgb(0x000000).into()
        }),
    );
}
fn restricted_marker(
    center: Point<Pixels>,
    radius: f32,
    round: bool,
    hovered: bool,
    p: Palette,
    window: &mut impl Painter,
) {
    let r = px(radius);
    window.paint_quad(
        fill(
            Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
            p.restricted,
        )
        .corner_radii(if round { r } else { px(0.) })
        .border_widths(px(1.))
        .border_color(if hovered {
            p.deformer
        } else {
            p.restricted_border
        }),
    );
}
/// A closed, even-odd polygon with bounds that retain antialiased edge coverage.
pub(crate) fn polygon_fill_path(
    mut points: impl ExactSizeIterator<Item = Point<Pixels>>,
) -> Option<gpui_kit::Path<Pixels>> {
    if points.len() < 3 {
        return None;
    }
    let mut path = PathBuilder::fill().with_style(PathStyle::Fill(
        FillOptions::default().with_fill_rule(FillRule::EvenOdd),
    ));
    path.move_to(points.next()?);
    for point in points {
        path.line_to(point);
    }
    path.close();
    path.build().ok().map(|mut path| {
        path.bounds = path.bounds.dilate(px(1.));
        path
    })
}

pub(crate) fn paint_markers(
    overlay: &OverlaySnapshot,
    origin: Point<Pixels>,
    p: Palette,
    mesh_fallback: bool,
    layer_quads: bool,
    window: &mut impl Painter,
) {
    // Selected and hovered controls win when several markers overlap.
    for grid in [true, false] {
        for emphasized in [false, true] {
            // Rotation centers mix paths and quads. Leave them outside each quad
            // layer so GPUI's primitive-type batching cannot reorder the crosshair.
            for run in overlay.vertices.chunk_by(|a, b| {
                a.kind != OverlayVertexKind::RotationCenter
                    && b.kind != OverlayVertexKind::RotationCenter
            }) {
                let visible = |v: &&OverlayVertex| {
                    (v.selected || v.hovered) == emphasized
                        && (v.kind == OverlayVertexKind::WarpGrid) == grid
                        && (mesh_fallback || v.kind != OverlayVertexKind::Mesh)
                };
                let draw = |window: &mut _| {
                    for v in run.iter().filter(visible) {
                        paint_vertex(v, origin, p, window);
                    }
                };
                if layer_quads && run[0].kind != OverlayVertexKind::RotationCenter {
                    let radius = px(zipzi_editor_render::OVERLAY_MARKER_RADIUS + 1.);
                    let bounds = run
                        .iter()
                        .filter(visible)
                        .map(|v| {
                            let center = origin + point(px(v.position.x), px(v.position.y));
                            Bounds::new(
                                center - point(radius, radius),
                                size(radius * 2., radius * 2.),
                            )
                        })
                        .reduce(|a, b| a.union(&b));
                    if let Some(bounds) = bounds {
                        window.quad_layer(bounds, draw);
                    }
                } else {
                    draw(window);
                }
            }
        }
    }
    paint_other_markers(overlay, origin, p, window);
}

pub(super) fn paint_vertex(
    v: &OverlayVertex,
    origin: Point<Pixels>,
    p: Palette,
    window: &mut impl Painter,
) {
    let center = origin + point(px(v.position.x), px(v.position.y));
    let radius = if v.kind == OverlayVertexKind::WarpGrid {
        style::WARP_GRID_POINT_RADIUS
    } else {
        style::POINT_RADIUS
    };
    let round = matches!(
        v.kind,
        OverlayVertexKind::Mesh
            | OverlayVertexKind::RotationCenter
            | OverlayVertexKind::RotationTip
    );
    if !v.editable {
        restricted_marker(center, radius, round, v.hovered, p, window);
        return;
    }
    match v.kind {
        OverlayVertexKind::WarpGrid => {
            let r = px(radius);
            window.paint_quad(
                fill(
                    Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                    if v.selected {
                        p.hollow
                    } else {
                        p.mesh.opacity(if v.hovered { 1. } else { 0.6 })
                    },
                )
                .border_widths(px(if v.selected || v.hovered { 1. } else { 0. }))
                .border_color(if v.hovered { p.deformer } else { p.mesh }),
            );
        }
        OverlayVertexKind::Warp => {
            let r = px(radius);
            window.paint_quad(
                fill(
                    Bounds::new(center - point(r, r), size(r * 2., r * 2.)),
                    if v.selected { p.deformer } else { p.hollow },
                )
                .border_widths(px(1.))
                .border_color(
                    p.deformer
                        .opacity(if v.selected || v.hovered { 1. } else { 0.65 }),
                ),
            );
        }
        _ => marker(
            center,
            radius,
            round,
            v.selected,
            v.hovered,
            if v.kind == OverlayVertexKind::Mesh {
                p.mesh_selected
            } else {
                p.deformer
            },
            p,
            window,
        ),
    }
}

fn paint_other_markers(
    overlay: &OverlaySnapshot,
    origin: Point<Pixels>,
    p: Palette,
    window: &mut impl Painter,
) {
    for handle in &overlay.handles {
        let center = origin + point(px(handle.position.x), px(handle.position.y));
        if !handle.editable {
            restricted_marker(
                center,
                style::POINT_RADIUS,
                handle.round || handle.tangent,
                handle.hovered,
                p,
                window,
            );
        } else {
            marker(
                center,
                style::POINT_RADIUS,
                handle.round || handle.tangent,
                handle.selected || handle.tangent,
                handle.hovered,
                p.deformer,
                p,
                window,
            );
        }
    }
    let mut endpoints: Vec<_> = overlay.glues.iter().flat_map(|g| g.points.iter()).collect();
    endpoints.sort_by_key(|point| (point.state, point.selected, point.hovered));
    let mut distinct: Vec<&zipzi_editor_core::OverlayGluePoint> = Vec::new();
    for endpoint in endpoints.into_iter().rev() {
        if !distinct.iter().any(|p| {
            (p.position.x - endpoint.position.x).hypot(p.position.y - endpoint.position.y) < 0.5
        }) {
            distinct.push(endpoint);
        }
    }
    for endpoint in distinct {
        let pos = endpoint.position;
        if !pos.x.is_finite() || !pos.y.is_finite() {
            continue;
        }
        let center = origin + point(px(pos.x), px(pos.y));
        let r = px(GLUE_MARKER_RADIUS);
        let bounds = Bounds::new(center - point(r, r), size(r * 2., r * 2.));
        match endpoint.state {
            GluePointState::Binding | GluePointState::Editable => {
                window.paint_quad(
                    fill(
                        bounds,
                        if endpoint.selected {
                            p.mesh_selected
                        } else {
                            p.hollow
                        },
                    )
                    .border_widths(px(1.))
                    .border_color(if endpoint.hovered {
                        p.deformer
                    } else {
                        p.glue
                    }),
                );
            }
            GluePointState::Reference => {
                window.paint_quad(fill(bounds, rgba(0)).border_widths(px(1.)).border_color(
                    if endpoint.hovered {
                        p.glue
                    } else {
                        p.glue.opacity(0.4)
                    },
                ));
            }
            GluePointState::Restricted => restricted_marker(
                center,
                style::POINT_RADIUS,
                false,
                endpoint.hovered,
                p,
                window,
            ),
        }
    }
}
