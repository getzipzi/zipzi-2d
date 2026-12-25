//! Import layered PSD artwork and [export] Zipzi documents to PSD.
//!
//! Import functions do no filesystem writes. For [`import_psd`], the caller must
//! publish every [`PngAsset::source`] with its bytes. [`import_psd_pixels`] leaves
//! PNG encoding and publication to the project store.

pub mod export;

mod bitmap_mask;
mod mask_preflight;

use ag_psd::psd::{BlendMode as PsdBlendMode, ColorMode, Layer, ReadOptions};
use ag_psd::{read_psd, PixelData};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fmt;
use std::io::Cursor;
use zipzi_core::state::{AssetContent, AssetRecord, DocumentBuilder, DocumentState};
use zipzi_core::types::{Appearance, BlendMode, Canvas, Mesh, Offscreen, Part, Vec2};

const MAX_FILE_BYTES: usize = 512 * 1024 * 1024;
// Layer pixels accumulate across the document, independently of canvas size.
// This is an advisory threshold, not a rejection limit for layered artwork.
const DECODED_WARNING_BYTES: usize = 512 * 1024 * 1024;
const MAX_PIXELS: u64 = 64_000_000;
// Leave integer priorities for slots inserted between imported layers.
const PSD_DRAW_ORDER_STEP: f32 = 10.0;
const MAX_LAYERS: usize = 8192;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportError {
    pub code: &'static str,
    pub message: String,
}

impl ImportError {
    fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

impl fmt::Display for ImportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ImportError {}

/// A PNG that must be written relative to the future project root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PngAsset {
    pub id: String,
    pub source: String,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub width: u32,
    pub height: u32,
    pub raster_layers: usize,
    pub groups: usize,
    pub warnings: Vec<String>,
}

pub struct ImportBundle {
    pub document: DocumentState,
    pub assets: Vec<PngAsset>,
    pub report: ImportReport,
}

/// Raster pixels owned by an unsaved draft. PNG encoding is left to the caller.
pub struct PixelAsset {
    pub id: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

pub struct PixelImportBundle {
    pub document: DocumentState,
    pub assets: Vec<PixelAsset>,
    pub report: ImportReport,
}

/// Parse an 8-bit RGB PSD. Raster layers become cropped PNGs and rectangular
/// meshes; groups become Parts. Layers are ordered from back to front.
pub fn import_psd(bytes: &[u8]) -> Result<ImportBundle, ImportError> {
    import_psd_with_masks(bytes, false)
}

/// Keep user bitmap masks as independently editable native mask meshes when requested.
/// The regular PSD entry point retains its baked-alpha behavior.
pub fn import_psd_with_masks(
    bytes: &[u8],
    preserve_masks: bool,
) -> Result<ImportBundle, ImportError> {
    let builder = parse_psd_limited(bytes, true, DECODED_WARNING_BYTES, None, preserve_masks)?;
    Ok(ImportBundle {
        document: builder
            .document
            .freeze()
            .map_err(|e| {
                ImportError::new("INVALID_DOCUMENT", format!("{}: {}", e.code, e.message))
            })?
            .state,
        assets: builder.assets,
        report: builder.report,
    })
}

/// Import directly into RGBA pixels without encoding PNGs. Asset SHA-256 fields
/// remain empty until the project store encodes and publishes the PNG bytes.
pub fn import_psd_pixels(bytes: &[u8]) -> Result<PixelImportBundle, ImportError> {
    let builder = parse_psd(bytes, false, DECODED_WARNING_BYTES)?;
    Ok(PixelImportBundle {
        document: builder
            .document
            .freeze()
            .map_err(|e| {
                ImportError::new("INVALID_DOCUMENT", format!("{}: {}", e.code, e.message))
            })?
            .state,
        assets: builder.pixels,
        report: builder.report,
    })
}

/// Strict host budget is checked by the PSD reader before allocating decoded
/// channel/pixel data. Standalone imports retain their advisory default policy.
pub fn import_psd_pixels_with_limit(
    bytes: &[u8],
    limit: usize,
) -> Result<PixelImportBundle, ImportError> {
    let builder = parse_psd_limited(bytes, false, DECODED_WARNING_BYTES, Some(limit), false)?;
    Ok(PixelImportBundle {
        document: builder
            .document
            .freeze()
            .map_err(|e| {
                ImportError::new("INVALID_DOCUMENT", format!("{}: {}", e.code, e.message))
            })?
            .state,
        assets: builder.pixels,
        report: builder.report,
    })
}
fn parse_psd(
    bytes: &[u8],
    encode_pngs: bool,
    decoded_warning_bytes: usize,
) -> Result<Builder, ImportError> {
    parse_psd_limited(bytes, encode_pngs, decoded_warning_bytes, None, false)
}
fn parse_psd_limited(
    bytes: &[u8],
    encode_pngs: bool,
    decoded_warning_bytes: usize,
    decoded_limit: Option<usize>,
    preserve_masks: bool,
) -> Result<Builder, ImportError> {
    preflight(bytes)?;
    mask_preflight::check(bytes)?;
    let options = ReadOptions {
        skip_composite_image_data: Some(true),
        use_image_data: Some(true),
        total_memory_limit: decoded_limit,
        ..ReadOptions::default()
    };
    let mut psd = read_psd(bytes, &options).map_err(|error| {
        ImportError::new(
            if matches!(error, ag_psd::ReadError::ExceededMemoryLimit { .. }) {
                "RESOURCE_BUDGET_EXCEEDED"
            } else {
                "INVALID_PSD"
            },
            error.to_string(),
        )
    })?;
    if psd.color_mode != Some(ColorMode::Rgb) || psd.bits_per_channel != Some(8.0) {
        return Err(ImportError::new(
            "UNSUPPORTED_PSD",
            "Only 8-bit RGB PSD files are supported",
        ));
    }
    let width = dimension(psd.width, "width")?;
    let height = dimension(psd.height, "height")?;
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err(ImportError::new(
            "PSD_LIMIT",
            "Canvas exceeds 64 megapixels",
        ));
    }

