//! Export the default pose of a Zipzi document to a layered, 8-bit RGB PSD.
mod bitmap_mask;
mod hierarchy;
mod psd;
mod raster;

pub use raster::Layer;
use std::collections::HashMap;
use std::fmt;
use zipzi_core::evaluation::{
    evaluate_frame_including_hidden, DrawableFrame, EvaluationModel, PreviewValues,
};
use zipzi_core::image::DecodedImage;

#[derive(Debug)]
pub enum Error {
    Model(String),
    InvalidInput(String),
    PsdLimit(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Model(e) | Self::InvalidInput(e) | Self::PsdLimit(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// Information about the PSD. Unsupported live effects are listed explicitly.
#[derive(Debug, Clone)]
pub struct ExportReport {
    pub width: u32,
    pub height: u32,
    pub layers: usize,
    pub warnings: Vec<String>,
}

/// Export frozen authoring content with captured textures. Uses the document's
/// export bounds and default parameter pose, independently of editor previews.
pub fn from_document(
    document: &zipzi_core::state::DocumentState,
    resolve: &impl Fn(&zipzi_core::state::AssetRecord) -> Result<DecodedImage, Error>,
) -> Result<(Vec<u8>, ExportReport), Error> {
    let mut frame = DrawableFrame::default();
    let status = evaluate_frame_including_hidden(document, &PreviewValues::new(), &mut frame);
    if !status.is_ok() {
        return Err(Error::Model(status.message));
    }
    let canvas = zipzi_core::geometry::finite_export_canvas(
        document.setup().export,
        frame
            .drawables
            .iter()
            .flat_map(|d| d.positions.iter().copied()),
    )
    .map_err(|s| Error::InvalidInput(s.message))?;
    let mut textures = HashMap::new();
    for drawable in &frame.drawables {
        let asset_id = drawable.texture_asset_id.as_str();
        if textures.contains_key(asset_id) {
            continue;
        }
        let asset = document
            .asset(asset_id)
            .ok_or_else(|| Error::Model(format!("missing texture {asset_id}")))?;
        let image = resolve(asset)?;
        if image.width == 0
            || image.height == 0
            || u64::from(image.width) * u64::from(image.height) * 4 != image.rgba.len() as u64
        {
            return Err(Error::InvalidInput(format!("invalid texture {}", asset.id)));
        }
        textures.insert(asset.id.clone(), image);
    }
    if !canvas.width.is_finite() || !canvas.height.is_finite() {
        return Err(Error::InvalidInput("invalid canvas size".into()));
    }
    let width = canvas.width.round() as u32;
    let height = canvas.height.round() as u32;
    if width == 0 || height == 0 || width > 30_000 || height > 30_000 {
        return Err(Error::PsdLimit(
            "PSD dimensions must be 1..=30000 pixels".into(),
        ));
    }
    if u64::from(width) * u64::from(height) > 64_000_000 {
        return Err(Error::PsdLimit(
            "canvas exceeds the 64 megapixel export limit".into(),
        ));
    }

    let mut warnings = Vec::new();
    let mut drawables: Vec<_> = frame.drawables.iter().collect();
    drawables.sort_by_key(|d| d.render_order);
    if drawables.len() > i16::MAX as usize {
        return Err(Error::PsdLimit("too many PSD layers".into()));
    }
    if !frame.offscreens.is_empty() {
        warnings.push("offscreen effects are not represented in the PSD".into());
    }
    if drawables.iter().any(|d| d.raw_blend_mode.is_some()) {
        warnings.push("extended blend modes are approximated as normal layers".into());
    }
    let mut masks = bitmap_mask::MaskSources::new(&frame, &textures, canvas, width, height);
    let mut layers = Vec::new();
    let mut attachment_indices = Vec::new();
    for drawable in drawables {
        let texture = textures.get(&drawable.texture_asset_id).ok_or_else(|| {
            Error::Model(format!("missing texture {}", drawable.texture_asset_id))
        })?;
        // The rig suppresses unselected attachments by clearing their frame indices.
        // Use authored topology for their color layers. Mask sources use the frame as-is.
        let indices = if !drawable.enabled && drawable.indices.is_empty() {
            document
                .render_indices_into(&drawable.id, &mut attachment_indices)
                .map_err(|e| Error::Model(e.message))?;
            &attachment_indices[..]
        } else {
            &drawable.indices
        };
        if let Some(mut layer) =
            raster::rasterize(drawable, indices, texture, canvas, width, height)
        {
            if let Some(mesh) = document.mesh(&drawable.id) {
                layer.name = hierarchy::display_name(&mesh.name, &mesh.runtime_id, &mesh.id);
            }
            layer.mask = masks.for_layer(drawable, &layer)?;
            layers.push(layer);
        }
    }
    let layer_count = layers.len();
    let parts: Vec<_> = document
        .part_order()
        .iter()
        .filter_map(|id| document.part(id))
        .collect();
    let bytes = psd::encode_with_parts(width, height, layers, &parts, &mut warnings)?;
    let report = ExportReport {
        width,
        height,
        layers: layer_count,
        warnings,
    };
    Ok((bytes, report))
}
