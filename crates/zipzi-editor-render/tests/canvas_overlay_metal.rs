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
fn pixel(bytes: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
    bytes[((y * width + x) * 4) as usize..][..4]
        .try_into()
        .unwrap()
}
fn expected(c: Color) -> [u8; 4] {
    [
        (c[2] * c[3] * 255.).round() as u8,
        (c[1] * c[3] * 255.).round() as u8,
        (c[0] * c[3] * 255.).round() as u8,
        (c[3] * 255.).round() as u8,
    ]
}

#[test]
fn mesh_ownership_colors_are_visible_on_gpu() -> anyhow::Result<()> {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OverlayMeshStyle};
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let overlay = OverlaySnapshot {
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
                object: ObjectRef::new(ObjectKind::Mesh, i.to_string()),
                color_index: i,
                vertices: i..i + 1,
                lines: 0..0,
                automatic_lines: 0..0,
                accent_lines: 0..0,
                hover_lines: 0..0,
            })
            .collect(),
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
    let kinds = [
        K::Mesh,
        K::WarpGrid,
        K::Warp,
        K::RotationCenter,
        K::RotationTip,
    ];
    let mut overlay = OverlaySnapshot {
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
        vertices: vec![OverlayVertex {
            id: 1,
            kind: K::Warp,
            position: p(12., 12.),
            selected: false,
            hovered: false,
            editable: true,
        }],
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
    use zipzi_editor_core::OverlayRotationBone;
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let snapshot = OverlaySnapshot {
        lines: vec![(p(10., 5.5), p(90., 5.5))],
        rotation_bones: vec![OverlayRotationBone {
            points: [p(10., 20.), p(30., 10.), p(90., 20.), p(30., 30.)],
            selected: false,
            hovered: false,
            scale: 1.,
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
        "unselected bone retains twenty percent alpha"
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
        selection_weights: Some(zipzi_editor_core::OverlaySelectionWeights {
            color: [1., 0., 0., 0.8],
            points: vec![],
            triangles: vec![([p(8., 8.), p(56., 8.), p(8., 56.)], [1., 0., 0.])],
        }),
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
fn glue_mesh_color_interpolates_red_green_without_changing_opacity_on_gpu() -> anyhow::Result<()> {
    use zipzi_editor_core::{ObjectKind, ObjectRef, OverlayGlueWeightMesh};
    use zipzi_editor_render::canvas_overlay::glue_weight_color;
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    for opacity in [0.3, 0.8] {
        let overlay = OverlaySnapshot {
            glue_weight_opacity: opacity,
            glue_weight_meshes: vec![OverlayGlueWeightMesh {
                object: ObjectRef::new(ObjectKind::Mesh, "a"),
                triangles: vec![([p(8., 8.), p(56., 8.), p(8., 56.)], [1., 0., 0.])],
            }],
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

#[test]
fn skeletal_shaft_retains_fill_and_outline_at_a_subpixel_tip() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let snapshot = OverlaySnapshot {
        bones: vec![zipzi_editor_core::OverlayBone {
            origin: p(10., 20.5),
            tip: p(90., 20.5),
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
        }],
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &snapshot,
        [100., 42.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    for scale in [1u32, 2] {
        let extent = [100 * scale, 42 * scale];
        let image = renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent,
                    scale: scale as f32,
                    origin: [0.; 2],
                },
                list.clone(),
            )?
            .unwrap();
        let bytes = pixels(&device, &queue, &image);
        let sample = |x| pixel(&bytes, extent[0], x * scale, (20.5 * scale as f32) as u32);
        let body = sample(30);
        assert_eq!(body[..2], [59, 199]);
        assert!((229..=230).contains(&body[2]));
        assert!((body[2]..=235).contains(&body[3]));
        // Red measures fill coverage. Both sides have the same outline.
        let mut max_outline = 0;
        for y in (14 * scale)..(29 * scale) {
            let [b, g, r, a] = pixel(&bytes, extent[0], 22 * scale, y);
            let mirror = 41 * scale - 1 - y;
            let other = pixel(&bytes, extent[0], 22 * scale, mirror);
            assert!(a.abs_diff(other[3]) <= 1);
            max_outline = max_outline.max(a - r);
            for (channel, authored) in [(b, 0x42_u16), (g, 0xdd)] {
                let expected = (authored * u16::from(r) + 127) / 255;
                assert!(u16::from(channel).abs_diff(expected) <= 2);
            }
        }
        assert!(max_outline > 10, "missing shaft outline at {scale}x");
        let tip = sample(88);
        assert!(
            tip[2] > 0 && tip[2] < 180,
            "tip fill coverage at {scale}x: {tip:?}"
        );
        assert!(
            tip[3].saturating_sub(tip[2]) > 12,
            "missing tip outline at {scale}x: {tip:?}"
        );
        let cap = sample(90);
        assert_eq!(cap[..3], [0; 3]);
        assert!(cap[3] > 10, "missing tip cap at {scale}x: {cap:?}");
        assert_eq!(sample(91), [0; 4]);
    }
    Ok(())
}

#[test]
fn shaft_reaches_its_own_pivot_when_another_pivot_overlaps_the_origin() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let selected = zipzi_editor_core::OverlayBone {
        origin: p(40.5, 68.5),
        tip: p(150.5, 93.5),
        icon_angle: 0.,
        icon_size: 1.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 10.45,
        foreground: false,
        icon: String::new(),
        color: Some(0xff3f00ff),
        selected: true,
        hovered: false,
    };
    let neighbor = zipzi_editor_core::OverlayBone {
        origin: p(48.5, 46.5),
        tip: p(10.5, -2400.5),
        selected: false,
        ..selected.clone()
    };
    let snapshot = OverlaySnapshot {
        bones: vec![neighbor, selected],
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &snapshot,
        [160., 110.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [160 * scale, 110 * scale];
        let texture = renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent,
                    scale: scale as f32,
                    origin: [0.; 2],
                },
                list.clone(),
            )?
            .unwrap();
        let bytes = pixels(&device, &queue, &texture);
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        assert_eq!(sample(62, 73), [255, 237, 0, 255]);
        assert!(sample(40, 68)[0] < 100, "shaft inside its own pivot");
    }
    Ok(())
}

#[test]
fn translucent_joints_exclude_both_shaft_ends_and_glyph_notches_point_right() -> anyhow::Result<()>
{
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let parent = zipzi_editor_core::OverlayBone {
        origin: p(15., 25.),
        tip: p(74., 25.),
        zoom: 3.,
        icon_size: 2.,
        foreground: false,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        icon_angle: 0.,
        icon: String::new(),
        color: Some(0xff404080),
        selected: false,
        hovered: false,
    };
    // Child is slightly offset from the tip, as in an authored FK chain.
    let child = zipzi_editor_core::OverlayBone {
        origin: p(75., 26.),
        tip: p(75., 50.),
        color: Some(0x40ff4080),
        ..parent.clone()
    };
    let glyph = |x, name: &str| zipzi_editor_core::OverlayBone {
        origin: p(x, 74.),
        tip: p(x, 74.),
        icon: name.into(),
        color: Some(0xffffffff),
        ..parent.clone()
    };
    let overlay = OverlaySnapshot {
        bones: vec![glyph(40., "circle"), glyph(110., "square"), parent, child],
        ..Default::default()
    };
    let list = CanvasDrawList::new(
        &overlay,
        [150., 110.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?;
    let mut joints_only = list.clone();
    joints_only
        .primitives
        .retain(|p| p.kind() != PrimitiveKind::BoneShaft);
    let render = |renderer: &mut MetalOverlayRenderer, list| -> anyhow::Result<Vec<u8>> {
        let image = renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent: [150, 110],
                    origin: [0.; 2],
                    scale: 1.,
                },
                Arc::new(list),
            )?
            .unwrap();
        Ok(pixels(&device, &queue, &image))
    };
    let full = render(&mut renderer, list)?;
    let joints = render(&mut renderer, joints_only)?;
    for (x, y) in [(16, 25), (20, 25), (69, 25), (73, 25), (75, 29)] {
        assert_eq!(
            pixel(&full, 150, x, y),
            pixel(&joints, 150, x, y),
            "shaft visible at ({x},{y})"
        );
    }
    assert_ne!(pixel(&full, 150, 43, 25), pixel(&joints, 150, 43, 25));
    let dial = |x, y| pixel(&full, 150, x, y)[2];
    let face = dial(40, 59);
    assert!(face.abs_diff(expected([1., 1., 1., 0.36])[2]) <= 1);
    for x in [40, 110] {
        assert_eq!(dial(x, 59), face);
        assert!(face < dial(x + 15, 75));
        // Both corners of the flat inner end, and the wider base at the rim.
        for y in [72, 75] {
            assert_eq!(dial(x - 6, y), face);
            assert!(dial(x + 4, y) > face);
        }
        for y in [70, 77] {
            assert_eq!(dial(x + 4, y), face);
            assert!(dial(x + 20, y) > face);
        }
    }
    Ok(())
}

#[test]
fn circle_bone_rim_stays_round_at_maximum_zoom() -> anyhow::Result<()> {
    use zipzi_editor_core::{MAX_ZOOM, OverlayBone, canvas_style::BoneScreenSize};

    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let center = 320.5;
    let icon_size = 2.;
    let scale = BoneScreenSize::new(icon_size, MAX_ZOOM, 0.).glyph_scale;
    let extent = [640, 640];
    let overlay = OverlaySnapshot {
        bones: vec![OverlayBone {
            origin: p(center, center),
            tip: p(center, center),
            zoom: MAX_ZOOM,
            icon_size,
            icon_angle: 0.37,
            icon: "circle".into(),
            color: Some(0xffffffff),
            foreground: false,
            scale_y: 1.,
            icon_order: 0,
            constrained: false,
            selected: false,
            hovered: false,
        }],
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        extent.map(|n| n as f32),
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    let image = renderer
        .draw_prepared(
            &queue,
            OverlayViewport {
                extent,
                scale: 1.,
                origin: [0.; 2],
            },
            list,
        )?
        .unwrap();
    let bytes = pixels(&device, &queue, &image);
    let outer_radius = 7. * scale;
    let inner_radius = 5.7 * scale;
    for degrees in 0..360 {
        let (sin, cos) = (degrees as f32).to_radians().sin_cos();
        let red = |radius: f32| {
            let x = (center + cos * radius) as u32;
            let y = (center + sin * radius) as u32;
            pixel(&bytes, extent[0], x, y)[2]
        };
        assert_eq!(red(outer_radius - 1.5), 204, "outer rim at {degrees}°");
        assert_eq!(red(outer_radius + 1.5), 0, "outside rim at {degrees}°");
        if (90..=270).contains(&degrees) {
            assert_eq!(red(inner_radius + 1.5), 204, "inner rim at {degrees}°");
            assert_eq!(red(inner_radius - 1.5), 92, "face at {degrees}°");
        }
    }
    Ok(())
}

#[test]
fn outlined_constrained_shaft_leaves_the_center_open() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let shaft = zipzi_editor_core::OverlayBone {
        origin: p(12., 24.5),
        tip: p(132., 24.5),
        icon_angle: 0.,
        icon_size: 1.,
        scale_y: 1.,
        icon_order: 0,
        zoom: 6.,
        constrained: true,
        foreground: false,
        icon: String::new(),
        color: Some(0xff4040ff),
        selected: false,
        hovered: false,
    };
    let solid = zipzi_editor_core::OverlayBone {
        origin: p(12., 70.5),
        tip: p(132., 70.5),
        constrained: false,
        ..shaft.clone()
    };
    let overlay = OverlaySnapshot {
        bones: vec![shaft, solid],
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [144., 92.],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [144 * scale, 92 * scale];
        let image = renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent,
                    scale: scale as f32,
                    origin: [0.; 2],
                },
                list.clone(),
            )?
            .unwrap();
        let bytes = pixels(&device, &queue, &image);
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        assert_eq!(sample(41, 24), [0; 4]);
        // Colored rails, solid rear half, and the regular shaft at the same station.
        for (x, y) in [(41, 17), (41, 31), (81, 24), (113, 24), (41, 70)] {
            assert!(sample(x, y)[2] > 150, "missing shaft at {x},{y} ({scale}x)");
        }
        // Part of the flared collar lies beside the pivot, before its axial tangent.
        assert!(sample(21, 65)[2] > 50);
        // The fuller regular flank still narrows toward the authored tip.
        assert!(sample(85, 74)[2] > 15);
        assert_eq!(sample(85, 77)[2], 0);
        // At the edge of the nose, the constrained shaft still has more coverage.
        assert!(sample(130, 25)[2] > sample(130, 71)[2]);
        assert_eq!(sample(134, 24), [0; 4]);
    }
    Ok(())
}

#[test]
fn translucent_bone_centers_match_and_cross_ticks_are_uniform() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let center = p(40.5, 40.5);
    let cross = zipzi_editor_core::OverlayBone {
        origin: center,
        tip: center,
        icon: String::new(),
        icon_angle: std::f32::consts::FRAC_PI_2,
        icon_size: 1.5,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 4.,
        foreground: false,
        color: Some(0xffff0080),
        selected: false,
        hovered: false,
    };
    let shaft = zipzi_editor_core::OverlayBone {
        origin: p(20.5, 20.5),
        tip: p(25.5, 80.5),
        ..cross.clone()
    };
    let snapshot = OverlaySnapshot {
        bones: vec![shaft, cross],
        ..Default::default()
    };
    let faces = CanvasDrawList::new(
        &snapshot,
        [100.; 2],
        CanvasPalette::new(false),
        CanvasOptions::default(),
    )?;
    let list = Arc::new(faces);
    for scale in [1, 2] {
        let viewport = OverlayViewport {
            extent: [100 * scale; 2],
            scale: scale as f32,
            origin: [0.; 2],
        };
        let tex = renderer
            .draw_prepared(&queue, viewport, list.clone())?
            .unwrap();
        let bytes = pixels(&device, &queue, &tex);
        let sample = |x, y| pixel(&bytes, 100 * scale, x * scale, y * scale);
        let core = sample(40, 40);
        let pivot_edge = sample(47, 40);
        assert_eq!(core[..3], [15, 31, 31]);
        assert_eq!(sample(20, 20), core);
        assert_eq!(pivot_edge[..3], [0, 102, 102]);
        assert_eq!(pivot_edge[3], core[3]);
        let middle = sample(40, 70);
        assert_eq!(middle[..3], pivot_edge[..3]);
        for y in [59, 61, 79, 82] {
            assert_eq!(sample(40, y), middle);
        }
    }
    Ok(())
}

#[test]
fn cross_outlines_follow_thin_strokes_symmetrically() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let center = p(40., 40.);
    for icon in ["", "cross"] {
        for icon_angle in [0., std::f32::consts::FRAC_PI_2] {
            let snapshot = OverlaySnapshot {
                bones: vec![zipzi_editor_core::OverlayBone {
                    origin: center,
                    tip: center,
                    zoom: 3.,
                    icon_size: 1.,
                    icon_angle,
                    icon: icon.into(),
                    color: Some(0xffffffff),
                    foreground: false,
                    scale_y: 1.,
                    icon_order: 0,
                    constrained: false,
                    selected: false,
                    hovered: false,
                }],
                ..Default::default()
            };
            let list = Arc::new(CanvasDrawList::new(
                &snapshot,
                [80.; 2],
                CanvasPalette::new(false),
                CanvasOptions::default(),
            )?);
            for scale in [1, 2] {
                let width = 80 * scale;
                let texture = renderer
                    .draw_prepared(
                        &queue,
                        OverlayViewport {
                            extent: [width; 2],
                            scale: scale as f32,
                            origin: [0.; 2],
                        },
                        list.clone(),
                    )?
                    .unwrap();
                let bytes = pixels(&device, &queue, &texture);
                let sample = |y| {
                    let [_, _, r, a] = pixel(&bytes, width, 51 * scale, y);
                    a - r
                };
                let y = 40 * scale;
                let mut peak = 0;
                for d in 0..(5 * scale) {
                    let above = sample(y - d - 1);
                    let below = sample(y + d);
                    assert!(
                        above.abs_diff(below) <= 2,
                        "{icon:?} at {icon_angle}: {above}, {below}"
                    );
                    peak = peak.max(above);
                }
                assert!(
                    peak > 12,
                    "missing outline for {icon:?} at angle {icon_angle} and {scale}x: peak {peak}"
                );
                assert_eq!(sample(y + 6 * scale), 0);
            }
        }
    }
    Ok(())
}

