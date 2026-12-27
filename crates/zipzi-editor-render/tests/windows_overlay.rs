#![cfg(target_os = "windows")]
use anyhow::{Context, Result};
use gpui::{Bounds, ContentMask, PaintSurface, ScaledPixels, Scene, SurfaceSource, point, size};
use std::sync::Arc;
use windows::Win32::{
    Foundation::HMODULE,
    Graphics::{Direct3D::*, Direct3D11::*},
};
use zipzi_editor_core::{OverlaySnapshot, OverlayVertex, OverlayVertexKind, ViewportPoint};
use zipzi_editor_render::{
    OverlayViewport, WindowsOverlayRenderer,
    canvas_overlay::{CanvasDrawList, CanvasOptions, CanvasPalette},
};
fn device() -> Result<ID3D11Device> {
    let mut d = None;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut d),
            None,
            None,
        )?;
    }
    d.context("D3D11 hardware device")
}
fn bounds(w: u32, h: u32) -> Bounds<ScaledPixels> {
    Bounds::new(
        point(ScaledPixels(0.), ScaledPixels(0.)),
        size(ScaledPixels(w as f32), ScaledPixels(h as f32)),
    )
}
fn scene(image: Arc<gpui::DirectXSurface>) -> Scene {
    let b = bounds(image.extent[0], image.extent[1]);
    let mut s = Scene::default();
    s.insert_primitive(PaintSurface {
        order: 0,
        bounds: b,
        content_mask: ContentMask { bounds: b },
        source: SurfaceSource::DirectX(image),
        opacity: 1.,
    });
    s
}
fn prepared(
    viewport: OverlayViewport,
    overlay: &OverlaySnapshot,
    options: CanvasOptions,
) -> Result<Arc<CanvasDrawList>> {
    CanvasDrawList::new(
        overlay,
        viewport.extent.map(|n| n as f32 / viewport.scale.max(1.)),
        CanvasPalette::new(true),
        options,
    )
    .map(Arc::new)
}

