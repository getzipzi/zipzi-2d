use super::*;
use zipzi_editor_core::{OverlaySnapshot, OverlayVertex, OverlayVertexKind};
use zipzi_editor_render::canvas_overlay::{CanvasDrawList, CanvasOptions};

#[derive(Default)]
struct Recorder {
    quads: Vec<gpui_kit::PaintQuad>,
    paths: Vec<gpui_kit::Path>,
    layer: Option<Bounds<Pixels>>,
    layers: usize,
}

impl Painter for Recorder {
    fn paint_quad(&mut self, q: gpui_kit::PaintQuad) {
        if let Some(bounds) = self.layer {
            assert_eq!(bounds.intersect(&q.bounds), q.bounds);
        }
        self.quads.push(q);
    }

    fn paint_path(&mut self, path: gpui_kit::Path, _: Hsla) {
        assert!(self.layer.is_none());
        self.paths.push(path);
    }

    fn quad_layer(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self)) {
        assert!(self.layer.replace(bounds).is_none());
        self.layers += 1;
        paint(self);
        self.layer = None;
    }
}

fn record(overlay: &OverlaySnapshot) -> Recorder {
    let list = CanvasDrawList::new(
        overlay,
        [400.; 2],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )
    .unwrap();
    let mut recorder = Recorder::default();
    paint_prepared(&list, point(px(0.), px(0.)), &mut recorder);
    recorder
}

#[test]
fn bone_shaft_fallback_caps_only_exposed_tips() {
    use zipzi_editor_render::canvas_overlay::BONE_OUTLINE_WIDTH;

    for (trim, cap) in [(0., BONE_OUTLINE_WIDTH), (5., 0.)] {
        let mut list = CanvasDrawList::default();
        list.primitives.push(CanvasPrimitive {
            geometry: [10., 20., 90., 20.],
            parameters: [K::BoneShaft.to_tag(), 4., 0., 4.],
            color: [1.; 4],
            border: [trim, 3., 0.2, 0.],
        });
        let mut recorder = Recorder::default();
        paint_prepared(&list, point(px(0.), px(0.)), &mut recorder);
        let [outline, fill] = recorder.paths.as_slice() else {
            panic!("Expected outline and fill paths");
        };
        let right = |p: &gpui_kit::Path| {
            px(p.contour_segments()
                .flatten()
                .map(|p| p.x)
                .fold(f32::NEG_INFINITY, f32::max))
        };
        assert_eq!(right(fill), px(90. - trim));
        assert_eq!(right(outline) - right(fill), px(cap));
    }
}

#[test]
fn editing_states_keep_control_marker_sizes_at_screen_scale() {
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
                    let recorder = record(&OverlaySnapshot {
                        geometry: zipzi_editor_core::OverlayGeometry {
                            vertices: vec![OverlayVertex {
                                id: 0,
                                position: ViewportPoint { x: 20., y: 20. },
                                selected,
                                hovered,
                                editable,
                                kind,
                            }],
                            ..Default::default()
                        }
                        .into(),
                        ..Default::default()
                    });
                    let [quad] = recorder.quads.as_slice() else {
                        panic!("Expected one control marker");
                    };
                    let size_at_screen = if kind == OverlayVertexKind::WarpGrid {
                        5.
                    } else {
                        6.
                    };
                    assert_eq!(
                        quad.bounds.size,
                        size(px(size_at_screen), px(size_at_screen))
                    );
                }
            }
        }
    }
}

#[test]
fn thousands_of_markers_share_a_layer_and_keep_emphasized_controls_last() {
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices: (0..5000)
                .map(|i| OverlayVertex {
                    id: i,
                    kind: OverlayVertexKind::Mesh,
                    position: ViewportPoint {
                        x: 10. + (i % 100) as f32 * 3.,
                        y: 10. + (i / 100) as f32 * 3.,
                    },
                    selected: i % 2 == 0,
                    hovered: false,
                    editable: true,
                })
                .collect(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let recorder = record(&overlay);
    assert_eq!(recorder.layers, 1);
    assert_eq!(recorder.quads.len(), 5000);
    assert_eq!(recorder.quads[0].bounds.origin.x, px(10.));
    assert_eq!(recorder.quads[2500].bounds.origin.x, px(7.));
}

#[test]
fn translucent_triangles_batch_each_polygon_and_keep_overlapping_groups_in_order() {
    for kind in [K::Triangle, K::IconOutline] {
        let mut list = CanvasDrawList::default();
        for (x, group) in [(12., 1.), (24., 1.), (18., 2.)] {
            list.primitives.push(CanvasPrimitive {
                geometry: [10., 10., 30., 10.],
                parameters: [kind.to_tag(), x, 22., group],
                color: [0.5; 4],
                border: [0.; 4],
            });
        }
        let mut recorder = Recorder::default();
        paint_prepared(&list, point(px(0.), px(0.)), &mut recorder);
        assert_eq!(
            recorder
                .paths
                .iter()
                .map(|p| p.contour_segments().len())
                .collect::<Vec<_>>(),
            [6, 3]
        );
        assert!(
            recorder.paths[0]
                .contour_segments()
                .flatten()
                .any(|p| p.x == 24. && p.y == 22.)
        );
        assert!(
            recorder.paths[1]
                .contour_segments()
                .flatten()
                .any(|p| p.x == 18. && p.y == 22.)
        );
    }
}