    let fingerprint: [u8; 32] = Sha256::digest(bytes).into();
    let document = DocumentState::new(
        stable_id(&fingerprint, "document", 0),
        Canvas::new(
            width as f32,
            height as f32,
            Vec2::new(width as f32 / 2.0, height as f32 / 2.0),
            100.0,
        )
        .into(),
    )
    .map_err(|e| ImportError::new("INVALID_DOCUMENT", e.message))?
    .builder();
    let mut builder = Builder {
        document,
        assets: Vec::new(),
        pixels: Vec::new(),
        encode_pngs,
        preserve_masks,
        report: ImportReport {
            width,
            height,
            raster_layers: 0,
            groups: 0,
            warnings: Vec::new(),
        },
        fingerprint,
        next_id: 0,
        seen_layers: 0,
        decoded_bytes: 0,
        used_mesh_runtime_ids: HashSet::new(),
    };
    let root = stable_id(&fingerprint, "psd-root-part", 0);
    builder
        .document
        .create_part(Part {
            id: root.clone(),
            // Distinguish the import container from a user folder named PSD.
            runtime_id: format!("Part_PSDRoot_{}", root.replace('-', "")),
            name: "PSD".into(),
            ..Part::default()
        })
        .map_err(|e| ImportError::new("INVALID_DOCUMENT", e.message))?;
    builder.visit_layers(psd.children.as_deref_mut().unwrap_or_default(), &root)?;
    if builder.report.raster_layers == 0 {
        return Err(ImportError::new(
            "EMPTY_PSD",
            "PSD contains no raster layers",
        ));
    }
    builder
        .document
        .validate_candidate()
        .map_err(|e| ImportError::new("INVALID_DOCUMENT", e.message))?;
    if builder.decoded_bytes > decoded_warning_bytes {
        builder.report.warnings.push(format!(
            "PSD layer pixels use {:.1} MiB, exceeding the {:.1} MiB recommended budget; import continued",
            builder.decoded_bytes as f64 / (1024.0 * 1024.0),
            decoded_warning_bytes as f64 / (1024.0 * 1024.0),
        ));
    }
    Ok(builder)
}