#[test]
fn full_canvas_controls_share_metal_layout_and_keep_immutable_surfaces() -> Result<()> {
    use zipzi_editor_render::canvas_overlay::*;
    let device = device()?;
    let mut renderer = WindowsOverlayRenderer::new(device.clone())?;
    let mut gpui = gpui_windows::SurfaceTestRenderer::new(device)?;
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices: [
                OverlayVertexKind::Mesh,
                OverlayVertexKind::WarpGrid,
                OverlayVertexKind::Warp,
            ]
            .into_iter()
            .enumerate()
            .flat_map(|(row, kind)| {
                (0..8).map(move |flags| OverlayVertex {
                    id: (row * 8 + flags) as u32,
                    kind,
                    position: ViewportPoint {
                        x: 12. + flags as f32 * 16.,
                        y: 12. + row as f32 * 16.,
                    },
                    selected: flags & 1 != 0,
                    hovered: flags & 2 != 0,
                    editable: flags & 4 == 0,
                })
            })
            .collect(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    for dark in [false, true] {
        let palette = CanvasPalette::new(dark);
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [140., 92.],
            palette,
            CanvasOptions::default(),
        )?);
        for scale in [1., 1.5, 2.] {
            let extent = [(140. * scale) as u32, (92. * scale) as u32];
            let viewport = OverlayViewport {
                extent,
                scale,
                origin: [0.25, -0.375],
            };
            let image = renderer.draw_prepared(viewport, list.clone())?.unwrap();
            assert_eq!(renderer.canvas_stats().draw_calls, 1);
            assert!(Arc::ptr_eq(
                &image,
                &renderer.draw_prepared(viewport, list.clone())?.unwrap()
            ));
            assert!(renderer.canvas_stats().cached);
            assert_eq!(renderer.canvas_stats().upload_bytes, 0);
            let before = gpui.render(&scene(image.clone()), extent, [1.; 4])?;
            if scale == 2. {
                // A white canvas hides missing marker fill beneath translucent borders.
                let transparent = gpui.render(&scene(image.clone()), extent, [0.; 4])?;
                let v = &overlay.vertices[16]; // Idle, editable Warp.
                let x = ((v.position.x + viewport.origin[0] - 3.) * scale
                    - (viewport.origin[0] * scale).floor()
                    + 1.) as u32;
                let y = ((v.position.y + viewport.origin[1]) * scale
                    - (viewport.origin[1] * scale).floor()) as u32;
                let expected = palette
                    .deformer
                    .map(|v| ((v * 0.65 + 0.35) * 255.).round() as u8);
                let actual = transparent.get_pixel(x, y).0;
                assert!(
                    actual.iter().zip(expected).all(|(a, b)| a.abs_diff(b) <= 2),
                    "idle Warp border={actual:?}, expected={expected:?}"
                );
            }
            for v in &overlay.vertices {
                let center = [
                    (v.position.x + viewport.origin[0]) * scale
                        - (viewport.origin[0] * scale).floor(),
                    (v.position.y + viewport.origin[1]) * scale
                        - (viewport.origin[1] * scale).floor(),
                ];
                let mut c = if !v.editable {
                    palette.restricted
                } else if v.kind == OverlayVertexKind::WarpGrid {
                    if v.selected {
                        palette.hollow
                    } else {
                        let mut c = palette.mesh;
                        c[3] = if v.hovered { 1. } else { 0.6 };
                        c
                    }
                } else if !v.selected {
                    palette.hollow
                } else if v.kind == OverlayVertexKind::Mesh {
                    palette.mesh_selected
                } else {
                    palette.deformer
                };
                c = [
                    c[0] * c[3] + 1. - c[3],
                    c[1] * c[3] + 1. - c[3],
                    c[2] * c[3] + 1. - c[3],
                    1.,
                ];
                let actual = before
                    .get_pixel(center[0].floor() as u32, center[1].floor() as u32)
                    .0;
                assert!(
                    actual
                        .iter()
                        .zip(c)
                        .all(|(a, b)| i32::from(*a).abs_diff((b * 255.).round() as i32) <= 2),
                    "kind={:?} scale={scale} actual={actual:?} expected={c:?}",
                    v.kind
                );
            }
            let mut changed = (*list).clone();
            changed.primitives[0].color = [0., 0., 1., 1.];
            let other = renderer
                .draw_prepared(viewport, Arc::new(changed))?
                .unwrap();
            assert!(!Arc::ptr_eq(&image, &other));
            assert_eq!(before, gpui.render(&scene(image), extent, [1.; 4])?);
        }
    }
    Ok(())
}

