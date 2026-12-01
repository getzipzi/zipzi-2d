//! Transparent image borders. Pixel rows have top-left origin and UVs have bottom-left origin.
use crate::TextureData;
use zipzi_core::{state::ConversionControl, Status, Vec2};

pub fn pad_texture_rgba(
    texture: &TextureData,
    uvs: &mut [Vec2],
    margins: [u32; 4],
    max_bytes: usize,
    control: &ConversionControl,
) -> Result<Option<TextureData>, Status> {
    let Some(padded) = PaddedTexture::new(texture, margins, max_bytes, control)? else {
        return Ok(None);
    };
    padded.remap_uvs(uvs)?;
    Ok(Some(padded.image))
}

/// Pixels and the UV transform shared by all regions using the padded page.
#[derive(Clone)]
pub struct PaddedTexture {
    pub image: TextureData,
    source: [u32; 2],
    offset: [u32; 2],
}
impl PaddedTexture {
    pub fn remap_uvs(&self, uvs: &mut [Vec2]) -> Result<(), Status> {
        if uvs.iter().any(|p| !(p.x.is_finite() && p.y.is_finite())) {
            return Err(Status::error("INVALID_UV", "Nonfinite source UV"));
        }
        let [w, h] = self.source.map(f64::from);
        let [left, bottom] = self.offset.map(f64::from);
        for uv in uvs {
            uv.x = ((f64::from(uv.x) * w + left) / f64::from(self.image.width)) as f32;
            uv.y = ((f64::from(uv.y) * h + bottom) / f64::from(self.image.height)) as f32;
        }
        Ok(())
    }

    pub fn new(
        texture: &TextureData,
        margins: [u32; 4],
        max_bytes: usize,
        control: &ConversionControl,
    ) -> Result<Option<Self>, Status> {
        control.check()?;
        if margins == [0; 4] {
            return Ok(None);
        }
        let [left, top, right, bottom] = margins;
        let large = || Status::error("AUTHORING_MEMORY_LIMIT", "Padded texture is too large");
        let width = texture
            .width
            .checked_add(left)
            .and_then(|w| w.checked_add(right))
            .ok_or_else(large)?;
        let height = texture
            .height
            .checked_add(top)
            .and_then(|h| h.checked_add(bottom))
            .ok_or_else(large)?;
        let pixels = u64::from(width) * u64::from(height);
        if width > 16384
            || height > 16384
            || pixels > 64 * 1024 * 1024
            || pixels * 4 > max_bytes as u64
        {
            return Err(large());
        }
        let source_row = texture.width as usize * 4;
        if source_row == 0
            || texture.height == 0
            || texture.rgba.len() != source_row * texture.height as usize
        {
            return Err(Status::error("INVALID_TEXTURE", "Incomplete source pixels"));
        }
        let mut bytes = vec![0; pixels as usize * 4];
        let dest_row = width as usize * 4;
        for (row, chunk) in texture.rgba.chunks_exact(source_row).enumerate() {
            control.check()?;
            let start = (row + top as usize) * dest_row + 4 * left as usize;
            bytes[start..start + source_row].copy_from_slice(chunk);
        }
        control.check()?;
        Ok(Some(Self {
            source: [texture.width, texture.height],
            offset: [left, bottom],
            image: TextureData {
                width,
                height,
                rgba: bytes.into(),
                cache_key: format!(
                    "{}:padding:{left}:{top}:{right}:{bottom}",
                    texture.cache_key
                ),
            },
        }))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn asymmetric_borders_preserve_pixels_and_uv_texels() {
        let src = TextureData {
            width: 1,
            height: 2,
            rgba: vec![1, 2, 3, 4, 5, 6, 7, 8].into(),
            cache_key: "source".into(),
        };
        let mut uv = [Vec2::new(0., 0.), Vec2::new(1., 1.)];
        let padded = pad_texture_rgba(&src, &mut uv, [1, 2, 3, 4], 256, &Default::default())
            .unwrap()
            .unwrap();
        assert_eq!((padded.width, padded.height), (5, 8));
        assert_eq!(&padded.rgba[44..48], &src.rgba[..4]);
        assert_eq!(&padded.rgba[64..68], &src.rgba[4..]);
        assert_eq!(uv, [Vec2::new(0.2, 0.5), Vec2::new(0.4, 0.75)]);
        let before = uv;
        assert!(pad_texture_rgba(&src, &mut uv, [u32::MAX; 4], 256, &Default::default()).is_err());
        assert_eq!(before, uv);
    }
}
