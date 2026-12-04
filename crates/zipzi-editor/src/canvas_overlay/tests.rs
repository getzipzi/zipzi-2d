use super::reference::{dashed_segments, paint_markers, paint_vertex, polygon_fill_path};
use super::*;
use zipzi_editor_core::{OverlaySnapshot, OverlayVertex, OverlayVertexKind};

#[derive(Default)]
struct MarkerRecorder {
    operations: Vec<String>,
    path_bounds: Vec<Bounds<Pixels>>,
    layer: Option<Bounds<Pixels>>,
    layers: usize,
}
impl Painter for MarkerRecorder {
    fn paint_quad(&mut self, q: gpui_kit::PaintQuad) {
        if let Some(bounds) = self.layer {
            assert_eq!(
                bounds.intersect(&q.bounds),
                q.bounds,
                "layer clips a marker"
            );
        }
        self.operations.push(format!(
            "quad {:?} {:?} {:?} {:?} {:?} {:?}",
            q.bounds, q.corner_radii, q.background, q.border_widths, q.border_color, q.border_style
        ));
    }
    fn paint_path(&mut self, path: gpui_kit::Path<Pixels>, color: Hsla) {
        assert!(
            self.layer.is_none(),
            "crosshair path reordered inside a quad layer"
        );
        let points: Vec<_> = path.vertices.iter().map(|v| v.xy_position).collect();
        self.path_bounds.push(path.bounds);
        self.operations
            .push(format!("path {:?} {:?} {:?}", path.bounds, color, points));
    }
    fn quad_layer(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self)) {
        assert!(self.layer.is_none());
        self.layers += 1;
        self.layer = Some(bounds);
        paint(self);
        self.layer = None;
    }
}

#[test]
fn bone_shaft_fallback_caps_only_exposed_tips() {
    use zipzi_editor_render::canvas_overlay::{
        BONE_OUTLINE_WIDTH, CanvasDrawList, CanvasPrimitive,
    };

    for (trim, cap) in [(0., BONE_OUTLINE_WIDTH), (5., 0.)] {
        let list = CanvasDrawList {
            primitives: vec![CanvasPrimitive {
                geometry: [10., 20., 90., 20.],
                parameters: [5., 4., 0., 4.],
                color: [1.; 4],
                border: [trim, 3., 0.2, 0.],
            }],
        };
        let mut recorder = MarkerRecorder::default();
        paint_prepared_with_options(
            &list,
            point(px(0.), px(0.)),
            FallbackOptions::default(),
            &mut recorder,
        );
        let [outline, fill] = recorder.path_bounds.as_slice() else {
            panic!("Expected outline and fill paths");
        };
        assert_eq!(fill.right(), px(90. - trim));
        assert_eq!(outline.right() - fill.right(), px(cap));
    }
}

#[test]
fn point_sizes_stay_fixed_with_secondary_warp_grid_controls() {
    #[derive(Default)]
    struct BoundsRecorder(Vec<Bounds<Pixels>>);
    impl Painter for BoundsRecorder {
        fn paint_quad(&mut self, q: gpui_kit::PaintQuad) {
            self.0.push(q.bounds);
        }
        fn paint_path(&mut self, _: gpui_kit::Path<Pixels>, _: Hsla) {
            panic!("point must not grow a hover path");
        }
    }
    for kind in [
        OverlayVertexKind::Mesh,
        OverlayVertexKind::WarpGrid,
        OverlayVertexKind::Warp,
        OverlayVertexKind::RotationCenter,
        OverlayVertexKind::RotationTip,
    ] {
        for selected in [false, true] {
            for hovered in [false, true] {
                for editable in [false, true] {
                    let mut recorder = BoundsRecorder::default();
                    paint_vertex(
                        &OverlayVertex {
                            id: 0,
                            position: ViewportPoint { x: 20., y: 20. },
                            selected,
                            hovered,
                            editable,
                            kind,
                        },
                        point(px(0.), px(0.)),
                        Palette::new(true),
                        &mut recorder,
                    );
                    assert_eq!(recorder.0, {
                        let size = if kind == OverlayVertexKind::WarpGrid {
                            5.
                        } else {
                            6.
                        };
                        vec![Bounds::new(
                            point(px(20. - size / 2.), px(20. - size / 2.)),
                            gpui_kit::size(px(size), px(size)),
                        )]
                    });
                }
            }
        }
    }
}

