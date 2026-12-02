//! Disk resource validation and lazily encoded in-memory draft textures.

use crate::filesystem as io;
use crate::resources::{content_sha256, decode_png, AssetData, TextureData};
use crate::{ImageMemoryBudget, ImageMemoryReservation};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zipzi_core::{ImageAsset, Status};

mod texture;
pub use texture::{read_project_texture_bounded, VerifiedTexture};

pub fn read_project_asset(root: &Path, asset: &ImageAsset) -> Result<AssetData, Status> {
    read_project_asset_if_changed(root, asset, None).map(|data| data.unwrap())
}

/// Skip PNG decoding only when these exact bytes have already been validated.
/// Cached dimensions are checked against current metadata before skipping decode.
pub fn read_project_asset_if_changed(
    root: &Path,
    asset: &ImageAsset,
    validated_image: Option<(&str, u32, u32)>,
) -> Result<Option<AssetData>, Status> {
    let source_path = asset_path(root, asset)?;

    let bytes = fs::read(&source_path)
        .map_err(|e| Status::error("PROJECT_IO", format!("{}: {}", asset.id, e)))?;

    if let Some((hash, width, height)) = validated_image {
        if width == asset.content.as_ref().unwrap().width
            && height == asset.content.as_ref().unwrap().height
            && (asset.content.as_ref().unwrap().sha256.is_empty()
                || asset.content.as_ref().unwrap().sha256 == hash)
            && content_sha256(&bytes) == hash
        {
            return Ok(None);
        }
    }

    let data = decode_png(&bytes).map_err(|mut s| {
        s.message = format!("{}: {}", asset.id, s.message);
        s
    })?;

    if data.width != asset.content.as_ref().unwrap().width
        || data.height != asset.content.as_ref().unwrap().height
    {
        return Err(Status::error(
            "RESOURCE_DIMENSIONS",
            format!("{}: PNG dimensions differ from metadata", asset.id),
        ));
    }

    if !asset.content.as_ref().unwrap().sha256.is_empty()
        && data.sha256 != asset.content.as_ref().unwrap().sha256
    {
        return Err(Status::error(
            "RESOURCE_HASH",
            format!("{}: PNG differs from saved SHA-256", asset.id),
        ));
    }

    Ok(Some(data))
}

pub(super) struct MemoryAsset {
    pub(super) texture: TextureData,
    pub(super) png: Mutex<Option<Arc<VerifiedAsset>>>,
    /// Source PNG length, or the encoder output bound for generated pixels.
    png_size_bound: usize,
    pub(super) budget: crate::ImageMemoryBudget,
}

impl MemoryAsset {
    pub(super) fn encoded_png(&self) -> Result<Arc<VerifiedAsset>, Status> {
        let mut cache = self.png.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(png) = cache.as_ref() {
            return Ok(png.clone());
        }
        // Cap the output for zlib, row filters and PNG chunk framing. Admit
        // the streaming encoder's workspace and the output buffer separately.
        let bound = self.png_size_bound;
        let mut output = BoundedPng {
            bytes: Vec::new(),
            limit: bound,
            budget: &self.budget,
            storage: self.budget.reserve(0)?,
            error: None,
        };
        let encoded = {
            // The compressor and its chunk buffers have fixed workspace.
            // PNG filtering also needs the current, previous and filtered rows.
            let _workspace = self
                .budget
                .reserve((512 << 10) + self.texture.width as usize * 12)?;
            (|| -> Result<(), png::EncodingError> {
                let mut encoder =
                    png::Encoder::new(&mut output, self.texture.width, self.texture.height);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder.set_filter(png::FilterType::Paeth);
                let mut writer = encoder.write_header()?;
                let mut stream = writer.stream_writer()?;
                stream.write_all(&self.texture.rgba)?;
                stream.finish()?;
                writer.finish()
            })()
        };
        // png 0.17 can discard errors from the final IDAT write during drop.
        if let Some(error) = output.error {
            return Err(error);
        }
        encoded.map_err(|e| Status::error("PNG_ENCODE", e.to_string()))?;
        let reservation = self.budget.reserve(output.bytes.len())?;
        let bytes: Arc<[u8]> = output.bytes.into();
        drop(output.storage);
        reservation.commit(&bytes, crate::ImageBufferKind::Png)?;
        let result = Arc::new(VerifiedAsset {
            sha256: content_sha256(&bytes),
            bytes,
        });
        *cache = Some(result.clone());
        Ok(result)
    }
}