#[test]
fn transformed_ik_icon_covers_later_bones_and_mesh_markers_on_gpu() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let center = p(30., 30.);
    let ik = zipzi_editor_core::OverlayBone {
        origin: center,
        tip: center,
        icon: "arrowRight".into(),
        icon_angle: -std::f32::consts::FRAC_PI_2,
        icon_size: 2.,
        scale_y: 1.,
        icon_order: 0,
        constrained: false,
        zoom: 1.,
        foreground: true,
        color: Some(0xff0000ff),
        selected: false,
        hovered: false,
    };
    let other = zipzi_editor_core::OverlayBone {
        foreground: false,
        icon_angle: 0.,
        color: Some(0x0000ffff),
        ..ik.clone()
    };
    let parent = zipzi_editor_core::OverlayBone {
        origin: p(13., 48.),
        tip: p(13., 48.),
        icon_order: 2,
        color: Some(0xff0000ff),
        ..other.clone()
    };
    let child = zipzi_editor_core::OverlayBone {
        tip: p(43., 48.),
        icon: String::new(),
        icon_order: 1,
        color: Some(0x00ff00ff),
        ..parent.clone()
    };
    let sleeve = zipzi_editor_core::OverlayBone {
        origin: p(4., 8.5),
        tip: p(56., 8.5),
        icon: String::new(),
        icon_order: 4,
        ..parent.clone()
    };
    let cloak = zipzi_editor_core::OverlayBone {
        origin: p(18., 8.5),
        tip: p(48., 8.5),
        icon_order: 3,
        color: Some(0xffffffff),
        ..sleeve.clone()
    };
    let arrow = zipzi_editor_core::OverlayBone {
        origin: p(40., 8.5),
        tip: p(40., 8.5),
        icon_order: 1,
        color: Some(0x000000ff),
        ..other.clone()
    };
    let overlay = OverlaySnapshot {
        bones: vec![ik, other, parent, child, cloak, sleeve, arrow],
        vertices: vec![OverlayVertex {
            id: 0,
            position: center,
            kind: K::Mesh,
            selected: true,
            hovered: false,
            editable: true,
        }],
        ..Default::default()
    };
    let list = Arc::new(CanvasDrawList::new(
        &overlay,
        [60.; 2],
        CanvasPalette {
            mesh_selected: [0., 1., 0., 1.],
            ..CanvasPalette::new(false)
        },
        CanvasOptions::default(),
    )?);
    for scale in [1, 2] {
        let extent = [60 * scale; 2];
        let image = renderer
            .draw_prepared(
                &queue,
                OverlayViewport {
                    extent,
                    scale: scale as f32,
                    origin: [0.; 2],
                },
                list.clone(),
            )?
            .unwrap();
        let bytes = pixels(&device, &queue, &image);
        let sample = |x, y| pixel(&bytes, extent[0], x * scale, y * scale);
        // At the center the red IK glyph blends directly over the green mesh marker.
        assert_eq!(sample(30, 30), [0, 51, 204, 255]);
        assert_eq!(sample(30, 23)[..3], [41, 0, 204]);
        assert_eq!(sample(23, 31)[..3], [204, 0, 0]);
        // The red sleeve covers both the white joint and shaft. The black control covers both.
        for x in [18, 24] {
            let [b, g, r, _] = sample(x, 8);
            assert!(
                r >= 204 && g <= 51 && b <= 51,
                "overlap at {x}: {r} {g} {b}"
            );
        }
        assert!(sample(40, 8)[2] <= 51);
        // The parent's red glyph covers the child's green joint center.
        let [b, g, r, _] = sample(12, 48);
        assert!(r > 2 * g && r > 2 * b);
    }
    Ok(())
}

