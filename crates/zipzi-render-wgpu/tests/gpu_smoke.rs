use std::{collections::HashMap, future::Future, sync::Arc, time::Duration};

use zipzi_core::{
    evaluation::{Drawable, DrawableFrame, OffscreenFrame, RenderCommand},
    types::{BlendMode, Vec2},
};
use zipzi_render::{Affine2, ViewportConfig};
use zipzi_render_wgpu::{
    WgpuEncodeTarget, WgpuOutputMode, WgpuRenderer, WgpuTargetConfig, WgpuTexture,
    WgpuTextureCatalog,
};

fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    let mut context = std::task::Context::from_waker(std::task::Waker::noop());
    loop {
        if let std::task::Poll::Ready(value) = future.as_mut().poll(&mut context) {
            return value;
        }
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn flat_scene_renders_real_pixels() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required for the WGPU acceptance test");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("WGPU device");
    let source = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("source"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        source.as_image_copy(),
        &[255, 0, 0, 255],
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(4),
            rows_per_image: Some(1),
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let source_view = source.create_view(&wgpu::TextureViewDescriptor::default());
    let textures = WgpuTextureCatalog::new(HashMap::from([(
        "red".to_owned(),
        WgpuTexture {
            view: &source_view,
            width: 1,
            height: 1,
        },
    )]));
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("output"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());
    let frame = DrawableFrame {
        drawables: vec![Drawable {
            id: "red-triangle".into(),
            texture_asset_id: "red".into(),
            positions: vec![
                Vec2::new(0.0, 0.0),
                Vec2::new(63.0, 0.0),
                Vec2::new(0.0, -63.0),
            ],
            uvs: Arc::from([
                Vec2::new(0.0, 0.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 1.0),
            ]),
            indices: Arc::from([0, 1, 2]),
            ..Default::default()
        }],
        ..Default::default()
    };
    let config = WgpuTargetConfig {
        width: 64,
        height: 64,
        format: wgpu::TextureFormat::Rgba8Unorm,
    };
    let mut renderer = WgpuRenderer::new(&device, config).unwrap();
    renderer
        .render(
            &device,
            &queue,
            &output_view,
            &frame,
            &textures,
            ViewportConfig {
                transform: Affine2 {
                    b: Vec2::new(0., -1.),
                    ..Affine2::IDENTITY
                },
                target_extent: Vec2::new(64.0, 64.0),
                mask_scale: 1.0,
            },
        )
        .unwrap();
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: 256 * 64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(64),
            },
        },
        wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |result| {
        sender.send(result).unwrap()
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
    receiver
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let pixels = readback.get_mapped_range(..);
    let center = 8 * 256 + 8 * 4;
    assert_eq!(&pixels[center..center + 4], &[255, 0, 0, 255]);
    let outside = 60 * 256 + 60 * 4;
    assert_eq!(&pixels[outside..outside + 4], &[0, 0, 0, 0]);
}

fn quad(id: &str, texture: &str) -> Drawable {
    Drawable {
        id: id.into(),
        texture_asset_id: texture.into(),
        positions: vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(64.0, 0.0),
            Vec2::new(64.0, -64.0),
            Vec2::new(0.0, -64.0),
        ],
        uvs: Arc::from([
            Vec2::new(0.0, 0.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(0.0, 1.0),
        ]),
        indices: Arc::from([0, 1, 2, 0, 2, 3]),
        ..Default::default()
    }
}

fn render_fixture(frame: &DrawableFrame) -> (Vec<u8>, zipzi_render_wgpu::WgpuRenderStats) {
    render_fixture_with_texture_change(frame, None)
}

fn render_fixture_with_texture_change(
    frame: &DrawableFrame,
    texture_change: Option<(&str, [u8; 4])>,
) -> (Vec<u8>, zipzi_render_wgpu::WgpuRenderStats) {
    render_input(frame, texture_change, None)
}

