//! Same inputs through the production wgpu and native Metal encoders.
#![cfg(target_os = "macos")]
use std::sync::Arc;
use zipzi_core::{DrawableFrame, Vec2};
use zipzi_render::{test_support::*, ViewportConfig};
use zipzi_render_metal::{
    metal::MTLPixelFormat, MetalContext, MetalOutputMode, MetalRenderer, MetalTargetConfig,
};
use zipzi_render_wgpu::*;

fn view(scale: f32, x: f32) -> ViewportConfig {
    viewport([128, 128], scale, Vec2::new(x, 0.))
}

struct Harness {
    w: WgpuContext,
    m: MetalContext,
    wr: WgpuRenderer,
    mr: MetalRenderer,
    wt: Vec<wgpu::TextureView>,
    mt: Vec<zipzi_render_metal::metal::Texture>,
}
impl Harness {
    fn new() -> Self {
        let w = WgpuContext::new().unwrap();
        let m = MetalContext::new().unwrap();
        eprintln!("adapter: {} / {}", w.adapter_name(), w.adapter_backend());
        let mut wt = Vec::new();
        let mut mt = Vec::new();
        for pixels in PIXELS {
            let mips = zipzi_render::texture::straight_rgba_mipmaps(2, 1, &pixels);
            wt.push(
                w.upload_rgba8(2, 1, &pixels, &mips)
                    .unwrap()
                    .create_view(&Default::default()),
            );
            mt.push(m.upload_rgba8(2, 1, &pixels, &mips).unwrap());
        }
        let wr = WgpuRenderer::new(
            w.device(),
            WgpuTargetConfig {
                width: 128,
                height: 128,
                format: wgpu::TextureFormat::Rgba8Unorm,
            },
        )
        .unwrap();
        let mr = MetalRenderer::new(
            &m,
            MetalTargetConfig {
                width: 128,
                height: 128,
                format: MTLPixelFormat::RGBA8Unorm,
            },
        )
        .unwrap();
        Self {
            w,
            m,
            wr,
            mr,
            wt,
            mt,
        }
    }
    fn render(
        &mut self,
        frame: &DrawableFrame,
        view: ViewportConfig,
        sync: bool,
        label: &str,
    ) -> WgpuRenderStats {
        self.render_rgba(frame, view, sync, label).0
    }
    fn render_pair(
        &mut self,
        frame: &DrawableFrame,
        view: ViewportConfig,
        sync: bool,
    ) -> (WgpuRenderStats, Vec<u8>, Vec<u8>) {
        let wc = catalog(&self.wt, false);
        let mc = catalog(self.mt.iter().map(|texture| texture.as_ref()), false);
        if sync {
            self.wr.sync_model(self.w.device(), frame, &wc).unwrap();
            self.mr.sync_model(frame, &mc).unwrap();
        }
        self.wr.update_view(self.w.device(), view).unwrap();
        self.mr.update_view(view).unwrap();
        let wo = self.w.output_texture(self.wr.target()).unwrap();
        let wv = wo.create_view(&Default::default());
        let mo = self.m.output_texture(self.mr.target()).unwrap();
        let mut encoder = self.w.device().create_command_encoder(&Default::default());
        let stats = self
            .wr
            .encode(
                WgpuEncodeTarget {
                    device: self.w.device(),
                    queue: self.w.queue(),
                    encoder: &mut encoder,
                    output: &wv,
                    output_mode: WgpuOutputMode::Replace,
                },
                &wc,
            )
            .unwrap();
        self.w.queue().submit([encoder.finish()]);
        let command = self.m.queue().new_command_buffer();
        let native = self
            .mr
            .encode(command, &mo, MetalOutputMode::Replace, &mc)
            .unwrap();
        assert_eq!(native.destination_copies, stats.destination_copies);
        assert_eq!(native.masks, stats.mask_redraws);
        // wgpu needs a final present draw when the main target is sampled.
        // A snapshot inside a child alone does not require this extra draw.
        let max_present = usize::from(stats.destination_copies != 0);
        assert!((native.draw_calls..=native.draw_calls + max_present).contains(&stats.draw_calls));
        command.commit();
        command.wait_until_completed();
        let actual = self.w.read_rgba8(&wo).unwrap();
        let expected = zipzi_render_metal::read_rgba8(&mo).unwrap();
        (stats, actual, expected)
    }
    fn render_rgba(
        &mut self,
        frame: &DrawableFrame,
        view: ViewportConfig,
        sync: bool,
        label: &str,
    ) -> (WgpuRenderStats, Vec<u8>) {
        let (stats, actual, expected) = self.render_pair(frame, view, sync);
        assert_rgba_close(&actual, &expected, label);
        (stats, actual)
    }
}

