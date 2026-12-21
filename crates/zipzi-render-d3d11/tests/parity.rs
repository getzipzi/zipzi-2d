#![cfg(target_os = "windows")]
use anyhow::Result;
use std::{
    future::Future,
    sync::Arc,
    task::{Poll, Waker},
};
use zipzi_core::{DrawableFrame, Vec2};
use zipzi_render::{test_support::*, texture::straight_rgba_mipmaps};
use zipzi_render_d3d11::{
    upload_rgba8, D3d11Context, D3d11Renderer, D3d11Target, D3d11Texture, D3d11TextureCatalog,
};
use zipzi_render_wgpu::{wgpu, WgpuContext, WgpuRenderer, WgpuTargetConfig};

const EXTENT: [u32; 2] = [129, 127];

struct Harness {
    native: D3d11Context,
    renderer: D3d11Renderer,
    target: D3d11Target,
    sources: Vec<D3d11Texture>,
    wgpu: WgpuContext,
    wgpu_renderer: WgpuRenderer,
    wgpu_target: wgpu::Texture,
    wgpu_sources: Vec<wgpu::TextureView>,
}

impl Harness {
    fn new() -> Result<Self> {
        let native = D3d11Context::new()?;
        let renderer = D3d11Renderer::new(native.device().clone())?;
        let target = D3d11Target::new(native.device(), EXTENT)?;
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let options = wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        };
        let mut adapter = std::pin::pin!(instance.request_adapter(&options));
        let mut task = std::task::Context::from_waker(Waker::noop());
        let adapter = loop {
            match adapter.as_mut().poll(&mut task) {
                Poll::Ready(result) => break result?,
                Poll::Pending => std::thread::yield_now(),
            }
        };
        let wgpu = WgpuContext::from_adapter(adapter).map_err(status)?;
        let config = WgpuTargetConfig {
            width: EXTENT[0],
            height: EXTENT[1],
            format: wgpu::TextureFormat::Rgba8Unorm,
        };
        let wgpu_renderer = WgpuRenderer::new(wgpu.device(), config).map_err(status)?;
        let wgpu_target = wgpu.output_texture(config).map_err(status)?;
        let mut sources = Vec::new();
        let mut wgpu_sources = Vec::new();
        for pixels in PIXELS {
            let mips = straight_rgba_mipmaps(2, 1, &pixels);
            sources.push(upload_rgba8(native.device(), 2, 1, &pixels, &mips)?);
            wgpu_sources.push(
                wgpu.upload_rgba8(2, 1, &pixels, &mips)
                    .map_err(status)?
                    .create_view(&Default::default()),
            );
        }
        eprintln!(
            "D3D11 {} vs {} {}",
            native.name(),
            wgpu.adapter_name(),
            wgpu.adapter_backend()
        );
        Ok(Self {
            native,
            renderer,
            target,
            sources,
            wgpu,
            wgpu_renderer,
            wgpu_target,
            wgpu_sources,
        })
    }

    fn compare(
        &mut self,
        frame: &DrawableFrame,
        scale: f32,
        offset: Vec2,
        label: &str,
    ) -> Result<()> {
        let view = viewport(EXTENT, scale, offset);
        let native_catalog = D3d11TextureCatalog::new(KEYS.into_iter().zip(&self.sources));
        let command = self.renderer.record(
            &self.target,
            Arc::new(frame.clone()),
            view,
            &native_catalog,
            |_| {},
        )?;
        self.native.submit(&command)?;
        let actual = self.native.read_rgba8(&self.target)?;
        let wgpu_catalog = catalog(&self.wgpu_sources, true);
        let output = self.wgpu_target.create_view(&Default::default());
        self.wgpu_renderer
            .render(
                self.wgpu.device(),
                self.wgpu.queue(),
                &output,
                frame,
                &wgpu_catalog,
                view,
            )
            .map_err(status)?;
        let reference = self.wgpu.read_rgba8(&self.wgpu_target).map_err(status)?;
        assert_rgba_close(&actual, &reference, label);
        Ok(())
    }
}

fn status(error: zipzi_core::Status) -> anyhow::Error {
    anyhow::anyhow!("{}: {}", error.code, error.message)
}

