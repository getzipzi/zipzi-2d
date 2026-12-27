#![cfg(target_os = "macos")]
use std::sync::Arc;
use zipzi_editor_core::{OverlaySnapshot, OverlayVertex, OverlayVertexKind as K, ViewportPoint};
use zipzi_editor_render::{MetalOverlayRenderer, OverlayViewport, canvas_overlay::*};
use zipzi_render_metal::metal::*;
fn p(x: f32, y: f32) -> ViewportPoint {
    ViewportPoint { x, y }
}
fn pixels(device: &DeviceRef, queue: &CommandQueueRef, image: &TextureRef) -> Vec<u8> {
    let row = (image.width() * 4).div_ceil(256) * 256;
    let buffer = device.new_buffer(row * image.height(), MTLResourceOptions::StorageModeShared);
    let command = queue.new_command_buffer();
    let blit = command.new_blit_command_encoder();
    blit.copy_from_texture_to_buffer(
        image,
        0,
        0,
        MTLOrigin { x: 0, y: 0, z: 0 },
        MTLSize {
            width: image.width(),
            height: image.height(),
            depth: 1,
        },
        &buffer,
        0,
        row,
        row * image.height(),
        MTLBlitOption::empty(),
    );
    blit.end_encoding();
    command.commit();
    command.wait_until_completed();
    assert_eq!(command.status(), MTLCommandBufferStatus::Completed);
    let data = unsafe {
        std::slice::from_raw_parts(
            buffer.contents().cast::<u8>(),
            (row * image.height()) as usize,
        )
    };
    data.chunks_exact(row as usize)
        .flat_map(|r| r[..image.width() as usize * 4].iter().copied())
        .collect()
}
#[path = "canvas_overlay/bones.rs"]
mod bones;
use bones::{expected, pixel};

fn bone_renderer()
-> anyhow::Result<impl FnMut(OverlayViewport, Arc<CanvasDrawList>) -> anyhow::Result<Vec<u8>>> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    Ok(move |viewport, list| {
        let image = renderer
            .draw_prepared(&queue, viewport, list)?
            .expect("bone overlay");
        Ok(pixels(&device, &queue, &image))
    })
}