#[test]
fn nearly_gray_hue_preserves_backend_specific_saturation_floors() {
    // Sample the opaque white texel on the right of the mask texture. The source
    // spans 2^-21, so clamping the hue divisor to 1e-6 visibly changes it.
    let mut back = quad("back", "mask", [0., 0., 128., 128.]);
    back.multiply_color = [1., 0., 0., 1.];
    let mut front = quad("front", "mask", [0., 0., 128., 128.]);
    front.render_order = 1;
    front.multiply_color = [0.5000005, 0.50000024, 0.5, 1.];
    front.raw_blend_mode = Some(16);
    let frame = DrawableFrame {
        drawables: vec![back, front],
        ..Default::default()
    };
    let (_, wgpu, metal) = Harness::new().render_pair(&frame, view(1., 0.), true);
    let i = (64 * 128 + 112) * 4;
    assert_eq!(&wgpu[i..i + 4], &[174, 41, 0, 255]);
    assert_eq!(&metal[i..i + 4], &[129, 64, 0, 255]);
}

#[test]
fn transparent_filtering_masks_nested_crops_and_all_blends_match_metal() {
    let mut h = Harness::new();
    let mut frame = blend_matrix(128., 2, |frame, label| {
        h.render(frame, view(1., 0.), true, label);
        Ok::<_, std::convert::Infallible>(())
    })
    .unwrap();
    nest_front(&mut frame, [3, 2]);
    for mode in GROUP_MODES {
        frame.offscreens[0].blend_mode = mode;
        h.render(&frame, view(1., 0.), true, &format!("nested {mode}"));
    }
    let pan = h.render(&frame, view(1.2, -3.), false, "warm pan");
    assert_eq!(pan.vertex_upload_bytes, 0);
    h.render(&frame, view(1.2, -3.), true, "unchanged submission");
}
#[test]
fn atlas_caches_geometry_and_survives_pan_and_source_change() {
    let mut h = Harness::new();
    let mut frame = mask_workload();
    let first = h.render(&frame, view(1., 0.), true, "atlas");
    assert_eq!(first.mask_redraws, 40);
    let warm = h.render(&frame, view(1., 1.), false, "atlas pan");
    assert_eq!(warm.mask_redraws, 0);
    let (same, visible) = h.render_rgba(&frame, view(1., 1.), true, "same model");
    assert_eq!(same.mask_redraws, 0);
    assert_eq!(same.vertex_upload_bytes, 0);

    frame.drawables[1].visible = false;
    let (subset, hidden) = h.render_rgba(&frame, view(1., 1.), true, "hide one consumer");
    assert_eq!(subset.mask_cache_hits, 39);
    assert_eq!(subset.mask_redraws, 0);
    assert_ne!(hidden, visible);
    frame.drawables[1].visible = true;
    let (restored, pixels) = h.render_rgba(&frame, view(1., 1.), true, "restore consumer");
    assert_eq!(restored.mask_redraws, 40);
    assert_eq!(pixels, visible);

    frame.drawables[0].positions[0].x += 2.;
    let changed = h.render(&frame, view(1., 1.), true, "changed source");
    assert!(changed.mask_redraws > 0);
}
#[test]
fn winding_and_mask_sources_follow_metal_under_reflection() {
    let mut h = Harness::new();
    let mut d = quad("front", "base", [0., 0., 64., 64.]);
    d.double_sided = false;
    d.indices = Arc::from([0, 2, 1, 0, 3, 2]);
    let mut frame = DrawableFrame {
        drawables: vec![d],
        ..Default::default()
    };
    h.render(&frame, view(1., 0.), true, "front facing");
    frame.drawables[0].indices = Arc::from([0, 1, 2, 0, 2, 3]);
    h.render(&frame, view(1., 0.), true, "back facing");
    let mut mesh = quad("consumer", "front", [0., 0., 64., 64.]);
    mesh.masks = vec!["front".into()];
    mesh.render_order = 1;
    frame.drawables.push(mesh);
    h.render(&frame, view(1., 0.), true, "culled mask source");
}
#[test]
fn two_color_dark_tint_matches_formula_and_metal_across_blends() {
    use zipzi_core::BlendMode;

    let mut h = Harness::new();
    // Texture "base" is 2x1 straight RGBA8: left=(255,70,30,180), right=(40,80,240,255).
    // Sample well inside each half (x=16 -> u=0.125 left texel, x=112 -> u=0.875 right texel).
    let mut tinted = quad("tinted", "base", [0., 0., 128., 128.]);
    tinted.multiply_color = [0.8, 0.4, 0.6, 1.0];
    tinted.dark_color = [0.5, 0.9, 0.2];
    tinted.opacity = 0.75;
    let frame = DrawableFrame {
        drawables: vec![tinted.clone()],
        ..Default::default()
    };
    let (_, pixels) = h.render_rgba(&frame, view(1., 0.), true, "dark tint normal");
    let at = |x: usize, y: usize| -> [u8; 4] {
        let i = (y * 128 + x) * 4;
        [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
    };
    let expected_premul = |tex: [u8; 4]| -> [u8; 4] {
        let a = tex[3] as f32 / 255.0;
        let s = [
            tex[0] as f32 / 255.0 * a,
            tex[1] as f32 / 255.0 * a,
            tex[2] as f32 / 255.0 * a,
        ];
        let out_a = (a * tinted.opacity * 255.0).round() as u8;
        let out_rgb = [0, 1, 2].map(|c| {
            let rgb = s[c] * tinted.multiply_color[c] + (a - s[c]) * tinted.dark_color[c];
            (rgb * tinted.opacity * 255.0).clamp(0.0, 255.0).round() as u8
        });
        [out_rgb[0], out_rgb[1], out_rgb[2], out_a]
    };
    for (x, tex, label) in [
        (16, [255, 70, 30, 180], "semi-transparent left texel"),
        (112, [40, 80, 240, 255], "opaque right texel"),
    ] {
        let got = at(x, 64);
        let want = expected_premul(tex);
        for c in 0..4 {
            assert!(
                got[c].abs_diff(want[c]) <= 2,
                "{label} ch {c}: got={got:?} want={want:?}"
            );
        }
    }

    // Verify Additive, Multiplicative, Spine Screen (raw 10), and dark+screen composition over a base.
    let mut base = quad("base", "front", [0., 0., 128., 128.]);
    base.render_order = 0;
    tinted.render_order = 1;
    let mut composed = DrawableFrame {
        drawables: vec![base, tinted],
        ..Default::default()
    };
    for (blend, raw, screen, label) in [
        (
            BlendMode::Normal,
            None,
            [0., 0., 0., 1.],
            "dark normal over base",
        ),
        (
            BlendMode::Additive,
            None,
            [0., 0., 0., 1.],
            "dark additive over base",
        ),
        (
            BlendMode::Multiplicative,
            None,
            [0., 0., 0., 1.],
            "dark multiplicative over base",
        ),
        (
            BlendMode::Normal,
            Some(10),
            [0., 0., 0., 1.],
            "dark spine screen blend",
        ),
        (
            BlendMode::Normal,
            None,
            [0.15, 0.25, 0.1, 1.0],
            "dark + cubism screen color",
        ),
        (
            BlendMode::Normal,
            Some(10),
            [0.15, 0.25, 0.1, 1.0],
            "dark + screen color in extended blend",
        ),
    ] {
        composed.drawables[1].blend_mode = blend;
        composed.drawables[1].raw_blend_mode = raw;
        composed.drawables[1].screen_color = screen;
        h.render(&composed, view(1., 0.), true, label);
    }
}

#[test]
fn sampler_overrides_switch_within_a_pass_and_reset_after_a_snapshot() {
    let mut h = Harness::new();
    // The base texture has alpha 180 on the left and 255 on the right. At u=1.25
    // repeat selects the left texel center, while clamp selects the right.
    let mut frame = DrawableFrame::default();
    for (i, repeat) in [true, false, true, true].into_iter().enumerate() {
        let mut d = quad(&i.to_string(), "base", [32. * i as f32, 0., 32., 128.]);
        d.uvs = Arc::from([Vec2::new(1.25, 0.5); 4]);
        d.texture_repeat = Some(repeat);
        d.render_order = i as i32;
        d.raw_blend_mode = (i == 3).then_some(0);
        frame.drawables.push(d);
    }
    let (stats, pixels) = h.render_rgba(&frame, view(1., 0.), true, "repeat overrides");
    assert_eq!(stats.destination_copies, 1);
    let alpha = [16, 48, 80, 112].map(|x: usize| pixels[(64 * 128 + x) * 4 + 3]);
    assert_eq!(alpha, [180, 255, 180, 180]);
}

#[test]
fn onion_filters_match_metal_and_switch_off_without_replacing_geometry() {
    use zipzi_core::evaluation::{OffscreenFrame, RenderCommand::*};
    use zipzi_render::{CompositeFilter, RenderModel};
    let mut h = Harness::new();
    let frame = Arc::new(DrawableFrame {
        drawables: vec![quad("art", "mask", [12., 12., 112., 112.])],
        offscreens: vec![OffscreenFrame {
            id: "pose".into(),
            enabled: true,
            opacity: 0.3,
            multiply_color: [1., 0.3, 0.3, 1.],
            ..Default::default()
        }],
        render_plan: vec![
            BeginOffscreen {
                offscreen_id: "pose".into(),
            },
            DrawMesh {
                mesh_id: "art".into(),
            },
            EndOffscreen {
                offscreen_id: "pose".into(),
            },
        ],
        ..Default::default()
    });
    let (_, plain) = h.render_rgba(&frame, view(1., 0.), true, "unfiltered");
    for filter in [
        CompositeFilter::Tint,
        CompositeFilter::Silhouette,
        CompositeFilter::Outline,
    ] {
        let model = RenderModel {
            frame: frame.clone(),
            filters: vec![filter],
        };
        let wc = catalog(&h.wt, false);
        let mc = catalog(h.mt.iter().map(|texture| texture.as_ref()), false);
        h.wr.sync_model_shared(h.w.device(), model.clone(), &wc)
            .unwrap();
        h.mr.sync_model_shared(model, &mc).unwrap();
        let (_, pixels) = h.render_rgba(&frame, view(1., 0.), false, &format!("{filter:?}"));
        if matches!(filter, CompositeFilter::Outline) {
            assert!(plain != pixels);
            assert!(pixels.chunks_exact(4).any(|p| p[3] > 0));
        }
    }
    let (_, restored) = h.render_rgba(&frame, view(1., 0.), true, "filter removed");
    assert!(restored == plain);
}
