use crate::window;
use std::{collections::HashMap, path::PathBuf};
use zipzi_core::image::decode_png_bounded;
use zipzi_render::{texture::straight_rgba_mipmaps, Affine2, Bounds2, ViewportConfig};
use zipzi_render_metal::{
    metal, MetalContext, MetalOutputMode, MetalRenderer, MetalTargetConfig, MetalTexture,
    MetalTextureCatalog,
};
use zipzi_rust::{Activation, GameModel, RenderFrameView, Vec2};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const USAGE: &str = "Usage: player PACKAGE_DIR [MOTION] [--canvas WIDTHxHEIGHT] [--interpolate]";

fn canvas(value: &str) -> Result<Bounds2> {
    let (width, height) = value.split_once('x').ok_or(USAGE)?;
    let w = width.parse::<u32>()? as f32;
    let h = height.parse::<u32>()? as f32;
    if w == 0. || h == 0. {
        return Err("Canvas dimensions must be positive".into());
    }
    Ok(Bounds2::new(Vec2::new(-w / 2., -h / 2.), Vec2::new(w, h)))
}

fn fit(frame: RenderFrameView<'_>) -> Option<Bounds2> {
    let mut points = frame
        .draws()
        .flat_map(|draw| draw.positions.iter().copied());
    let first = points.next()?;
    let b = points.fold(Bounds2::from_point(first), Bounds2::include);
    (!b.is_empty()).then(|| b.grow(b.size.x.max(b.size.y) * 0.025))
}

fn viewport(bounds: Bounds2, target_extent: Vec2) -> ViewportConfig {
    let scale = (target_extent.x / bounds.size.x).min(target_extent.y / bounds.size.y);
    let cx = bounds.position.x + bounds.size.x * 0.5;
    let cy = bounds.position.y + bounds.size.y * 0.5;
    ViewportConfig {
        transform: Affine2 {
            a: Vec2::new(scale, 0.),
            b: Vec2::new(0., -scale),
            origin: Vec2::new(
                target_extent.x * 0.5 - scale * cx,
                target_extent.y * 0.5 + scale * cy,
            ),
        },
        target_extent,
        mask_scale: scale.into(),
    }
}

pub fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let dir = PathBuf::from(args.next().ok_or(USAGE)?);
    if dir.as_os_str() == "--help" {
        println!("{USAGE}");
        return Ok(());
    }
    let mut motion = None;
    let mut fixed = None;
    let mut interpolate = false;
    while let Some(arg) = args.next() {
        if arg == "--interpolate" {
            interpolate = true;
        } else if arg == "--canvas" && fixed.is_none() {
            fixed = Some(canvas(
                args.next()
                    .as_deref()
                    .and_then(|s| s.to_str())
                    .ok_or(USAGE)?,
            )?);
        } else if motion.is_none() {
            motion = Some(arg.into_string().map_err(|_| USAGE)?);
        } else {
            return Err(USAGE.into());
        }
    }

    let (game, pngs) = GameModel::load(&dir)?;
    let clips: Vec<_> = game.model.motions().collect();
    if clips.is_empty() {
        return Err("The package contains no motions".into());
    }
    let initial = if let Some(name) = motion {
        let handle = game
            .model
            .motion(&name)
            .or_else(|_| game.model.motion_by_name(&name))?;
        clips
            .iter()
            .position(|(h, _)| *h == handle)
            .ok_or("Unknown motion")?
    } else {
        0
    };

    let ctx = MetalContext::new()?;
    // Different logical texture IDs can share one PNG and one Metal texture.
    let mut assets = HashMap::new();
    for (t, png) in game.textures().iter().zip(pngs) {
        if let std::collections::hash_map::Entry::Vacant(entry) = assets.entry(t.payload) {
            let image = decode_png_bounded(&png, (t.width, t.height), Default::default())?;
            let mips = straight_rgba_mipmaps(t.width, t.height, &image.rgba);
            entry.insert(ctx.upload_rgba8(t.width, t.height, &image.rgba, &mips)?);
        }
    }
    let catalog = MetalTextureCatalog::new(
        game.textures()
            .iter()
            .map(|t| {
                (
                    t.id.clone(),
                    MetalTexture {
                        view: assets[&t.payload].as_ref(),
                        width: t.width,
                        height: t.height,
                    },
                )
            })
            .collect(),
    );
    eprintln!(
        "{} on {} ({} motions, {} textures)",
        dir.display(),
        ctx.name(),
        clips.len(),
        assets.len()
    );

    let layer = metal::MetalLayer::new();
    layer.set_device(ctx.device());
    layer.set_pixel_format(metal::MTLPixelFormat::BGRA8Unorm);
    layer.set_framebuffer_only(false);
    layer.set_presents_with_transaction(false);
    let mut renderer: Option<MetalRenderer> = None;
    let mut active = None;
    let mut timeline = game.model.timeline();
    let mut camera = fixed;
    let title = dir.file_name().unwrap_or_default().to_string_lossy();
    window::run(&title, &layer, &clips, initial, |index, tick| {
        let (handle, plan) = clips[index];
        if active != Some(handle) {
            timeline = game.model.timeline();
            timeline.schedule(0., Activation::immediate(handle))?;
            camera = fixed;
            active = Some(handle);
            eprintln!("Playing {} ({:.2}s)", plan.name(), plan.duration());
        }
        // Timeline activates the motion on the first 60 Hz update at local time zero.
        let frame = if interpolate {
            timeline.advance_interpolated_tick(tick + 1)?
        } else {
            timeline.advance_to((tick + 1) as f64 / 60.)?
        };
        if camera.is_none() {
            camera = fit(frame);
        }
        let Some(drawable) = layer.next_drawable() else {
            return Ok(false);
        };
        let out = drawable.texture();
        let target = MetalTargetConfig {
            width: out.width() as u32,
            height: out.height() as u32,
            format: out.pixel_format(),
        };
        let first = renderer.is_none();
        let renderer = match &mut renderer {
            Some(r) => r,
            None => renderer.insert(MetalRenderer::new(&ctx, target)?),
        };
        if renderer.target() != target {
            renderer.resize(target)?;
        }
        let extent = Vec2::new(target.width as f32, target.height as f32);
        renderer.sync_playback(frame, &catalog)?;
        renderer.update_view(viewport(
            camera.unwrap_or(Bounds2::new(Vec2::default(), extent)),
            extent,
        ))?;
        let cmd = ctx.queue().new_command_buffer();
        let stats = renderer.encode(cmd, out, MetalOutputMode::Replace, &catalog)?;
        cmd.present_drawable(drawable);
        cmd.commit();
        if first {
            cmd.wait_until_completed();
            if cmd.status() != metal::MTLCommandBufferStatus::Completed {
                return Err("Metal failed to present the first frame".into());
            }
            eprintln!(
                "{}x{}, {} draw calls",
                target.width, target.height, stats.draw_calls
            );
        }
        Ok(true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centered_canvas_preserves_aspect_ratio_and_flips_y() {
        let view = viewport(canvas("800x400").unwrap(), Vec2::new(600., 600.));
        assert_eq!(view.transform.origin, Vec2::new(300., 300.));
        assert_eq!(view.transform.a.x, 0.75);
        assert_eq!(view.transform.b.y, -0.75);
        assert!(canvas("0x100").is_err());
    }
}