pub(super) struct VerifiedAsset {
    pub(super) bytes: Arc<[u8]>,
    pub(super) sha256: String,
}

pub(crate) fn asset_path(root: &Path, asset: &ImageAsset) -> Result<PathBuf, Status> {
    let content = asset.image_content()?;
    let path = Path::new(&content.source);
    if path.is_absolute() {
        return io::local_path(path);
    }
    if !crate::resources::is_valid_asset_path(&asset.content.as_ref().unwrap().source) {
        return Err(Status::error(
            "INVALID_PATH",
            &asset.content.as_ref().unwrap().source,
        ));
    }
    let root = io::local_path(root)?;
    let resolved = io::local_path(&root.join(path))?;
    if !resolved.starts_with(&root) {
        return Err(Status::error(
            "INVALID_PATH",
            "Asset escapes the project root",
        ));
    }
    Ok(resolved)
}

/// Validated immutable pixels and encoded bytes, prepared without an editing session.
#[derive(Clone)]
pub struct PreparedImageContent {
    memory: Arc<MemoryAsset>,
    content: zipzi_core::ImageContent,
}
impl std::fmt::Debug for PreparedImageContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedImageContent")
            .field("content", &self.content)
            .finish_non_exhaustive()
    }
}
impl PreparedImageContent {
    pub(crate) fn png_size_bound(&self) -> usize {
        self.memory.png_size_bound
    }
    pub(crate) fn encoded_png(&self) -> Result<(Arc<[u8]>, String), Status> {
        self.validate_metadata()?;
        let png = self.memory.encoded_png()?;
        Ok((png.bytes.clone(), png.sha256.clone()))
    }
    pub fn texture(&self) -> TextureData {
        self.memory.texture.clone()
    }
    pub(crate) fn unpremultiply(&self) -> Result<Self, Status> {
        let texture = &self.memory.texture;
        let budget = &self.memory.budget;
        let reservation = budget.reserve(texture.rgba.len())?;
        let mut rgba: Arc<[u8]> = Arc::from(texture.rgba.as_ref());
        for pixel in Arc::get_mut(&mut rgba).unwrap().chunks_exact_mut(4) {
            let alpha = u32::from(pixel[3]);
            if alpha == 0 {
                pixel[..3].fill(0);
            } else if alpha < 255 {
                for c in &mut pixel[..3] {
                    *c = ((u32::from(*c) * 255 + alpha / 2) / alpha).min(255) as u8;
                }
            }
        }
        reservation.commit(&rgba, crate::ImageBufferKind::Rgba)?;
        // Saving must encode the normalized pixels, including after a native reopen.
        Self::from_rgba(texture.width, texture.height, rgba, budget)
    }
    pub fn with_budget(&self, budget: &crate::ImageMemoryBudget) -> Result<Self, Status> {
        Ok(Self::with_budget_many(std::slice::from_ref(self), budget)?
            .pop()
            .unwrap())
    }
    pub fn with_budget_many(
        images: &[Self],
        budget: &crate::ImageMemoryBudget,
    ) -> Result<Vec<Self>, Status> {
        let captured: Vec<_> = images
            .iter()
            .map(|image| {
                (
                    image.memory.texture.clone(),
                    image
                        .memory
                        .png
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .clone(),
                )
            })
            .collect();
        let mut buffers = Vec::new();
        for (texture, png) in &captured {
            buffers.push((&texture.rgba, crate::ImageBufferKind::Rgba));
            if let Some(png) = png {
                buffers.push((&png.bytes, crate::ImageBufferKind::Png));
            }
        }
        budget.track_buffers(&buffers)?;
        Ok(images
            .iter()
            .zip(captured)
            .map(|(image, (texture, png))| {
                if image.memory.budget.same_pool(budget) {
                    image.clone()
                } else {
                    Self {
                        content: image.content.clone(),
                        memory: Arc::new(MemoryAsset {
                            texture,
                            png_size_bound: image.png_size_bound(),
                            png: Mutex::new(png),
                            budget: budget.clone(),
                        }),
                    }
                }
            })
            .collect())
    }
    pub fn content(&self) -> &zipzi_core::ImageContent {
        &self.content
    }
    pub fn read_asset(&self) -> Result<AssetData, Status> {
        if self.content.width != self.memory.texture.width
            || self.content.height != self.memory.texture.height
        {
            return Err(Status::error("RESOURCE_DIMENSIONS", &self.content.source));
        }
        let png = self.memory.encoded_png()?;
        if !self.content.sha256.is_empty() && self.content.sha256 != png.sha256 {
            return Err(Status::error("RESOURCE_HASH", &self.content.source));
        }
        Ok(AssetData {
            bytes: png.bytes.to_vec(),
            rgba: self.memory.texture.rgba.to_vec(),
            width: self.memory.texture.width,
            height: self.memory.texture.height,
            sha256: png.sha256.clone(),
        })
    }
}
pub fn prepare_image_content(path: &Path) -> Result<PreparedImageContent, Status> {
    prepare_image_content_with_budget(path, &crate::ImageMemoryBudget::default())
}
pub fn prepare_image_content_with_budget(
    path: &Path,
    budget: &crate::ImageMemoryBudget,
) -> Result<PreparedImageContent, Status> {
    use std::io::Read;
    if !path.is_absolute() {
        return Err(Status::error("INVALID_PATH", "PNG source must be absolute"));
    }
    let file = fs::File::open(path).map_err(|e| Status::error("RESOURCE_IO", e.to_string()))?;
    let length = file
        .metadata()
        .map_err(|e| Status::error("RESOURCE_IO", e.to_string()))?
        .len();
    if length > 64 * 1024 * 1024 {
        return Err(Status::error("CAPACITY", "PNG source exceeds 64 MiB"));
    }
    let encoded = budget.reserve((length as usize).saturating_mul(2))?;
    let mut bytes = Vec::new();
    file.take(length + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Status::error("RESOURCE_IO", e.to_string()))?;
    if bytes.len() as u64 != length {
        return Err(Status::error("RESOURCE_IO", "PNG changed while preparing"));
    }
    let bytes: Arc<[u8]> = bytes.into();
    encoded.commit(&bytes, crate::ImageBufferKind::Png)?;
    prepare_png_content(bytes, budget)
}
/// Decode immutable in-memory PNG bytes under the same allocation budget as
/// file preparation. Input Arc ownership pins the encoded source during decode.
pub fn prepare_png_content(
    bytes: Arc<[u8]>,
    budget: &crate::ImageMemoryBudget,
) -> Result<PreparedImageContent, Status> {
    if bytes.len() > 64 << 20 {
        return Err(Status::error("CAPACITY", "PNG source exceeds 64 MiB"));
    }
    budget.track(&bytes, crate::ImageBufferKind::Png)?;
    if bytes.get(..8) != Some(b"\x89PNG\r\n\x1a\n") || bytes.len() < 24 {
        return Err(Status::error("INVALID_IMAGE", "Invalid PNG header"));
    }
    let width = u32::from_be_bytes(bytes[16..20].try_into().unwrap());
    let height = u32::from_be_bytes(bytes[20..24].try_into().unwrap());
    let size = rgba_size(width, height)?;
    let pixels = budget.reserve(size.saturating_mul(2))?;
    let data = zipzi_core::image::decode_png(&bytes)?;
    let rgba: Arc<[u8]> = data.rgba.into();
    pixels.commit(&rgba, crate::ImageBufferKind::Rgba)?;
    let sha256 = content_sha256(&bytes);
    Ok(PreparedImageContent::from_decoded_png(
        bytes, sha256, width, height, rgba, budget,
    ))
}