#[test]
fn square_face_rotates_and_outline_tracks_its_perimeter() -> anyhow::Result<()> {
    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    for angle in [0., std::f32::consts::FRAC_PI_2] {
        let overlay = OverlaySnapshot {
            bones: vec![zipzi_editor_core::OverlayBone {
                origin: p(60.5, 52.5),
                tip: p(60.5, 52.5),
                zoom: 6.,
                icon_size: 1.5,
                icon_angle: angle,
                icon: "square".into(),
                color: Some(0xffffffff),
                foreground: false,
                scale_y: 1.,
                icon_order: 0,
                constrained: false,
                selected: false,
                hovered: false,
            }],
            ..Default::default()
        };
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [122.; 2],
            CanvasPalette::new(false),
            CanvasOptions::default(),
        )?);
        for scale in [1., 2.] {
            let width = (122. * scale) as u32;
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
            let sample =
                |x: f32, y: f32| pixel(&bytes, width, (scale * x) as u32, (scale * y) as u32);
            let face = sample(48., 41.)[2];
            assert!(face.abs_diff(expected([1., 1., 1., 0.36])[2]) <= 1);
            let right = sample(72., 52.)[2];
            let down = sample(60., 64.)[2];
            let (notch, face_next_to_notch) = if angle == 0. {
                (right, down)
            } else {
                (down, right)
            };
            assert!(notch > face);
            assert_eq!(face_next_to_notch, face);
            let mut peak = 0;
            for y in (90. * scale) as u32..(98. * scale) as u32 {
                let [_, _, r, a] = pixel(&bytes, width, (48. * scale) as u32, y);
                let mirror = (105. * scale) as u32 - y - 1;
                let [_, _, other_r, other_a] = pixel(&bytes, width, (48. * scale) as u32, mirror);
                let edge = a - r;
                assert!(
                    edge.abs_diff(other_a - other_r) <= 3,
                    "uneven outline at {y}"
                );
                peak = peak.max(edge);
            }
            assert!(peak > 50, "missing square outline");
            assert_eq!(sample(48., 104.), [0; 4]);
        }
    }
    Ok(())
}