fn preflight(bytes: &[u8]) -> Result<(), ImportError> {
    if bytes.len() < 26 || &bytes[..4] != b"8BPS" || bytes[4..6] != [0, 1] {
        return Err(ImportError::new(
            "INVALID_PSD",
            "Expected a PSD version 1 header",
        ));
    }
    if bytes.len() > MAX_FILE_BYTES {
        return Err(ImportError::new("PSD_LIMIT", "PSD exceeds 512 MiB"));
    }
    let height = u32::from_be_bytes(bytes[14..18].try_into().unwrap());
    let width = u32::from_be_bytes(bytes[18..22].try_into().unwrap());
    if width == 0
        || height == 0
        || width > 30_000
        || height > 30_000
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(ImportError::new(
            "PSD_LIMIT",
            "PSD canvas dimensions are outside the supported range",
        ));
    }
    if bytes[22..24] != [0, 8] || bytes[24..26] != [0, 3] {
        return Err(ImportError::new(
            "UNSUPPORTED_PSD",
            "Only 8-bit RGB PSD files are supported",
        ));
    }
    Ok(())
}

fn dimension(value: f64, field: &str) -> Result<u32, ImportError> {
    if !value.is_finite() || value.fract() != 0.0 || !(1.0..=30_000.0).contains(&value) {
        return Err(ImportError::new("INVALID_PSD", format!("Invalid {field}")));
    }
    Ok(value as u32)
}

fn coordinate(value: Option<f64>, field: &str) -> Result<f32, ImportError> {
    let value = value.ok_or_else(|| ImportError::new("INVALID_PSD", format!("Missing {field}")))?;
    if !value.is_finite() || value.fract() != 0.0 || value.abs() > 1_000_000.0 {
        return Err(ImportError::new("INVALID_PSD", format!("Invalid {field}")));
    }
    Ok(value as f32)
}

fn check(result: Result<(), zipzi_core::Status>) -> Result<(), ImportError> {
    result.map_err(|e| ImportError::new("INVALID_DOCUMENT", format!("{}: {}", e.code, e.message)))
}

fn stable_id(fingerprint: &[u8; 32], kind: &str, ordinal: usize) -> String {
    let digest = Sha256::new()
        .chain_update(fingerprint)
        .chain_update(kind.as_bytes())
        .chain_update(ordinal.to_be_bytes())
        .finalize();
    let mut id = [0u8; 16];
    id.copy_from_slice(&digest[..16]);
    id[6] = (id[6] & 0x0f) | 0x40;
    id[8] = (id[8] & 0x3f) | 0x80;
    format!(
        "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        u32::from_be_bytes(id[0..4].try_into().unwrap()),
        u16::from_be_bytes(id[4..6].try_into().unwrap()),
        u16::from_be_bytes(id[6..8].try_into().unwrap()),
        u16::from_be_bytes(id[8..10].try_into().unwrap()),
        u64::from_be_bytes([0, 0, id[10], id[11], id[12], id[13], id[14], id[15]])
    )
}

struct Builder {
    document: DocumentBuilder,
    assets: Vec<PngAsset>,
    pixels: Vec<PixelAsset>,
    encode_pngs: bool,
    preserve_masks: bool,
    report: ImportReport,
    fingerprint: [u8; 32],
    next_id: usize,
    seen_layers: usize,
    decoded_bytes: usize,
    used_mesh_runtime_ids: HashSet<String>,
}

impl Builder {
    fn id(&mut self, kind: &str) -> String {
        let id = stable_id(&self.fingerprint, kind, self.next_id);
        self.next_id += 1;
        id
    }