#[test]
fn mesh_ownership_colors_are_visible_on_gpu() -> anyhow::Result<()> {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OverlayMeshStyle};
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices: (0..2)
                .map(|i| OverlayVertex {
                    id: i,
                    kind: K::Mesh,
                    position: p(20. + i as f32 * 40., 20.),
                    selected: true,
                    hovered: false,
                    editable: true,
                })
                .collect(),
            mesh_styles: (0..2)
                .map(|i| OverlayMeshStyle {
                    display_color: None,
                    object: ObjectRef::new(ObjectKind::Mesh, i.to_string()),
                    color_index: Some(i),
                    vertices: i..i + 1,
                    lines: 0..0,
                    automatic_lines: 0..0,
                    accent_lines: 0..0,
                    hover_lines: 0..0,
                })
                .collect(),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    for dark in [false, true] {
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [100.; 2],
            CanvasPalette::new(dark),
            CanvasOptions::default(),
        )?);
        for scale in [1., 2.] {
            let width = (100. * scale) as u32;
            let image = renderer
                .draw_prepared(
                    &queue,
                    OverlayViewport {
                        extent: [width; 2],
                        scale,
                        origin: [0.; 2],
                    },
                    list.clone(),
                )?
                .unwrap();
            let bytes = pixels(&device, &queue, &image);
            for i in 0..2 {
                let actual = pixel(
                    &bytes,
                    width,
                    ((20. + i as f32 * 40.) * scale) as u32,
                    (20. * scale) as u32,
                );
                let wanted = expected(mesh_edit_color(i));
                assert!(
                    actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 1),
                    "{actual:?} != {wanted:?}"
                );
            }
        }
    }
    Ok(())
}
#[test]
fn all_control_states_render_and_retained_surfaces_survive_updates() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let kinds = [K::Mesh, K::WarpGrid, K::Warp];
    let mut overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices: kinds
                .into_iter()
                .enumerate()
                .flat_map(|(row, kind)| {
                    (0..8).map(move |flags| OverlayVertex {
                        id: (row * 8 + flags) as u32,
                        kind,
                        position: p(12. + flags as f32 * 16., 12. + row as f32 * 16.),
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
            let viewport = OverlayViewport {
                extent: [(140. * scale) as u32, (92. * scale) as u32],
                scale,
                origin: [0.25, -0.375],
            };
            let image = renderer
                .draw_prepared(&queue, viewport, list.clone())?
                .unwrap();
            assert_eq!(renderer.canvas_stats().draw_calls, 1);
            assert!(std::ptr::eq(
                image.as_ref(),
                renderer
                    .draw_prepared(&queue, viewport, list.clone())?
                    .unwrap()
                    .as_ref()
            ));
            assert!(renderer.canvas_stats().cached);
            assert_eq!(renderer.canvas_stats().upload_bytes, 0);
            let before = pixels(&device, &queue, &image);
            for v in &overlay.vertices {
                let x = ((v.position.x + viewport.origin[0]) * scale
                    - (viewport.origin[0] * scale).floor())
                .floor() as u32;
                let y = ((v.position.y + viewport.origin[1]) * scale
                    - (viewport.origin[1] * scale).floor())
                .floor() as u32;
                let c = if !v.editable {
                    palette.restricted
                } else if v.kind == K::WarpGrid {
                    if v.selected {
                        palette.hollow
                    } else {
                        let mut c = palette.mesh;
                        c[3] = if v.hovered { 1. } else { 0.6 };
                        c
                    }
                } else if !v.selected {
                    palette.hollow
                } else if v.kind == K::Mesh {
                    palette.mesh_selected
                } else {
                    palette.deformer
                };
                let actual = pixel(&before, viewport.extent[0], x, y);
                assert!(
                    actual
                        .iter()
                        .zip(expected(c))
                        .all(|(a, b)| a.abs_diff(b) <= 1),
                    "kind={:?} scale={scale} got={actual:?} expected={:?}",
                    v.kind,
                    expected(c)
                );
            }
            let mut changed = (*list).clone();
            changed.primitives[0].color = [0., 0., 1., 1.];
            let next = renderer
                .draw_prepared(&queue, viewport, Arc::new(changed))?
                .unwrap();
            assert!(!std::ptr::eq(image.as_ref(), next.as_ref()));
            assert_eq!(before, pixels(&device, &queue, &image));
            let other = device.new_command_queue();
            assert!(!std::ptr::eq(
                image.as_ref(),
                renderer
                    .draw_prepared(&other, viewport, list.clone())?
                    .unwrap()
                    .as_ref()
            ));
        }
    }
    overlay.vertices.clear();
    assert!(
        renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent: [16, 16],
                    scale: 1.,
                    origin: [0.; 2]
                },
                Arc::new(CanvasDrawList::default())
            )?
            .is_none()
    );
    Ok(())
}
#[test]
fn translucent_marker_border_composites_over_its_fill() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let palette = CanvasPalette::new(false);
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            vertices: vec![OverlayVertex {
                id: 1,
                kind: K::Warp,
                position: p(12., 12.),
                selected: false,
                hovered: false,
                editable: true,
            }],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [24.; 2],
        palette,
        CanvasOptions::default(),
    )?);
    let image = renderer
        .draw_prepared(
            &queue,
            OverlayViewport {
                extent: [48; 2],
                scale: 2.,
                origin: [0.; 2],
            },
            list,
        )?
        .unwrap();
    let bytes = pixels(&device, &queue, &image);
    // GPUI paints the 65%-opaque idle Warp border over the white marker fill.
    // Check a full-coverage border pixel, not the center or whole-image average.
    let border = palette.deformer.map(|v| v * 0.65 + 0.35);
    let actual = pixel(&bytes, 48, 18, 24);
    assert!(
        actual
            .iter()
            .zip(expected(border))
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "idle Warp border={actual:?}, expected={:?}",
        expected(border)
    );
    Ok(())
}