#[test]
fn icon_outline_stays_half_a_logical_pixel_at_maximum_zoom() -> anyhow::Result<()> {
    use zipzi_editor_core::{MAX_ZOOM, OverlayBone, canvas_style::BoneScreenSize};

    let device = Device::system_default().expect("Metal GPU");
    let queue = device.new_command_queue();
    let mut renderer = MetalOverlayRenderer::new(device.clone())?;
    let center = 160.5;
    for zoom in [3., MAX_ZOOM] {
        let overlay = OverlaySnapshot {
            bones: vec![OverlayBone {
                origin: p(center, center),
                tip: p(center, center),
                zoom,
                icon_size: 1.,
                icon_angle: 0.,
                icon: "square".into(),
                color: Some(0xffffffff),
                foreground: false,
                scale_y: 1.,
                icon_order: 0,
                constrained: false,
                selected: false,
                hovered: false,
            }],
            ..Default::default()
        };
        let side = 322.;
        let list = Arc::new(CanvasDrawList::new(
            &overlay,
            [side; 2],
            CanvasPalette::new(false),
            CanvasOptions::default(),
        )?);
        for scale in [1., 2.] {
            let width = (side * scale) as u32;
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
            let left = (center - 6.5 * BoneScreenSize::new(1., zoom, 0.).glyph_scale) * scale;
            let y = (center * scale) as u32;
            let center_x = left.floor() as u32;
            let ink: u32 = (center_x - 4..=center_x + 3)
                .map(|x| {
                    let [_, _, red, alpha] = pixel(&bytes, width, x, y);
                    u32::from(alpha.saturating_sub(red))
                })
                .sum();
            let expected =
                (255. * 0.8 * BONE_OUTLINE_OPACITY * BONE_OUTLINE_WIDTH * scale).round() as u32;
            assert!(
                ink.abs_diff(expected) <= 3,
                "outline at {zoom} zoom and {scale}x scale: {ink}, expected {expected}"
            );
        }
    }
    Ok(())
}