fn render_input(
    frame: &DrawableFrame,
    texture_change: Option<(&str, [u8; 4])>,
    playback: Option<zipzi_render::RenderFrameView<'_>>,
) -> (Vec<u8>, zipzi_render_wgpu::WgpuRenderStats) {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required for the WGPU acceptance test");
    let (device, queue) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("WGPU device");
    let colors: [(&str, &[u8]); 5] = [
        ("rows", &[255, 0, 0, 255, 0, 0, 255, 255]),
        ("red", &[255, 0, 0, 255]),
        ("green", &[0, 255, 0, 255]),
        ("blue", &[0, 0, 255, 255]),
        ("half", &[255, 255, 255, 128]),
    ];
    let sources: Vec<_> = colors
        .iter()
        .map(|(name, rgba)| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(name),
                size: wgpu::Extent3d {
                    width: 1,
                    height: (rgba.len() / 4) as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                texture.as_image_copy(),
                &zipzi_render::texture::premultiply_rgba8(rgba),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: 1,
                    height: (rgba.len() / 4) as u32,
                    depth_or_array_layers: 1,
                },
            );
            texture
        })
        .collect();
    let views: Vec<_> = sources
        .iter()
        .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()))
        .collect();
    let mut textures = WgpuTextureCatalog::new(
        colors
            .iter()
            .zip(&views)
            .map(|((name, rgba), view)| {
                (
                    (*name).to_owned(),
                    WgpuTexture {
                        view,
                        width: 1,
                        height: (rgba.len() / 4) as u32,
                    },
                )
            })
            .collect(),
    );
    for (name, _) in colors {
        textures.set_revision(name, 1);
    }
    let output = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("output"),
        size: wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());
    let mut renderer = WgpuRenderer::new(
        &device,
        WgpuTargetConfig {
            width: 64,
            height: 64,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
    )
    .unwrap();
    if let Some(view) = playback {
        renderer.sync_playback(&device, view, &textures).unwrap();
        assert!(renderer
            .sync_playback(&device, view, &WgpuTextureCatalog::new(HashMap::new()))
            .is_err());
    } else {
        renderer.sync_model(&device, frame, &textures).unwrap();
        for drawable in &frame.drawables {
            assert_eq!(Arc::strong_count(&drawable.uvs), 2);
            assert_eq!(Arc::strong_count(&drawable.indices), 2);
        }
    }
    renderer
        .update_view(
            &device,
            ViewportConfig {
                transform: Affine2 {
                    origin: Vec2::new(1.0, 0.0),
                    b: Vec2::new(0., -1.),
                    ..Affine2::IDENTITY
                },
                target_extent: Vec2::new(64.0, 64.0),
                mask_scale: 1.0,
            },
        )
        .unwrap();
    let mut scene_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("scene"),
    });
    let first = renderer
        .encode(
            WgpuEncodeTarget {
                device: &device,
                queue: &queue,
                encoder: &mut scene_encoder,
                output: &output_view,
                output_mode: WgpuOutputMode::Replace,
            },
            &textures,
        )
        .unwrap();
    assert!(first.vertex_upload_bytes > 0);
    assert_eq!(first.mask_redraws, first.masks);
    queue.submit([scene_encoder.finish()]);
    renderer
        .update_view(
            &device,
            ViewportConfig {
                transform: Affine2 {
                    b: Vec2::new(0., -1.),
                    ..Affine2::IDENTITY
                },
                target_extent: Vec2::new(64.0, 64.0),
                mask_scale: 1.0,
            },
        )
        .unwrap();
    let mut scene_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("scene-again"),
    });
    let stats = renderer
        .encode(
            WgpuEncodeTarget {
                device: &device,
                queue: &queue,
                encoder: &mut scene_encoder,
                output: &output_view,
                output_mode: WgpuOutputMode::Replace,
            },
            &textures,
        )
        .unwrap();
    assert_eq!(stats.vertex_upload_bytes, 0);
    assert_eq!(stats.index_upload_bytes, 0);
    assert_eq!(stats.geometry_buffer_creations, 0);
    assert_eq!(stats.mask_redraws, 0);
    queue.submit([scene_encoder.finish()]);
    // Sampling changes invalidate masks even with the same texture revision.
    for repeat in [true, false] {
        for (name, _) in colors {
            textures.set_repeat(name, repeat);
        }
        let mut encoder = device.create_command_encoder(&Default::default());
        let changed = renderer
            .encode(
                WgpuEncodeTarget {
                    device: &device,
                    queue: &queue,
                    encoder: &mut encoder,
                    output: &output_view,
                    output_mode: WgpuOutputMode::Replace,
                },
                &textures,
            )
            .unwrap();
        assert_eq!(changed.mask_redraws, changed.masks);
        queue.submit([encoder.finish()]);
    }
    let mut rejected = frame.clone();
    rejected.drawables[0].positions[0].x = f32::NAN;
    assert_eq!(
        renderer
            .sync_model(&device, &rejected, &textures)
            .unwrap_err()
            .code,
        "NON_FINITE"
    );
    assert!(renderer
        .update_view(
            &device,
            ViewportConfig {
                transform: Affine2 {
                    b: Vec2::new(0., -1.),
                    ..Affine2::IDENTITY
                },
                target_extent: Vec2::new(0.0, 64.0),
                mask_scale: 1.0,
            }
        )
        .is_err());
    let missing_textures = WgpuTextureCatalog::new(HashMap::new());
    let mut rejected_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("rejected-texture"),
    });
    assert_eq!(
        renderer
            .encode(
                WgpuEncodeTarget {
                    device: &device,
                    queue: &queue,
                    encoder: &mut rejected_encoder,
                    output: &output_view,
                    output_mode: WgpuOutputMode::Replace,
                },
                &missing_textures,
            )
            .unwrap_err()
            .code,
        "MISSING_TEXTURE"
    );
    if let Some((name, rgba)) = texture_change {
        let index = colors.iter().position(|(id, _)| *id == name).unwrap();
        queue.write_texture(
            sources[index].as_image_copy(),
            &zipzi_render::texture::premultiply_rgba8(&rgba),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4),
                rows_per_image: Some(1),
            },
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        textures.set_revision(name, 2);
    }
    let mut scene_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("scene-stable"),
    });
    let stable = renderer
        .encode(
            WgpuEncodeTarget {
                device: &device,
                queue: &queue,
                encoder: &mut scene_encoder,
                output: &output_view,
                output_mode: WgpuOutputMode::Replace,
            },
            &textures,
        )
        .unwrap();
    assert_eq!(stable.vertex_upload_bytes, 0);
    assert_eq!(stable.index_upload_bytes, 0);
    assert_eq!(stable.geometry_buffer_creations, 0);
    assert_eq!(stable.uniform_buffer_creations, 0);
    // Plain mesh bindings survive stable frames; transient group/snapshot views do not.
    if frame.offscreens.is_empty() && frame.drawables.iter().all(|d| d.raw_blend_mode.is_none()) {
        assert_eq!(stable.bind_group_creations, 0);
    }
    assert_eq!(stable.mask_redraws, usize::from(texture_change.is_some()));
    queue.submit([scene_encoder.finish()]);
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: 256 * 64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
    encoder.copy_texture_to_buffer(
        output.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(256),
                rows_per_image: Some(64),
            },
        },
        wgpu::Extent3d {
            width: 64,
            height: 64,
            depth_or_array_layers: 1,
        },
    );
    queue.submit([encoder.finish()]);
    let (sender, receiver) = std::sync::mpsc::channel();
    readback.map_async(wgpu::MapMode::Read, .., move |result| {
        sender.send(result).unwrap()
    });
    device
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(Duration::from_secs(10)),
        })
        .unwrap();
    receiver
        .recv_timeout(Duration::from_secs(1))
        .unwrap()
        .unwrap();
    let pixels = readback.get_mapped_range(..).to_vec();
    (pixels, stable)
}