#[test]
fn marker_layers_preserve_legacy_order_styles_and_hover_coverage() {
    let kinds = [
        OverlayVertexKind::Mesh,
        OverlayVertexKind::Warp,
        OverlayVertexKind::RotationCenter,
        OverlayVertexKind::RotationTip,
    ];
    let overlay = OverlaySnapshot {
        vertices: (0..24)
            .map(|i| OverlayVertex {
                id: i,
                kind: kinds[i as usize % kinds.len()],
                position: ViewportPoint {
                    x: (i % 3) as f32 * 2.25 - 4.,
                    y: (i % 2) as f32 * 1.5,
                },
                selected: i % 3 == 0,
                hovered: i % 2 == 0,
                editable: i % 5 != 0,
            })
            .collect(),
        ..Default::default()
    };
    let origin = point(px(20.25), px(40.5));
    for dark in [false, true] {
        for mesh_fallback in [false, true] {
            let palette = Palette::new(dark);
            let mut old = MarkerRecorder::default();
            // The original painter's order, independently of the new runs.
            for emphasized in [false, true] {
                for v in &overlay.vertices {
                    if (v.selected || v.hovered) == emphasized
                        && (mesh_fallback || v.kind != OverlayVertexKind::Mesh)
                    {
                        paint_vertex(v, origin, palette, &mut old);
                    }
                }
            }
            let mut grouped = MarkerRecorder::default();
            paint_markers(&overlay, origin, palette, mesh_fallback, true, &mut grouped);
            assert_eq!(grouped.operations, old.operations);
            assert!(grouped.layers > 0);
        }
    }
}

#[test]
fn rotation_markers_keep_screen_size_at_every_bone_scale() {
    use zipzi_editor_core::{OverlayHandle, OverlayRotationBone};
    let center = ViewportPoint { x: 40., y: 40. };
    let tip = ViewportPoint { x: 160., y: 40. };
    for editable in [false, true] {
        for hovered in [false, true] {
            let mut reference = None;
            for scale in [0.1, 1., 8.] {
                let overlay = OverlaySnapshot {
                    rotation_bones: vec![OverlayRotationBone {
                        display_color: None,
                        points: [center, center, tip, tip],
                        scale,
                        selected: true,
                        hovered: false,
                    }],
                    vertices: vec![OverlayVertex {
                        id: 0,
                        kind: OverlayVertexKind::RotationCenter,
                        position: center,
                        selected: false,
                        hovered,
                        editable,
                    }],
                    handles: vec![OverlayHandle {
                        movement: false,
                        tangent: false,
                        rotation: true,
                        position: tip,
                        round: false,
                        hovered,
                        selected: true,
                        editable,
                    }],
                    ..Default::default()
                };
                let mut recorder = MarkerRecorder::default();
                paint_markers(
                    &overlay,
                    point(px(0.), px(0.)),
                    Palette::new(false),
                    true,
                    true,
                    &mut recorder,
                );
                if let Some(expected) = &reference {
                    assert_eq!(&recorder.operations, expected, "bone scale={scale}");
                } else {
                    assert!(!recorder.operations.is_empty());
                    reference = Some(recorder.operations);
                }
            }
        }
    }
}

#[test]
fn thousands_of_mesh_markers_use_two_layers_without_dropping_points() {
    let overlay = OverlaySnapshot {
        vertices: (0..5000)
            .map(|i| OverlayVertex {
                id: i,
                kind: OverlayVertexKind::Mesh,
                position: ViewportPoint {
                    x: (i % 100) as f32 * 3.,
                    y: (i / 100) as f32 * 3.,
                },
                selected: i % 2 == 0,
                hovered: false,
                editable: true,
            })
            .collect(),
        ..Default::default()
    };
    let mut grouped = MarkerRecorder::default();
    paint_markers(
        &overlay,
        point(px(0.), px(0.)),
        Palette::new(false),
        true,
        true,
        &mut grouped,
    );
    assert_eq!(grouped.layers, 2);
    assert_eq!(grouped.operations.len(), 5000);
    let mut unlayered = MarkerRecorder::default();
    paint_markers(
        &overlay,
        point(px(0.), px(0.)),
        Palette::new(false),
        true,
        false,
        &mut unlayered,
    );
    assert_eq!(grouped.operations, unlayered.operations);
    assert_eq!(unlayered.layers, 0);
}