    fn store_image(&mut self, name: &str, image: PixelData) -> Result<String, ImportError> {
        let asset_id = self.id("asset");
        let source = format!("assets/{asset_id}.png");
        let png = self.encode_pngs.then(|| encode_png(&image)).transpose()?;
        let result = self.document.create_asset(AssetRecord {
            id: asset_id.clone(),
            name: name.into(),
            content: AssetContent::Unresolved {
                source: source.clone(),
            },
        });
        check(result)?;
        if let Some(bytes) = png {
            self.assets.push(PngAsset {
                id: asset_id.clone(),
                source,
                bytes,
            });
        } else {
            self.pixels.push(PixelAsset {
                id: asset_id.clone(),
                width: image.width,
                height: image.height,
                rgba: image.data,
            });
        }

        Ok(asset_id)
    }

    fn mesh_runtime_id(&mut self, name: &str, mesh_id: &str) -> String {
        let valid_name = name
            .chars()
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_');
        if valid_name && self.used_mesh_runtime_ids.insert(name.to_owned()) {
            return name.to_owned();
        }
        let mut fallback = format!("ArtMesh_{}", mesh_id.replace('-', ""));
        while !self.used_mesh_runtime_ids.insert(fallback.clone()) {
            fallback.push('_');
        }
        fallback
    }

    fn visit_layers(&mut self, layers: &mut [Layer], parent_id: &str) -> Result<(), ImportError> {
        // PSD children are ordered back to front. Isolate each base and
        // its consecutive clipped siblings from the surrounding artwork.
        let mut next = 0;
        while next < layers.len() {
            let (base, following) = layers[next..].split_first_mut().unwrap();
            next += 1;
            let count = following
                .iter()
                .take_while(|layer| layer.clipping == Some(true))
                .count();
            let end = next + count;
            if base.clipping != Some(true) && end > next {
                self.visit_clipping_group(base, &mut following[..count], parent_id)?;
                next = end;
            } else {
                self.visit(base, parent_id, None)?;
            }
        }
        Ok(())
    }

    fn visit_clipping_group(
        &mut self,
        base: &mut Layer,
        clipped: &mut [Layer],
        parent_id: &str,
    ) -> Result<(), ImportError> {
        let name = base.additional_info.name.as_deref().unwrap_or("Untitled");
        if base.additional_info.blend_clippend_elements == Some(false) {
            return Err(ImportError::new(
                "UNSUPPORTED_LAYER",
                format!(
                    "{name}: clipping with Blend Clipped Layers As Group disabled cannot be represented"
                ),
            ));
        }
        let part_id = self.id("part");
        let result = self.document.create_part(Part {
            id: part_id.clone(),
            runtime_id: format!("Part_{}", part_id.replace('-', "")),
            name: format!("{name} (Clipping)"),
            parent_id: parent_id.into(),
            draw_order: self.report.raster_layers as f32 * PSD_DRAW_ORDER_STEP,
            ..Part::default()
        });
        check(result)?;
        let group_name = format!("{name} (Clipping)");
        let base_is_group = base.children.is_some();
        let base_id = self.visit(base, &part_id, None)?;
        let blend_mode = if base_is_group {
            // Composite the group's children before using their combined alpha
            // as the clipping base. Child blend modes stay inside this surface.
            let id = self.id("offscreen");
            let result = self.document.create_offscreen(Offscreen {
                runtime_id: format!("Offscreen_{}", id.replace('-', "")),
                id,
                name: self.document.part(&base_id).unwrap().name.clone(),
                part_id: base_id.clone(),
                ..Offscreen::default()
            });
            check(result)?;
            0
        } else {
            let mut mesh = self.document.mesh(&base_id).unwrap().clone();
            // The base's alpha and opacity seed the group. Its color blend applies
            // once, when the entire clipping group is composited onto its parent.
            let mode = extended_color_mode(mesh.blend_mode);
            mesh.blend_mode = BlendMode::Normal;
            let result = self.document.replace_mesh(mesh);
            check(result)?;
            mode
        };
        for layer in clipped {
            self.visit(layer, &part_id, Some(&base_id))?;
        }
        let id = self.id("offscreen");
        let result = self.document.create_offscreen(Offscreen {
            runtime_id: format!("Offscreen_{}", id.replace('-', "")),
            id,
            name: group_name,
            part_id,
            blend_mode,
            ..Offscreen::default()
        });
        check(result)
    }