fn center(pixels: &[u8]) -> [u8; 4] {
    let offset = 32 * 256 + 32 * 4;
    pixels[offset..offset + 4].try_into().unwrap()
}

#[test]
fn invisible_raw_mask_source_affects_visible_mesh() {
    let mut source = quad("source", "half");
    source.visible = false;
    source.opacity = 0.0;
    let mut target = quad("target", "red");
    target.masks = vec!["source".into()];
    let frame = DrawableFrame {
        drawables: vec![source, target],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.masks, 1);
    let pixel = center(&pixels);
    assert!(
        (i16::from(pixel[3]) - 128).abs() <= 2,
        "masked center: {pixel:?}"
    );
}

#[test]
fn texture_revision_repaints_mask_after_in_place_upload() {
    let mut source = quad("source", "half");
    source.visible = false;
    let mut target = quad("target", "red");
    target.masks = vec!["source".into()];
    let frame = DrawableFrame {
        drawables: vec![source, target],
        ..Default::default()
    };
    let (pixels, stats) =
        render_fixture_with_texture_change(&frame, Some(("half", [255, 255, 255, 0])));
    assert_eq!(stats.mask_redraws, 1);
    assert_eq!(center(&pixels), [0, 0, 0, 0]);
}

#[test]
fn offscreen_composites_child_into_parent() {
    let mut frame = DrawableFrame {
        drawables: vec![quad("child", "red")],
        offscreens: vec![OffscreenFrame {
            id: "group".into(),
            enabled: true,
            opacity: 1.0,
            multiply_color: [1.0; 4],
            ..Default::default()
        }],
        render_plan: vec![
            RenderCommand::BeginOffscreen {
                offscreen_id: "group".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "child".into(),
            },
            RenderCommand::EndOffscreen {
                offscreen_id: "group".into(),
            },
        ],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.active_surfaces, 1);
    assert_eq!(center(&pixels), [255, 0, 0, 255]);

    // The mesh and the offscreen blit must both preserve image row order.
    frame.drawables[0].texture_asset_id = "rows".into();
    frame.drawables[0].texture_repeat = Some(false);
    for _ in 0..2 {
        let (pixels, _) = render_fixture(&frame);
        let row = |y: usize| &pixels[(y * 64 + 32) * 4..][..4];
        assert_eq!(row(8), &[255, 0, 0, 255]);
        assert_eq!(row(56), &[0, 0, 255, 255]);
        frame.render_plan.clear();
        frame.offscreens.clear();
    }
}

