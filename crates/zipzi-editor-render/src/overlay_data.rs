//! Native canvas uniforms shared by Metal and D3D11.
use crate::OverlayViewport;
use anyhow::{Result, ensure};

#[repr(C)]
pub(super) struct Uniforms {
    pub viewport: [f32; 2],
    pub scale: f32,
    pub _padding: f32,
    pub origin: [f32; 2],
    pub texture_origin: [f32; 2],
}

pub(super) fn canvas_uniforms(viewport: OverlayViewport) -> Result<Uniforms> {
    let OverlayViewport {
        extent,
        scale,
        origin,
    } = viewport;
    ensure!(
        extent.iter().all(|v| (1..=16384).contains(v))
            && scale.is_finite()
            && scale > 0.
            && origin.iter().all(|v| v.is_finite()),
        "Invalid overlay viewport"
    );
    Ok(Uniforms {
        viewport: extent.map(|v| v as f32),
        scale,
        _padding: 0.,
        origin,
        texture_origin: origin.map(|v| (v * scale).floor()),
    })
}
