use std::sync::Arc;

use zipzi_core::{
    evaluation::{Drawable, DrawableFrame},
    types::Vec2,
};
use zipzi_render::{Affine2, ViewportConfig};
use zipzi_render_metal::{
    metal::MTLPixelFormat, read_rgba8, MetalContext, MetalOutputMode, MetalRenderStats,
    MetalRenderer, MetalTargetConfig, MetalTexture, MetalTextureCatalog,
};

pub(crate) fn quad(id: &str, texture: &str) -> Drawable {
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
            Vec2::new(0.0, 1.0),
            Vec2::new(1.0, 1.0),
            Vec2::new(1.0, 0.0),
            Vec2::new(0.0, 0.0),
        ]),
        indices: Arc::from([0, 1, 2, 0, 2, 3]),
        ..Default::default()
    }
}

pub(crate) fn fixture(frame: &DrawableFrame) -> (Vec<u8>, MetalRenderStats) {
    render(Some(Arc::new(frame.clone()).into()), None)
}
pub(crate) fn render(
    frame: Option<zipzi_render::RenderModel>,
    playback: Option<zipzi_render::RenderFrameView<'_>>,
) -> (Vec<u8>, MetalRenderStats) {
    let context = MetalContext::new().unwrap();
    let colors = [
        ("red", [255, 0, 0, 255]),
        ("green", [0, 255, 0, 255]),
        ("blue", [0, 0, 255, 255]),
        ("half", [255, 255, 255, 128]),
    ];
    let sources: Vec<_> = colors
        .iter()
        .map(|(_, rgba)| context.upload_rgba8(1, 1, rgba, &[]).unwrap())
        .collect();
    let catalog = MetalTextureCatalog::new(
        colors
            .iter()
            .zip(&sources)
            .map(|((name, _), source)| {
                (
                    (*name).to_owned(),
                    MetalTexture {
                        view: source,
                        width: 1,
                        height: 1,
                    },
                )
            })
            .collect(),
    );
    let target = MetalTargetConfig {
        width: 64,
        height: 64,
        format: MTLPixelFormat::RGBA8Unorm,
    };
    let output = context.output_texture(target).unwrap();
    let mut renderer = MetalRenderer::new(&context, target).unwrap();
    if let Some(view) = playback {
        renderer.sync_playback(view, &catalog).unwrap();
        renderer.sync_playback(view, &catalog).unwrap();
    } else {
        renderer
            .sync_model_shared(frame.unwrap(), &catalog)
            .unwrap();
    }
    renderer
        .update_view(ViewportConfig {
            transform: Affine2 {
                b: Vec2::new(0., -1.),
                ..Affine2::IDENTITY
            },
            target_extent: Vec2::new(64.0, 64.0),
            mask_scale: 1.0,
        })
        .unwrap();
    let command = context.queue().new_command_buffer();
    let stats = renderer
        .encode(command, &output, MetalOutputMode::Replace, &catalog)
        .unwrap();
    command.commit();
    command.wait_until_completed();
    (read_rgba8(&output).unwrap(), stats)
}

pub(crate) fn center(pixels: &[u8]) -> [u8; 4] {
    pixels[32 * 256 + 32 * 4..][..4].try_into().unwrap()
}

#[test]
fn borrowed_masks_and_nested_groups_match_full_frame() {
    for inverted in [false, true] {
        let (full, model) = zipzi_render::test_support::playback_mask(inverted, quad);
        let mut actor = model.instance();
        let (expected, _) = fixture(&full);
        let (actual, stats) = render(None, Some(actor.sample(0.).unwrap()));
        assert!(center(&expected)[3] > 120);
        assert_eq!(stats.buffer_uploads, 3);
        assert!(actual == expected);
    }
}