#[test]
fn quad_layers_bound_gpui_ordering_work_and_retain_overlapping_quad_order() {
    #[derive(Default)]
    struct ScenePainter(gpui_kit::Scene);
    impl Painter for ScenePainter {
        fn paint_quad(&mut self, q: gpui_kit::PaintQuad) {
            self.0.insert_primitive(gpui_kit::Quad {
                order: 0,
                bounds: q.bounds.scale(1.),
                content_mask: gpui_kit::ContentMask {
                    bounds: Bounds::new(point(px(0.), px(0.)), size(px(400.), px(400.))),
                }
                .scale(1.),
                background: q.background,
                border_color: q.border_color,
                corner_radii: q.corner_radii.scale(1.),
                border_widths: q.border_widths.scale(1.),
                border_style: q.border_style,
            });
        }
        fn paint_path(&mut self, _: gpui_kit::Path<Pixels>, _: Hsla) {
            panic!("mesh-only scene contains a path");
        }
        fn quad_layer(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self)) {
            self.0.push_layer(bounds.scale(1.));
            paint(self);
            self.0.pop_layer();
        }
    }
    let overlay = OverlaySnapshot {
        vertices: (0..1000)
            .map(|i| OverlayVertex {
                id: i,
                kind: OverlayVertexKind::Mesh,
                position: ViewportPoint {
                    x: 10. + (i % 20) as f32 * 2.,
                    y: 10. + (i / 20) as f32 * 2.,
                },
                selected: i % 3 == 0,
                hovered: i % 7 == 0,
                editable: i % 5 != 0,
            })
            .collect(),
        ..Default::default()
    };
    let mut old = ScenePainter::default();
    let mut grouped = ScenePainter::default();
    for (painter, layer) in [(&mut old, false), (&mut grouped, true)] {
        paint_markers(
            &overlay,
            point(px(0.), px(0.)),
            Palette::new(false),
            true,
            layer,
            painter,
        );
        painter.0.finish();
    }
    let orders = |p: &ScenePainter| {
        p.0.quads
            .iter()
            .map(|q| q.order)
            .collect::<std::collections::HashSet<_>>()
    };
    assert_eq!(orders(&grouped).len(), 2);
    assert!(orders(&old).len() > 2);
    // GPUI already combines adjacent quads across orders into one GPU batch;
    // this optimization removes CPU ordering work, not one draw per marker.
    assert_eq!(grouped.0.batches().count(), old.0.batches().count());
    assert_eq!(grouped.0.quads.len(), old.0.quads.len());
    // Spatial sorting may exchange disjoint quads. Every overlapping pair
    // must retain painter order (including borders and hover rings).
    for i in 0..grouped.0.quads.len() {
        let a = &grouped.0.quads[i];
        for b in &grouped.0.quads[i + 1..] {
            if !a.bounds.intersect(&b.bounds).is_empty() {
                let position = |q: &gpui_kit::Quad| {
                    old.0
                        .quads
                        .iter()
                        .position(|x| {
                            x.bounds == q.bounds
                                && x.background == q.background
                                && x.border_color == q.border_color
                        })
                        .unwrap()
                };
                // Identical primitives may compare equal; their blending is
                // equivalent whichever identical instance is found first.
                assert!(
                    position(a) <= position(b),
                    "overlapping marker order changed"
                );
            }
        }
    }
}

#[test]
fn polygon_fill_preserves_concavities_and_even_odd_overlap() {
    let p = |x: f32, y: f32| point(px(100. + x), px(200. + y));
    for (points, expected_area) in [
        (
            vec![
                p(0., 0.),
                p(10., 0.),
                p(10., 4.),
                p(4., 4.),
                p(4., 10.),
                p(0., 10.),
            ],
            64.,
        ),
        (vec![p(0., 0.), p(10., 10.), p(0., 10.), p(10., 0.)], 50.),
        // Two identical loops cancel under even-odd filling, matching selection.
        (
            vec![
                p(0., 0.),
                p(10., 0.),
                p(10., 10.),
                p(0., 10.),
                p(0., 0.),
                p(10., 0.),
                p(10., 10.),
                p(0., 10.),
            ],
            0.,
        ),
    ] {
        let path = polygon_fill_path(points.into_iter()).unwrap();
        let area: f32 = path
            .vertices
            .chunks_exact(3)
            .map(|triangle| {
                let a = triangle[0].xy_position;
                let b = triangle[1].xy_position;
                let c = triangle[2].xy_position;
                ((b.x - a.x).as_f32() * (c.y - a.y).as_f32()
                    - (b.y - a.y).as_f32() * (c.x - a.x).as_f32())
                .abs()
                    * 0.5
            })
            .sum();
        assert!(
            (area - expected_area).abs() < 0.001,
            "area {area}, expected {expected_area}"
        );
    }
}

#[test]
fn glue_dashes_are_clipped_and_zero_length_pairs_have_no_line() {
    let pt = |x, y| ViewportPoint { x, y };
    assert!(dashed_segments(pt(5., 5.), pt(5., 5.), [100., 100.]).is_empty());
    assert!(dashed_segments(pt(-10., -20.), pt(110., -20.), [100., 100.]).is_empty());
    let dashes = dashed_segments(pt(-1e6, 50.), pt(1e6, 50.), [100., 100.]);
    assert!(!dashes.is_empty() && dashes.len() <= 20);
    for (a, b) in dashes {
        assert!(a.x >= -4.1 && b.x <= 104.1 && b.x > a.x);
    }
}
