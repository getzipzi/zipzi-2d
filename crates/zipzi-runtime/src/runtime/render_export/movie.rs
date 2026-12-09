//! Host encoder selection. Both native writers accept limited-range NV12 with BT.709 primaries/matrix and the sRGB transfer function.
use super::{
    Cancellation, RenderCodec, RenderMovieConfig, RenderOutput, RenderQuality, RenderRate,
    RenderView,
};
use crate::{error, Result};
use std::path::Path;

#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "macos")]
pub(super) use apple::Writer;
#[cfg(target_os = "windows")]
pub(super) use windows::Writer;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(super) struct Writer;

#[derive(Clone, Copy)]
pub(super) struct Spec {
    pub width: u32,
    pub height: u32,
    pub fps: RenderRate,
    pub codec: RenderCodec,
    pub bitrate: u32,
    pub background: [u8; 3],
}

impl Spec {
    pub fn new(view: RenderView, fps: RenderRate, output: &RenderOutput) -> Result<Self> {
        let RenderOutput::Movie {
            codec,
            quality,
            bitrate,
            background,
        } = *output
        else {
            unreachable!("only movie outputs require a codec")
        };
        if bitrate == Some(0) {
            return Err(error(
                "INVALID_BITRATE",
                "The target video bitrate must be positive",
            ));
        }
        let bits_per_pixel = match (codec, quality) {
            (RenderCodec::H264, RenderQuality::Standard) => 0.1,
            (RenderCodec::H264, RenderQuality::High) => 0.18,
            (RenderCodec::Hevc, RenderQuality::Standard) => 0.075,
            (RenderCodec::Hevc, RenderQuality::High) => 0.13,
        };
        let pixels = f64::from(view.width) * f64::from(view.height);
        let fps_value = f64::from(fps.num) / f64::from(fps.den);
        let bitrate = bitrate.unwrap_or_else(|| {
            (pixels * fps_value * bits_per_pixel)
                .round()
                .clamp(250_000., 150_000_000.) as u32
        });
        Ok(Self {
            width: view.width,
            height: view.height,
            fps,
            codec,
            bitrate,
            background,
        })
    }

    pub fn config(self) -> RenderMovieConfig {
        RenderMovieConfig {
            codec: self.codec,
            profile: match self.codec {
                RenderCodec::H264 => "high",
                RenderCodec::Hevc => "main",
            }
            .into(),
            pixel_format: "yuv420p".into(),
            color: "bt709_srgb_limited".into(),
            bitrate: Some(self.bitrate),
        }
    }

    pub fn nv12_len(self) -> Result<usize> {
        let pixels = (self.width as usize)
            .checked_mul(self.height as usize)
            .ok_or_else(|| error("RESOURCE_LIMIT", "Movie frame size overflow"))?;
        pixels
            .checked_add(pixels / 2)
            .ok_or_else(|| error("RESOURCE_LIMIT", "Movie frame size overflow"))
    }
}

pub(super) fn probe(spec: Spec, cancel: &Cancellation) -> Result<()> {
    #[cfg(any(target_os = "macos", target_os = "windows"))]
    {
        let directory = tempfile::tempdir().map_err(|e| error("ENCODER_PROBE", &e.to_string()))?;
        let path = directory.path().join("probe.mp4");
        let mut writer = Writer::new(&path, spec)?;
        let mut bytes = vec![128; spec.nv12_len()?];
        bytes[..spec.width as usize * spec.height as usize].fill(16);
        writer.append(&bytes, 0, cancel)?;
        writer.append(&bytes, 1, cancel)?;
        writer.finish(2, cancel)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = (spec, cancel);
        Err(error(
            "ENCODER_UNAVAILABLE",
            "Host has no native MP4 encoder",
        ))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Writer {
    pub fn new(_: &Path, spec: Spec) -> Result<Self> {
        let _ = spec.fps;
        Err(error(
            "ENCODER_UNAVAILABLE",
            "Host has no native MP4 encoder",
        ))
    }
    pub fn append(&mut self, _: &[u8], _: u32, _: &Cancellation) -> Result<()> {
        unreachable!("no native encoder")
    }
    pub fn finish(self, _: u32, _: &Cancellation) -> Result<()> {
        unreachable!("no native encoder")
    }
}