#[test]
fn full_canvas_lines_bones_and_even_odd_feedback_use_shared_painter_order() -> Result<()> {
    use zipzi_editor_core::OverlayBone;
    use zipzi_editor_render::canvas_overlay::*;
    let device = device()?;
    let mut renderer = WindowsOverlayRenderer::new(device.clone())?;
    let mut gpui = gpui_windows::SurfaceTestRenderer::new(device)?;
    let p = |x, y| ViewportPoint { x, y };
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(p(10., 5.5), p(90., 5.5))],
            bones: vec![
                OverlayBone {
                    display_color: None,
                    origin: p(10., 20.),
                    tip: p(90., 20.),
                    icon: String::new(),
                    icon_angle: 0.,
                    icon_size: 1.,
                    scale_y: 1.,
                    icon_order: 0,
                    constrained: false,
                    zoom: 1.,
                    foreground: false,
                    color: Some(0x90909039),
                    selected: false,
                    hovered: false,
                },
                OverlayBone {
                    display_color: None,
                    origin: p(10., 39.5),
                    tip: p(90., 39.5),
                    icon_angle: 0.,
                    icon_size: 1.,
                    scale_y: 1.,
                    icon_order: 0,
                    constrained: false,
                    zoom: 1.,
                    foreground: false,
                    icon: String::new(),
                    color: Some(0xffdd42ff),
                    selected: false,
                    hovered: false,
                },
            ],
            vertices: vec![OverlayVertex {
                id: 1,
                kind: OverlayVertexKind::Warp,
                position: p(30., 20.),
                selected: false,
                hovered: false,
                editable: true,
            }],
            lasso: vec![p(10., 50.), p(90., 90.), p(10., 90.), p(90., 50.)],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [100.; 2],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    let image = renderer
        .draw_prepared(
            OverlayViewport {
                extent: [100, 100],
                scale: 1.,
                origin: [0.; 2],
            },
            list,
        )?
        .unwrap();
    assert_eq!(renderer.canvas_stats().draw_calls, 1);
    let pixels = gpui.render(&scene(image), [100, 100], [1.; 4])?;
    let [r, g, b, _] = pixels.get_pixel(30, 39).0;
    assert!(r > 245 && g > 205 && b < 120, "skeletal shaft: {r},{g},{b}");
    assert_eq!(
        pixels.get_pixel(30, 20).0,
        [255; 4],
        "control covers translucent bone"
    );
    assert!(
        pixels.get_pixel(50, 20).0[..3]
            .iter()
            .all(|v| v.abs_diff(233) <= 1)
    );
    assert!(
        pixels.get_pixel(50, 5).0[..3]
            .iter()
            .all(|v| v.abs_diff(205) <= 1)
    );
    assert!(
        pixels.get_pixel(50, 55).0[0] < 255,
        "upper bow tie lobe is filled"
    );
    assert_eq!(
        pixels.get_pixel(20, 70).0,
        [255; 4],
        "outside bow tie remains clear"
    );
    Ok(())
}
#[test]
fn mesh_markers_match_fixed_colors_and_bounds_at_fractional_dpi() -> Result<()> {
    let device = device()?;
    let mut renderer = WindowsOverlayRenderer::new(device.clone())?;
    let mut gpui = gpui_windows::SurfaceTestRenderer::new(device)?;
    let vertices: Vec<_> = (0..8)
        .map(|flags| OverlayVertex {
            id: flags,
            position: ViewportPoint {
                x: 10. + (flags % 4) as f32 * 16.,
                y: 10. + (flags / 4) as f32 * 18.,
            },
            selected: flags & 1 != 0,
            hovered: flags & 2 != 0,
            editable: flags & 4 == 0,
            kind: OverlayVertexKind::Mesh,
        })
        .collect();
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices,
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    for scale in [1., 1.5, 2.] {
        let extent = [(76. * scale) as u32, (42. * scale) as u32];
        let viewport = OverlayViewport {
            extent,
            scale,
            origin: [-0.25, 0.375],
        };
        let prepared = prepared(
            viewport,
            &overlay,
            CanvasOptions {
                lines: false,
                markers: true,
            },
        )?;
        let image = renderer.draw_prepared(viewport, prepared.clone())?.unwrap();
        assert!(Arc::ptr_eq(
            &image,
            &renderer.draw_prepared(viewport, prepared)?.unwrap()
        ));
        let pixels = gpui.render(&scene(image), extent, [1.; 4])?;
        for v in &overlay.vertices {
            let [x, y] = [v.position.x, v.position.y]
                .into_iter()
                .zip(viewport.origin)
                .map(|(value, origin)| ((value + origin) * scale - (origin * scale).floor()) as u32)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap();
            let expected = if !v.editable {
                [176, 176, 176, 255]
            } else if v.selected {
                [255, 0, 0, 255]
            } else {
                [255; 4]
            };
            assert_eq!(
                pixels.get_pixel(x, y).0,
                expected,
                "marker {} at {scale} DPI",
                v.id
            );
            assert_eq!(pixels.get_pixel(x + (5. * scale) as u32, y).0, [255; 4]);
        }
    }
    Ok(())
}
#[test]
fn edge_marker_layers_remain_immutable_and_compose_with_gpui() -> Result<()> {
    let device = device()?;
    let mut r = WindowsOverlayRenderer::new(device.clone())?;
    let mut gpui = gpui_windows::SurfaceTestRenderer::new(device)?;
    let viewport = OverlayViewport {
        extent: [40, 40],
        scale: 1.,
        origin: [0.; 2],
    };
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(
                ViewportPoint { x: 2., y: 16. },
                ViewportPoint { x: 36., y: 16. },
            )],
            vertices: vec![OverlayVertex {
                id: 0,
                position: ViewportPoint { x: 16., y: 16. },
                selected: true,
                hovered: false,
                editable: true,
                kind: OverlayVertexKind::Mesh,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let edge = r
        .draw_prepared(
            viewport,
            prepared(
                viewport,
                &overlay,
                CanvasOptions {
                    lines: true,
                    markers: false,
                },
            )?,
        )?
        .unwrap();
    let marker = r
        .draw_prepared(
            viewport,
            prepared(
                viewport,
                &overlay,
                CanvasOptions {
                    lines: false,
                    markers: true,
                },
            )?,
        )?
        .unwrap();
    let mut composed = scene(edge.clone());
    composed.insert_primitive(gpui::Quad {
        bounds: Bounds::new(
            point(ScaledPixels(0.), ScaledPixels(15.)),
            size(ScaledPixels(40.), ScaledPixels(2.)),
        ),
        content_mask: ContentMask {
            bounds: bounds(40, 40),
        },
        background: gpui::rgba(0x0000ffff).into(),
        ..Default::default()
    });
    composed.insert_primitive(PaintSurface {
        order: 0,
        bounds: bounds(40, 40),
        content_mask: ContentMask {
            bounds: bounds(40, 40),
        },
        source: SurfaceSource::DirectX(marker),
        opacity: 1.,
    });
    let before = gpui.render(&composed, [40, 40], [1.; 4])?;
    assert_eq!(before.get_pixel(16, 16).0, [255, 0, 0, 255]);
    assert_eq!(before.get_pixel(8, 16).0, [0, 0, 255, 255]);
    let edge_pixels = gpui.render(&scene(edge.clone()), [40, 40], [1.; 4])?;
    assert!(edge_pixels.get_pixel(8, 15).0[1] < 250);
    assert_eq!(edge_pixels.get_pixel(8, 8).0, [255; 4]);
    let mut moved = overlay.clone();
    moved.vertices[0].position.x = 30.;
    moved.lines[0].0.y = 8.;
    r.draw_prepared(
        viewport,
        prepared(viewport, &moved, CanvasOptions::default())?,
    )?;
    assert_eq!(
        gpui.render(&composed, [40, 40], [1.; 4])?.as_raw(),
        before.as_raw()
    );
    drop(r);
    assert_eq!(
        gpui.render(&composed, [40, 40], [1.; 4])?.as_raw(),
        before.as_raw()
    );
    Ok(())
}

#[test]
fn invalid_geometry_and_viewports_do_not_publish_surfaces() -> Result<()> {
    let mut renderer = WindowsOverlayRenderer::new(device()?)?;
    let viewport = OverlayViewport {
        extent: [40, 40],
        scale: 1.,
        origin: [0.; 2],
    };
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(
                ViewportPoint { x: f32::NAN, y: 1. },
                ViewportPoint { x: 1., y: 1. },
            )],
            vertices: vec![OverlayVertex {
                id: 0,
                position: ViewportPoint {
                    x: f32::NAN,
                    y: 12.,
                },
                selected: true,
                hovered: true,
                editable: true,
                kind: OverlayVertexKind::Warp,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = prepared(viewport, &overlay, CanvasOptions::default())?;
    assert!(renderer.draw_prepared(viewport, list.clone())?.is_none());
    assert!(
        renderer
            .draw_prepared(
                OverlayViewport {
                    scale: 0.,
                    ..viewport
                },
                list
            )
            .is_err()
    );
    Ok(())
}

#[path = "canvas_overlay/bones.rs"]
mod bones;

fn bone_renderer() -> Result<impl FnMut(OverlayViewport, Arc<CanvasDrawList>) -> Result<Vec<u8>>> {
    let device = device()?;
    let mut renderer = WindowsOverlayRenderer::new(device.clone())?;
    let mut gpui = gpui_windows::SurfaceTestRenderer::new(device)?;
    Ok(move |viewport, list| {
        let image = renderer
            .draw_prepared(viewport, list)?
            .context("bone overlay")?;
        // GPUI reads RGBA; the shared assertions use the Metal texture's BGRA byte order.
        let mut bgra = gpui
            .render(&scene(image), viewport.extent, [0.; 4])?
            .into_raw();
        for pixel in bgra.chunks_exact_mut(4) {
            pixel.swap(0, 2);
        }
        Ok(bgra)
    })
}
