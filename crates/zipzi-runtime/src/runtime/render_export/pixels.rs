//! Color conversion at the boundary of the renderer's premultiplied sRGB frame.
use crate::{Cancellation, Result};

pub(super) fn srgb_to_linear(value: f32) -> f32 {
    if value <= 0.04045 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn linear_to_srgb(value: f32) -> f32 {
    if value <= 0.0031308 {
        value * 12.92
    } else {
        1.055 * value.powf(1. / 2.4) - 0.055
    }
}

pub(super) fn straighten(
    bytes: &mut [u8],
    background: Option<[u8; 3]>,
    cancel: &Cancellation,
) -> Result<()> {
    let linear =
        background.map(|_| std::array::from_fn::<_, 256, _>(|v| srgb_to_linear(v as f32 / 255.)));
    for chunk in bytes.chunks_mut(64 << 10) {
        cancel.check()?;
        for px in chunk.chunks_exact_mut(4) {
            let alpha = px[3];
            if alpha == 255 {
                continue;
            }
            if alpha == 0 {
                px[..3].copy_from_slice(&background.unwrap_or([0; 3]));
            } else {
                let alpha16 = u16::from(alpha);
                for channel in 0..3 {
                    let value =
                        ((u16::from(px[channel]) * 255 + alpha16 / 2) / alpha16).min(255) as u8;
                    px[channel] = if let (Some(background), Some(linear)) = (background, &linear) {
                        let opacity = f32::from(alpha) / 255.;
                        let composed = linear[value as usize] * opacity
                            + linear[background[channel] as usize] * (1. - opacity);
                        (linear_to_srgb(composed) * 255.).round() as u8
                    } else {
                        value
                    };
                }
            }
            if background.is_some() {
                px[3] = 255;
            }
        }
    }
    Ok(())
}

/// Convert rendered pixels to a single reusable limited-range NV12 buffer.
pub(super) struct MoviePixels {
    width: usize,
    height: usize,
    // Index with alpha followed by the renderer's premultiplied component.
    gamma: Vec<[f32; 3]>,
    bytes: Vec<u8>,
}

impl MoviePixels {
    pub fn new(spec: super::movie::Spec) -> Result<Self> {
        let srgb = std::array::from_fn::<_, 256, _>(|v| srgb_to_linear(v as f32 / 255.));
        let background = spec.background.map(|v| srgb[v as usize]);
        let mut gamma = Vec::with_capacity(256 * 256);
        for alpha in 0..256 {
            let coverage = alpha as f32 / 255.;
            for value in 0..256 {
                let scene = if alpha == 0 {
                    0.
                } else {
                    srgb[((value * 255 + alpha / 2) / alpha).min(255)]
                };
                gamma.push(
                    background
                        .map(|base| linear_to_srgb(scene * coverage + base * (1. - coverage))),
                );
            }
        }
        Ok(Self {
            width: spec.width as usize,
            height: spec.height as usize,
            gamma,
            bytes: vec![0; spec.nv12_len()?],
        })
    }

    pub fn convert(&mut self, rgba: &[u8], cancel: &Cancellation) -> Result<&[u8]> {
        let width = self.width;
        let (luma, chroma) = self.bytes.split_at_mut(width * self.height);
        for y in (0..self.height).step_by(2) {
            cancel.check()?;
            for x in (0..width).step_by(2) {
                let first = y * width + x;
                let mut cb = 0.;
                let mut cr = 0.;
                for index in [first, first + 1, first + width, first + width + 1] {
                    let pixel = &rgba[index * 4..][..4];
                    let alpha = usize::from(pixel[3]) * 256;
                    let r = self.gamma[alpha + usize::from(pixel[0])][0];
                    let g = self.gamma[alpha + usize::from(pixel[1])][1];
                    let b = self.gamma[alpha + usize::from(pixel[2])][2];
                    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
                    luma[index] = (16. + 219. * y).round().clamp(16., 235.) as u8;
                    cb += b - y;
                    cr += r - y;
                }
                let uv = y / 2 * width + x;
                chroma[uv] = (128. + 28. * cb / (1. - 0.0722)).round().clamp(16., 240.) as u8;
                chroma[uv + 1] = (128. + 28. * cr / (1. - 0.2126)).round().clamp(16., 240.) as u8;
            }
        }
        Ok(&self.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_alpha_is_straight_and_optional_background_composites_in_linear_light() {
        let pixels = [128, 0, 64, 128, 8, 9, 10, 0, 12, 34, 56, 255];
        let mut transparent = pixels;
        straighten(&mut transparent, None, &Cancellation::default()).unwrap();
        assert_eq!(transparent, [255, 0, 128, 128, 0, 0, 0, 0, 12, 34, 56, 255]);
        let mut opaque = pixels;
        straighten(&mut opaque, Some([0, 255, 0]), &Cancellation::default()).unwrap();
        assert_eq!(opaque, [188, 187, 93, 255, 0, 255, 0, 255, 12, 34, 56, 255]);
    }

    #[test]
    fn nv12_preserves_png_srgb_midtone_values_in_limited_range() {
        use zipzi_contract::render_export::{RenderCodec, RenderRate};
        let spec = super::super::movie::Spec {
            width: 2,
            height: 2,
            fps: RenderRate { num: 30, den: 1 },
            codec: RenderCodec::H264,
            bitrate: 500_000,
            background: [55; 3],
        };
        let mut colors = MoviePixels::new(spec).unwrap();
        let cancelled = Cancellation::default();
        let rgba = [
            0, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 255, 55, 55, 55, 255,
        ];
        let converted = colors.convert(&rgba, &cancelled).unwrap();
        assert_eq!(&converted[1..], &[16, 235, converted[0], 128, 128]);
        // sRGB 55 mapped to video range.
        assert_eq!(converted[0], 63);

        // Check opaque and translucent midtones against the actual PNG compositor.
        for (gray, alpha) in [(24, 255), (82, 255), (128, 255), (179, 255), (74, 128)] {
            let rgba = [gray, gray, gray, alpha].repeat(4);
            let mut png = rgba.clone();
            straighten(&mut png, Some(spec.background), &cancelled).unwrap();
            let limited = colors.convert(&rgba, &cancelled).unwrap();
            let expected = 16. + 219. * f32::from(png[0]) / 255.;
            assert!((f32::from(limited[0]) - expected).abs() <= 1.);
            assert_eq!(&limited[4..], &[128, 128]);
        }
    }
}