    fn visit(
        &mut self,
        layer: &mut Layer,
        parent_id: &str,
        clipping_base: Option<&str>,
    ) -> Result<String, ImportError> {
        self.seen_layers += 1;
        if self.seen_layers > MAX_LAYERS {
            return Err(ImportError::new("PSD_LIMIT", "PSD exceeds 8192 layers"));
        }
        let name = layer.additional_info.name.as_deref().unwrap_or("Untitled");
        if layer.additional_info.real_mask.is_some()
            || layer.additional_info.vector_mask.is_some()
            || layer
                .additional_info
                .mask
                .as_ref()
                .is_some_and(|mask| mask.from_vector_data == Some(true))
        {
            return Err(ImportError::new(
                "UNSUPPORTED_LAYER",
                format!("{name}: vector and combined masks cannot be represented"),
            ));
        }
        if layer.additional_info.effects.is_some()
            || layer.additional_info.adjustment.is_some()
            || layer.additional_info.filter_mask.is_some()
            || layer.additional_info.filter_effects_masks.is_some()
            || layer
                .additional_info
                .fill_opacity
                .is_some_and(|opacity| opacity != 1.0)
        {
            return Err(ImportError::new(
                "UNSUPPORTED_LAYER",
                format!(
                    "{name}: adjustments, layer effects, and fill opacity cannot be represented"
                ),
            ));
        }
        if let Some(children) = &mut layer.children {
            if layer.additional_info.mask.is_some() {
                return Err(ImportError::new(
                    "UNSUPPORTED_LAYER",
                    format!("{name}: group masks cannot be represented"),
                ));
            }
            if layer.clipping == Some(true) {
                return Err(ImportError::new(
                    "UNSUPPORTED_LAYER",
                    format!("{name}: clipped groups cannot be represented"),
                ));
            }
            if layer.opacity.is_some_and(|opacity| opacity != 1.0) {
                return Err(ImportError::new(
                    "UNSUPPORTED_LAYER",
                    format!("{name}: group opacity cannot be represented"),
                ));
            }
            if !matches!(
                layer.blend_mode,
                None | Some(PsdBlendMode::PassThrough | PsdBlendMode::Normal)
            ) {
                return Err(ImportError::new(
                    "UNSUPPORTED_LAYER",
                    format!("{name}: group blend mode cannot be represented"),
                ));
            }
            let id = self.id("part");
            let part = Part {
                id: id.clone(),
                runtime_id: format!("Part_{}", id.replace('-', "")),
                name: name.into(),
                parent_id: parent_id.into(),
                enabled: layer.hidden != Some(true),
                // Parts participate in drawing order separately from their
                // organization hierarchy. Place this group where its first
                // raster occurs, between its lower and upper siblings.
                draw_order: self.report.raster_layers as f32 * PSD_DRAW_ORDER_STEP,
                ..Part::default()
            };
            let result = self.document.create_part(part);
            check(result)?;
            self.report.groups += 1;
            self.visit_layers(children, &id)?;
            return Ok(id);
        }

        if layer.clipping == Some(true) && clipping_base.is_none() {
            return Err(ImportError::new(
                "UNSUPPORTED_LAYER",
                format!("{name}: clipping requires a base in the same group"),
            ));
        }

        let Some(mut image) = layer.image_data.take().or_else(|| layer.canvas.take()) else {
            return Err(ImportError::new(
                "UNSUPPORTED_LAYER",
                format!("{name}: layer has no raster pixels"),
            ));
        };
        let left = coordinate(layer.left, "layer left")?;
        let top = coordinate(layer.top, "layer top")?;
        let right = coordinate(layer.right, "layer right")?;
        let bottom = coordinate(layer.bottom, "layer bottom")?;
        if right - left != image.width as f32
            || bottom - top != image.height as f32
            || image.width == 0
            || image.height == 0
        {
            return Err(ImportError::new(
                "INVALID_PSD",
                format!("{name}: layer bounds and pixels differ"),
            ));
        }
        let expected =
            usize::try_from(u64::from(image.width) * u64::from(image.height) * 4).unwrap();
        if image.data.len() != expected {
            return Err(ImportError::new(
                "INVALID_PSD",
                format!("{name}: invalid RGBA pixel count"),
            ));
        }
        let mut editable_mask = None;
        if let Some(mask) = &layer.additional_info.mask {
            if self.preserve_masks {
                let bitmap = bitmap_mask::Bitmap::read(mask, left, top, name)?;
                let (id, inverted) =
                    self.create_bitmap_mask(&bitmap, name, parent_id, [left, top, right, bottom])?;
                let active = mask.disabled != Some(true);
                let state = if active { "enabled" } else { "disabled" };
                self.report.warnings.push(format!(
                    "{name}: retained editable bitmap mask {id} ({state})"
                ));
                editable_mask = Some((id, inverted, active));
            } else if bitmap_mask::apply(&mut image, mask, left, top, name)? {
                self.report.warnings.push(format!(
                    "{name}: bitmap layer mask is baked into texture alpha and is no longer independently editable"
                ));
            }
            if let Some(pixels) = mask.image_data.as_ref().or(mask.canvas.as_ref()) {
                self.decoded_bytes = self.decoded_bytes.saturating_add(pixels.data.len());
            }
        }
        if self.report.raster_layers >= MAX_LAYERS {
            return Err(ImportError::new(
                "PSD_LIMIT",
                "PSD exceeds 8192 raster layers",
            ));
        }
        let blend_mode = match layer.blend_mode.unwrap_or(PsdBlendMode::Normal) {
            PsdBlendMode::Normal => BlendMode::Normal,
            PsdBlendMode::Multiply => BlendMode::Multiplicative,
            PsdBlendMode::LinearDodge => BlendMode::Additive,
            other => {
                return Err(ImportError::new(
                    "UNSUPPORTED_LAYER",
                    format!("{name}: blend mode {other:?} cannot be represented"),
                ));
            }
        };
        let opacity = layer.opacity.unwrap_or(1.0);
        if !opacity.is_finite() || !(0.0..=1.0).contains(&opacity) {
            return Err(ImportError::new(
                "INVALID_PSD",
                format!("{name}: invalid opacity"),
            ));
        }
        if layer.additional_info.text.is_some()
            || layer.additional_info.vector_fill.is_some()
            || layer.additional_info.vector_stroke.is_some()
            || layer.additional_info.placed_layer.is_some()
        {
            self.report
                .warnings
                .push(format!("{name}: editable source data is rasterized"));
        }
        let asset_id = self.store_image(name, image)?;
        let mesh_id = self.id("mesh");
        let runtime_id = self.mesh_runtime_id(name, &mesh_id);
        let origin = self.document.setup().source_canvas.unwrap().origin;
        let point = |x, y| Vec2::new(x - origin.x, origin.y - y);
        let mesh = Mesh {
            id: mesh_id.clone(),
            runtime_id,
            name: name.into(),
            texture_asset_id: asset_id.into(),
            texture_repeat: Some(false),
            part_id: parent_id.into(),
            vertex_ids: vec![1, 2, 3, 4],
            base_positions: vec![
                point(left, bottom),
                point(right, bottom),
                point(right, top),
                point(left, top),
            ],
            uvs: vec![
                Vec2::new(0.0, 1.0),
                Vec2::new(1.0, 1.0),
                Vec2::new(1.0, 0.0),
                Vec2::new(0.0, 0.0),
            ],
            triangles: vec![[1, 2, 3], [1, 3, 4]],
            appearance: Appearance {
                opacity: opacity as f32,
                ..Appearance::default()
            },
            draw_order: Some(self.report.raster_layers as f32 * PSD_DRAW_ORDER_STEP),
            blend_mode,
            enabled: layer.hidden != Some(true),
            // Source-atop blends clipped color while retaining the base alpha,
            // including its opacity, without applying the texture alpha twice.
            masks: editable_mask
                .as_ref()
                .filter(|(_, _, active)| *active)
                .map(|(id, _, _)| vec![id.clone()])
                .unwrap_or_default(),
            inverted_mask: editable_mask
                .as_ref()
                .is_some_and(|(_, inverted, _)| *inverted),
            raw_blend_mode: clipping_base.map(|_| extended_color_mode(blend_mode) | (1 << 8)),
            ..Mesh::default()
        };
        let result = self.document.create_mesh(mesh);
        check(result)?;
        self.report.raster_layers += 1;
        self.decoded_bytes = self.decoded_bytes.saturating_add(expected);
        Ok(mesh_id)
    }
}

