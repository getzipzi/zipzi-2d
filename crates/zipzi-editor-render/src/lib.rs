//! Platform adapters for immutable Editor scene snapshots.
pub mod bone_icons;
pub mod canvas_overlay;
#[cfg(target_os = "macos")]
mod metal;
#[cfg(any(target_os = "macos", target_os = "windows", feature = "wgpu-backend"))]
mod scene_cache;
#[cfg(target_os = "macos")]
pub use metal::*;
#[cfg(any(target_os = "macos", target_os = "windows", feature = "wgpu-backend"))]
pub use scene_cache::SceneInput;
#[cfg(target_os = "macos")]
mod overlay;

#[cfg(feature = "wgpu-backend")]
mod wgpu;
#[cfg(feature = "wgpu-backend")]
pub use wgpu::{WgpuSceneRenderer, WgpuSubmittedFrame, WgpuTargetConfig};
#[cfg(feature = "wgpu-backend")]
mod wgpu_readback;
#[cfg(feature = "wgpu-backend")]
pub use wgpu_readback::WgpuImageReadback;
#[cfg(all(feature = "wgpu-backend", target_os = "macos"))]
mod wgpu_macos;
#[cfg(all(feature = "wgpu-backend", target_os = "macos"))]
pub use wgpu_macos::WgpuMetalSceneRenderer;

#[cfg(all(feature = "wgpu-backend", target_os = "windows"))]
mod wgpu_windows;
#[cfg(all(feature = "wgpu-backend", target_os = "windows"))]
pub use wgpu_windows::{WindowsPresenter, windows_context};

#[cfg(target_os = "windows")]
mod d3d11_preview;
#[cfg(target_os = "windows")]
pub use d3d11_preview::{D3d11Preview, RecordedD3d11Preview};
#[cfg(target_os = "windows")]
mod windows_preview;
#[cfg(target_os = "windows")]
pub use windows_preview::fit_windows_preview;

/// Stable identity used by both preview backends and their document cache owner.
pub fn scene_texture_key(source: &zipzi_editor_core::SceneTexture) -> String {
    format!("{}:{}:{}", source.cache_key, source.width, source.height)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverlayViewport {
    pub extent: [u32; 2],
    pub scale: f32,
    /// Logical window origin; the texture starts at floor(origin * scale).
    pub origin: [f32; 2],
}

mod overlay_data;
#[cfg(target_os = "windows")]
mod overlay_windows;
#[cfg(target_os = "windows")]
pub use overlay_windows::WindowsOverlayRenderer;