#[test]
fn recorded_geometry_survives_drops_reordering_and_renderer_teardown() -> Result<()> {
    let mut context = D3d11Context::new()?;
    let device = context.device().clone();
    let source = upload_rgba8(&device, 2, 1, &[255, 40, 0, 255, 0, 80, 255, 128], &[])?;
    let catalog = D3d11TextureCatalog::new([("base", &source), ("mask", &source)]);
    let target = D3d11Target::new(&device, EXTENT)?;
    let view = viewport(EXTENT, 1., Vec2::default());
    let mut frame = DrawableFrame {
        drawables: vec![
            quad("base", "base", [5., -4., 70., 90.]),
            quad("mask", "mask", [0., 0., 50., 100.]),
        ],
        ..Default::default()
    };
    frame.drawables[0].masks = vec!["mask".into()];
    frame.drawables[1].visible = false;
    let mut frames = vec![Arc::new(frame.clone())];
    for position in &mut frame.drawables[0].positions {
        position.x += 20.;
    }
    frame.drawables[0].opacity = 0.4;
    frames.push(Arc::new(frame.clone()));
    // Same Arc, but its preceding command list can be discarded by the host.
    frames.push(frames[1].clone());
    frame.drawables[0].indices = Arc::from([0, 1, 2]);
    frame.drawables[0].uvs = Arc::from([Vec2::new(0.8, 0.); 4]);
    frames.push(Arc::new(frame.clone()));
    frame.drawables[0].renderable = false;
    frame.drawables[1].visible = true;
    frames.push(Arc::new(frame.clone()));
    frame.drawables[0].renderable = true;
    frame.drawables[0].positions.push(Vec2::new(15., -110.));
    frame.drawables[0].uvs = Arc::from([Vec2::new(0.2, 0.); 5]);
    frame.drawables[0].indices = Arc::from([0, 2, 4]);
    frames.push(Arc::new(frame));

    let mut expected = Vec::new();
    for frame in &frames {
        let mut fresh = D3d11Renderer::new(device.clone())?;
        let list = fresh.record(&target, frame.clone(), view, &catalog, |_| {})?;
        context.submit(&list)?;
        expected.push(context.read_rgba8(&target)?);
    }
    assert_ne!(expected[0], expected[1]);
    assert_ne!(expected[2], expected[3]);
    let mut renderer = D3d11Renderer::new(device)?;
    let mut commands = frames
        .iter()
        .map(|frame| {
            renderer
                .record(&target, frame.clone(), view, &catalog, |_| {})
                .map(Some)
        })
        .collect::<Result<Vec<_>>>()?;
    commands[1] = None;
    renderer.clear_model();
    drop(renderer);
    for i in [5, 2, 0, 4, 3, 0, 2] {
        context.submit(commands[i].as_ref().unwrap())?;
        assert_eq!(
            context.read_rgba8(&target)?,
            expected[i],
            "recorded frame {i}"
        );
    }
    Ok(())
}

#[test]
fn all_raw_blends_and_nested_offscreens_match_wgpu_dx12() -> Result<()> {
    let mut gpu = Harness::new()?;
    let mut frame = blend_matrix(127., 0, |frame, label| {
        gpu.compare(frame, 1., Vec2::default(), label)
    })?;
    nest_front(&mut frame, [0, 0]);
    frame.offscreens[0].flags = 8;
    frame.offscreens[1].blend_mode = 3 | (4 << 8);
    frame.drawables[2].raw_blend_mode = Some(10);
    for mode in GROUP_MODES {
        frame.offscreens[0].blend_mode = mode;
        gpu.compare(
            &frame,
            0.7,
            Vec2::new(-3.25, 11.5),
            &format!("nested {mode}"),
        )?;
    }
    Ok(())
}

#[test]
fn independent_masks_match_wgpu_after_pan_and_geometry_edit() -> Result<()> {
    let mut gpu = Harness::new()?;
    let mut frame = mask_workload();
    gpu.compare(&frame, 1., Vec2::default(), "atlas")?;
    let pan = Vec2::new(1., 0.);
    gpu.compare(&frame, 1., pan, "atlas pan")?;
    frame.drawables[0].positions[0].x += 2.;
    gpu.compare(&frame, 1., pan, "changed source")
}

#[test]
fn borrowed_masks_and_nested_groups_match_retained_scene() -> Result<()> {
    let mut h = Harness::new()?;
    let view = viewport(EXTENT, 1., Vec2::new(12., 12.));
    let textures = D3d11TextureCatalog::new(["red", "half"].into_iter().zip(&h.sources));
    for inverted in [false, true] {
        let (full, model) = playback_mask(inverted, |id, key| quad(id, key, [0., 0., 64., 64.]));
        let command = h
            .renderer
            .record(&h.target, Arc::new(full), view, &textures, |_| {})?;
        h.native.submit(&command)?;
        let expected = h.native.read_rgba8(&h.target)?;
        assert!(expected.chunks_exact(4).any(|p| p[3] > 0));
        let mut actor = model.instance();
        for _ in 0..2 {
            let frame = actor.sample(0.).map_err(status)?;
            let command = h
                .renderer
                .record_playback(&h.target, frame, view, &textures, |_| {})?;
            h.native.submit(&command)?;
            let actual = h.native.read_rgba8(&h.target)?;
            assert_rgba_close(&actual, &expected, "D3D11 borrowed frame");
        }
    }
    Ok(())
}