#[test]
fn destination_read_works_without_host_copy_source() {
    let mut green = quad("green", "green");
    green.raw_blend_mode = Some(0);
    let frame = DrawableFrame {
        drawables: vec![quad("red", "red"), green],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.destination_targets, 1);
    assert_eq!(center(&pixels), [0, 255, 0, 255]);
}

#[test]
fn consecutive_destination_reads_observe_the_latest_target() {
    let mut green = quad("green", "green");
    green.raw_blend_mode = Some(1);
    let mut blue = quad("blue", "blue");
    blue.raw_blend_mode = Some(1);
    let frame = DrawableFrame {
        drawables: vec![quad("red", "red"), green, blue],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.destination_targets, 1);
    assert_eq!(center(&pixels), [255, 255, 255, 255]);
}

#[test]
fn nested_offscreens_render_before_parent_composite() {
    let frame = DrawableFrame {
        drawables: vec![quad("inner-mesh", "red")],
        offscreens: vec![
            OffscreenFrame {
                id: "outer".into(),
                enabled: true,
                opacity: 1.0,
                multiply_color: [1.0; 4],
                ..Default::default()
            },
            OffscreenFrame {
                id: "inner".into(),
                parent_offscreen_id: Some("outer".into()),
                enabled: true,
                opacity: 1.0,
                multiply_color: [1.0; 4],
                ..Default::default()
            },
        ],
        render_plan: vec![
            RenderCommand::BeginOffscreen {
                offscreen_id: "outer".into(),
            },
            RenderCommand::BeginOffscreen {
                offscreen_id: "inner".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "inner-mesh".into(),
            },
            RenderCommand::EndOffscreen {
                offscreen_id: "inner".into(),
            },
            RenderCommand::EndOffscreen {
                offscreen_id: "outer".into(),
            },
        ],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.active_surfaces, 2);
    assert_eq!(center(&pixels), [255, 0, 0, 255]);
}

#[test]
fn offscreen_mask_uses_raw_source_alpha() {
    let mut source = quad("source", "half");
    source.visible = false;
    source.opacity = 0.0;
    let frame = DrawableFrame {
        drawables: vec![source, quad("child", "red")],
        offscreens: vec![OffscreenFrame {
            id: "group".into(),
            enabled: true,
            opacity: 1.0,
            masks: vec!["source".into()],
            multiply_color: [1.0; 4],
            ..Default::default()
        }],
        render_plan: vec![
            RenderCommand::DrawMesh {
                mesh_id: "source".into(),
            },
            RenderCommand::BeginOffscreen {
                offscreen_id: "group".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "child".into(),
            },
            RenderCommand::EndOffscreen {
                offscreen_id: "group".into(),
            },
        ],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.masks, 1);
    let pixel = center(&pixels);
    assert!(
        (i16::from(pixel[3]) - 128).abs() <= 2,
        "masked offscreen center: {pixel:?}"
    );
}