fn extended_color_mode(mode: BlendMode) -> u32 {
    match mode {
        BlendMode::Normal => 0,
        BlendMode::Additive => 3,
        BlendMode::Multiplicative => 6,
    }
}

fn encode_png(image: &PixelData) -> Result<Vec<u8>, ImportError> {
    let mut output = Vec::new();
    {
        let mut encoder = png::Encoder::new(Cursor::new(&mut output), image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|error| ImportError::new("PNG_ENCODE", error.to_string()))?;
        writer
            .write_image_data(&image.data)
            .map_err(|error| ImportError::new("PNG_ENCODE", error.to_string()))?;
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoded_budget_counts_bitmap_masks_in_both_import_formats() {
        use ag_psd::psd::{LayerMaskData, Psd, WriteOptions};

        let image = PixelData {
            width: 2,
            height: 2,
            data: vec![128; 16],
        };
        let mut layer = Layer::default();
        layer.image_data = Some(image.clone());
        layer.additional_info.mask = Some(LayerMaskData {
            image_data: Some(image),
            ..Default::default()
        });
        let bytes = ag_psd::write_psd(
            &Psd {
                width: 8.0,
                height: 8.0,
                children: Some(vec![layer]),
                ..Default::default()
            },
            &WriteOptions::default(),
        );
        for encode_pngs in [false, true] {
            let at_budget = parse_psd(&bytes, encode_pngs, 32).unwrap();
            let over_budget = parse_psd(&bytes, encode_pngs, 31).unwrap();
            assert_eq!(at_budget.decoded_bytes, 32);
            assert_eq!(at_budget.report.warnings.len(), 1); // Mask baking notice.
            assert_eq!(over_budget.report.warnings.len(), 2);
            assert!(over_budget.report.warnings[1].contains("import continued"));
        }
    }

    #[test]
    fn decoded_budget_is_advisory_for_both_import_formats() {
        // Use a small threshold to exercise the full parser without allocating
        // hundreds of MiB in a unit test. The fixture has 16 RGBA bytes.
        let bytes = include_bytes!("../tests/fixtures/layered.psd");
        for encode_pngs in [false, true] {
            let at_budget = parse_psd(bytes, encode_pngs, 16).unwrap();
            assert!(at_budget.report.warnings.is_empty());
            let over_budget = parse_psd(bytes, encode_pngs, 15).unwrap();
            assert_eq!(over_budget.report.warnings.len(), 1);
            assert!(over_budget.report.warnings[0].contains("import continued"));
            assert_eq!(over_budget.report.raster_layers, 1);
            assert_eq!(
                over_budget.document.mesh_order(),
                at_budget.document.mesh_order()
            );
            if encode_pngs {
                assert_eq!(over_budget.assets, at_budget.assets);
            } else {
                assert_eq!(over_budget.pixels.len(), 1);
                assert_eq!(over_budget.pixels[0].rgba, at_budget.pixels[0].rgba);
            }
        }
    }
}

#[cfg(test)]
mod host_budget_tests {
    #[test]
    fn strict_host_limit_rejects_before_pixel_decode_without_changing_standalone_policy() {
        let bytes = include_bytes!("../tests/fixtures/layered.psd");
        assert!(super::import_psd_pixels_with_limit(bytes, 1).is_err());
        assert!(super::import_psd_pixels_with_limit(bytes, 1 << 20).is_ok());
        assert!(super::import_psd_pixels(bytes).is_ok());
    }
}