#[test]
fn bone_alpha_marker_order_and_even_odd_lasso_are_visible() -> anyhow::Result<()> {
    use zipzi_editor_core::OverlayBone;
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let snapshot = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            lines: vec![(p(10., 5.5), p(90., 5.5))],
            bones: vec![OverlayBone {
                display_color: None,
                origin: p(10., 20.),
                tip: p(90., 20.),
                icon: String::new(),
                icon_angle: 0.,
                icon_size: 1.,
                icon_order: 0,
                scale_y: 1.,
                color: Some(0x90909039),
                constrained: false,
                foreground: false,
                selected: false,
                hovered: false,
                zoom: 1.,
            }],
            vertices: vec![OverlayVertex {
                id: 1,
                kind: K::Warp,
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
    let palette = CanvasPalette::new(false);
    let list = Arc::new(CanvasDrawList::new(
        &snapshot,
        [100.; 2],
        palette,
        CanvasOptions::default(),
    )?);
    let image = renderer
        .draw_prepared(
            &queue,
            OverlayViewport {
                extent: [200, 200],
                scale: 2.,
                origin: [0.; 2],
            },
            list,
        )?
        .unwrap();
    let bytes = pixels(&device, &queue, &image);
    let line = pixel(&bytes, 200, 100, 11);
    assert!(
        line.iter()
            .zip([65_u8, 65, 65, 115])
            .all(|(a, b)| a.abs_diff(b) <= 1),
        "line color/coverage={line:?}"
    );
    assert_eq!(
        pixel(&bytes, 200, 60, 40),
        [255; 4],
        "control center covers translucent bone"
    );
    assert_eq!(
        pixel(&bytes, 200, 100, 40),
        [29, 29, 29, 51],
        "unselected shaft uses its configured alpha times the shaft opacity"
    );
    assert!(
        pixel(&bytes, 200, 100, 110)[3] > 0,
        "upper bow tie lobe is filled"
    );
    assert_eq!(
        pixel(&bytes, 200, 40, 140)[3],
        0,
        "outside even-odd bow tie remains transparent"
    );
    Ok(())
}

#[test]
fn weighted_selection_triangle_interpolates_vertex_alpha_on_gpu() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            selection_weights: Some(zipzi_editor_core::OverlaySelectionWeights {
                color: [1., 0., 0., 0.8],
                points: vec![],
                triangles: vec![([p(8., 8.), p(56., 8.), p(8., 56.)], [1., 0., 0.])],
            }),
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [64.; 2],
        CanvasPalette::new(false),
        CanvasOptions {
            lines: false,
            markers: false,
        },
    )?);
    let image = renderer
        .draw_prepared(
            &queue,
            OverlayViewport {
                extent: [64; 2],
                scale: 1.,
                origin: [0.; 2],
            },
            list,
        )?
        .unwrap();
    let bytes = pixels(&device, &queue, &image);
    for (x, y) in [(12, 12), (40, 12)] {
        let weight = 1. - ((x as f32 + 0.5 - 8.) + (y as f32 + 0.5 - 8.)) / 48.;
        let actual = pixel(&bytes, 64, x, y);
        let wanted = expected([1., 0., 0., 0.8 * weight]);
        assert!(
            actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 2),
            "({x},{y}): {actual:?} vs {wanted:?}"
        );
    }
    Ok(())
}

#[test]
fn bone_weight_triangle_interpolates_all_three_vertex_colors_on_gpu() -> anyhow::Result<()> {
    let overlay = OverlaySnapshot {
        geometry: zipzi_editor_core::OverlayGeometry {
            weight_triangles: vec![[
                (p(8., 8.), 0xff0000e0),
                (p(56., 8.), 0x00ff00e0),
                (p(8., 56.), 0x0000ffe0),
            ]],
            ..Default::default()
        }
        .into(),
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [64.; 2],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    assert_eq!(list.primitives.len(), 1);
    let alpha = 224. / 255.;
    assert_eq!(
        list.primitives[0].triangle_vertex_colors(),
        [
            [1., 0., 0., alpha],
            [0., 1., 0., alpha],
            [0., 0., 1., alpha]
        ]
    );
    let bytes = bone_renderer()?(
        OverlayViewport {
            extent: [64; 2],
            scale: 1.,
            origin: [0.; 2],
        },
        list,
    )?;
    for (x, y) in [(12, 12), (24, 24), (44, 12), (12, 44)] {
        let green = (x as f32 + 0.5 - 8.) / 48.;
        let blue = (y as f32 + 0.5 - 8.) / 48.;
        let wanted = expected([1. - green - blue, green, blue, alpha]);
        let actual = pixel(&bytes, 64, x, y);
        assert!(
            actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 2),
            "{actual:?} vs {wanted:?}"
        );
    }
    Ok(())
}

#[test]
fn glue_mesh_color_interpolates_red_green_without_changing_opacity_on_gpu() -> anyhow::Result<()> {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OverlayGlueWeightMesh};
    use zipzi_editor_render::canvas_overlay::glue_weight_color;
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    for opacity in [0.3, 0.8] {
        let overlay = OverlaySnapshot {
            geometry: zipzi_editor_core::OverlayGeometry {
                glue_weight_opacity: opacity,
                glue_weight_meshes: vec![OverlayGlueWeightMesh {
                    object: ObjectRef::new(ObjectKind::Mesh, "a"),
                    triangles: vec![([p(8., 8.), p(56., 8.), p(8., 56.)], [1., 0., 0.])],
                }],
                ..Default::default()
            }
            .into(),
            ..Default::default()
        };
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [64.; 2],
            CanvasPalette::new(false),
            CanvasOptions {
                lines: false,
                markers: false,
            },
        )?);
        let image = renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent: [64; 2],
                    scale: 1.,
                    origin: [0.; 2],
                },
                list,
            )?
            .unwrap();
        let bytes = pixels(&device, &queue, &image);
        for (x, y) in [(12, 12), (24, 24), (40, 12)] {
            let red = 1. - ((x as f32 + 0.5 - 8.) + (y as f32 + 0.5 - 8.)) / 48.;
            let actual = pixel(&bytes, 64, x, y);
            let wanted = expected(glue_weight_color(red, opacity));
            assert!(
                actual.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) <= 2),
                "({x},{y}): {actual:?} vs {wanted:?}"
            );
        }
        assert_eq!(pixel(&bytes, 64, 60, 60), [0; 4]);
    }
    Ok(())
}