impl PreparedImageContent {
    /// Assemble the owned result of PNG validation and budget admission.
    pub(crate) fn from_decoded_png(
        bytes: Arc<[u8]>,
        sha256: String,
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        budget: &crate::ImageMemoryBudget,
    ) -> Self {
        Self {
            content: zipzi_core::ImageContent {
                source: format!("assets/.memory-loaded/{sha256}.png"),
                width,
                height,
                sha256: sha256.clone(),
            },
            memory: Arc::new(MemoryAsset {
                texture: TextureData {
                    rgba,
                    width,
                    height,
                    cache_key: format!("png:{sha256}"),
                },
                png_size_bound: bytes.len(),
                png: Mutex::new(Some(Arc::new(VerifiedAsset { bytes, sha256 }))),
                budget: budget.clone(),
            }),
        }
    }
}
pub(crate) fn rgba_size(width: u32, height: u32) -> Result<usize, Status> {
    let size = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(4));
    if width == 0
        || height == 0
        || width > 16384
        || height > 16384
        || size.is_none_or(|n| n > 256 * 1024 * 1024)
    {
        return Err(Status::error(
            "INVALID_IMAGE",
            "Invalid or excessive RGBA dimensions",
        ));
    }
    Ok(size.unwrap())
}
impl PreparedImageContent {
    pub fn from_rgba_bytes(
        width: u32,
        height: u32,
        rgba: Vec<u8>,
        budget: &crate::ImageMemoryBudget,
    ) -> Result<Self, Status> {
        if rgba_size(width, height)? != rgba.len() {
            return Err(Status::error(
                "INVALID_IMAGE",
                "RGBA length differs from dimensions",
            ));
        }
        let reservation = budget.reserve(rgba.len().saturating_mul(2))?;
        #[cfg(feature = "bench-instrumentation")]
        crate::resource_budget::record_rgba_copy(rgba.len());
        let rgba: Arc<[u8]> = rgba.into();
        reservation.commit(&rgba, crate::ImageBufferKind::Rgba)?;
        Self::from_rgba(width, height, rgba, budget)
    }
    /// Callers owning input pixels pay no additional copy. Host-created input
    /// buffers should reserve before decoding/allocating, then commit the lease.
    pub fn from_rgba(
        width: u32,
        height: u32,
        rgba: Arc<[u8]>,
        budget: &crate::ImageMemoryBudget,
    ) -> Result<Self, Status> {
        if rgba_size(width, height)? != rgba.len() {
            return Err(Status::error(
                "INVALID_IMAGE",
                "RGBA length differs from dimensions",
            ));
        }
        budget.track(&rgba, crate::ImageBufferKind::Rgba)?;
        let key = format!("{width}x{height}-{}", content_sha256(&rgba));
        let raw = rgba.len().saturating_add(height as usize);
        Ok(Self {
            content: zipzi_core::ImageContent {
                source: format!("assets/.memory-generated/{key}.png"),
                width,
                height,
                sha256: String::new(),
            },
            memory: Arc::new(MemoryAsset {
                texture: TextureData {
                    rgba,
                    width,
                    height,
                    cache_key: format!("generated:{key}"),
                },
                png_size_bound: raw.saturating_add(raw / 100).saturating_add(1024),
                png: Mutex::new(None),
                budget: budget.clone(),
            }),
        })
    }
}
struct BoundedPng<'a> {
    bytes: Vec<u8>,
    limit: usize,
    budget: &'a ImageMemoryBudget,
    storage: ImageMemoryReservation,
    error: Option<Status>,
}
impl BoundedPng<'_> {
    fn append(&mut self, bytes: &[u8]) -> Result<(), Status> {
        let required = self
            .bytes
            .len()
            .checked_add(bytes.len())
            .filter(|&len| len <= self.limit)
            .ok_or_else(|| Status::error("PNG_ENCODE", "PNG exceeds encoding capacity"))?;
        if required > self.bytes.capacity() {
            let capacity = required.max(self.bytes.capacity() * 2).min(self.limit);
            // Both allocations can coexist while Vec grows.
            let storage = self.budget.reserve(capacity)?;
            self.bytes
                .try_reserve_exact(capacity - self.bytes.len())
                .map_err(|e| Status::error("PNG_ENCODE", e.to_string()))?;
            self.storage = storage;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(())
    }
}
impl Write for BoundedPng<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self.error.is_none() {
            match self.append(bytes) {
                Ok(()) => return Ok(bytes.len()),
                Err(error) => self.error = Some(error),
            }
        }
        Err(std::io::Error::other("PNG output failed"))
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Pin verified on-disk PNG bytes and pixels without installing a registry entry.
/// The descriptor remains the captured source, independent of later file writes.
pub fn prepare_project_image(
    root: &Path,
    asset: &ImageAsset,
    budget: &crate::ImageMemoryBudget,
) -> Result<PreparedImageContent, Status> {
    let path = asset_path(root, asset)?;
    let mut image = prepare_image_content_with_budget(&path, budget)?;
    let content = asset
        .content
        .as_ref()
        .ok_or_else(|| Status::error("MISSING_CONTENT", &asset.id))?;
    if image.content.width != content.width || image.content.height != content.height {
        return Err(Status::error("RESOURCE_DIMENSIONS", &asset.id));
    }
    if !content.sha256.is_empty() && image.content.sha256 != content.sha256 {
        return Err(Status::error("RESOURCE_HASH", &asset.id));
    }
    image.content = content.clone();
    Ok(image)
}