#[test]
fn fixed_additive_and_multiplicative_draws_match_expected_pixels() {
    for (mode, expected) in [
        (BlendMode::Additive, [255, 255, 0, 255]),
        (BlendMode::Multiplicative, [0, 0, 0, 255]),
    ] {
        let mut green = quad("green", "green");
        green.blend_mode = mode;
        let frame = DrawableFrame {
            drawables: vec![quad("red", "red"), green],
            ..Default::default()
        };
        let (pixels, _) = render_fixture(&frame);
        assert_eq!(center(&pixels), expected, "blend mode: {mode:?}");
    }
}

#[test]
fn inverted_opaque_mask_removes_the_draw() {
    let mut source = quad("source", "red");
    source.visible = false;
    let mut target = quad("target", "green");
    target.masks = vec!["source".into()];
    target.inverted_mask = true;
    let frame = DrawableFrame {
        drawables: vec![source, target],
        ..Default::default()
    };
    let (pixels, _) = render_fixture(&frame);
    assert_eq!(center(&pixels), [0, 0, 0, 0]);
}

#[test]
fn destination_read_on_offscreen_composite_sees_prior_parent_draw() {
    let frame = DrawableFrame {
        drawables: vec![quad("background", "red"), quad("child", "green")],
        offscreens: vec![OffscreenFrame {
            id: "group".into(),
            enabled: true,
            opacity: 1.0,
            blend_mode: 1,
            multiply_color: [1.0; 4],
            ..Default::default()
        }],
        render_plan: vec![
            RenderCommand::DrawMesh {
                mesh_id: "background".into(),
            },
            RenderCommand::BeginOffscreen {
                offscreen_id: "group".into(),
            },
            RenderCommand::DrawMesh {
                mesh_id: "child".into(),
            },
            RenderCommand::EndOffscreen {
                offscreen_id: "group".into(),
            },
        ],
        ..Default::default()
    };
    let (pixels, stats) = render_fixture(&frame);
    assert_eq!(stats.destination_targets, 1);
    assert_eq!(center(&pixels), [255, 255, 0, 255]);
}

#[test]
fn renderer_validates_format_and_rebuilds_for_resize() {
    let instance = wgpu::Instance::default();
    let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
        .expect("GPU adapter required for the WGPU acceptance test");
    let (device, _) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).expect("WGPU device");
    let mut renderer = WgpuRenderer::new(
        &device,
        WgpuTargetConfig {
            width: 64,
            height: 64,
            format: wgpu::TextureFormat::Rgba8Unorm,
        },
    )
    .unwrap();
    renderer
        .resize(
            &device,
            WgpuTargetConfig {
                width: 32,
                height: 48,
                format: wgpu::TextureFormat::Bgra8Unorm,
            },
        )
        .unwrap();
    assert_eq!(renderer.target().width, 32);
    assert_eq!(renderer.target().height, 48);
    assert_eq!(renderer.target().format, wgpu::TextureFormat::Bgra8Unorm);
    assert_eq!(
        renderer
            .resize(
                &device,
                WgpuTargetConfig {
                    width: 32,
                    height: 48,
                    format: wgpu::TextureFormat::Rgba16Float,
                }
            )
            .unwrap_err()
            .code,
        "UNSUPPORTED_TARGET_FORMAT"
    );
    assert_eq!(renderer.target().format, wgpu::TextureFormat::Bgra8Unorm);
    let (other_device, _) =
        block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
    assert_eq!(
        renderer
            .resize(&other_device, renderer.target())
            .unwrap_err()
            .code,
        "DEVICE_MISMATCH"
    );
}

#[test]
fn borrowed_playback_matches_hidden_masks_and_nested_groups_pixel_for_pixel() {
    for inverted in [false, true] {
        let (full, model) = zipzi_render::test_support::playback_mask(inverted, quad);
        let mut actor = model.instance();
        let view = actor.sample(0.).unwrap();
        assert_eq!(view.draws().len(), 1);
        assert_eq!(view.dependencies().len(), 1);
        let (expected, _) = render_fixture(&full);
        assert!(center(&expected)[3] > 120);
        let (actual, stats) = render_input(&full, None, Some(view));
        assert_eq!(stats.masks, 1);
        let queued = view.retain();
        drop(actor);
        drop(model);
        let (retained, stats) = render_input(&full, None, Some(queued.view()));
        assert_eq!(stats.masks, 1);
        assert!(retained == actual);
        assert!(
            expected == actual,
            "{:?} != {:?}",
            center(&expected),
            center(&actual)
        );
    }
}
