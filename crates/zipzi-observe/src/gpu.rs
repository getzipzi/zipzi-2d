//! A reusable device and renderer for offscreen observation.
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use sha2::{Digest, Sha256};
#[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
use std::sync::Arc;
use zipzi_core::{DrawableFrame, Vec2};
#[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
use zipzi_observe_backend::d3d11::{
    upload_rgba8, D3d11Context, D3d11Renderer as BackendRenderer, D3d11Target, D3d11Texture,
    D3d11TextureCatalog, D3d11ValidationError,
};
#[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
use zipzi_observe_backend::metal::{
    metal, read_rgba8, MetalContext, MetalOutputMode as BackendOutputMode,
    MetalRenderer as BackendRenderer, MetalTargetConfig as BackendTargetConfig,
    MetalTexture as BackendTexture, MetalTextureCatalog as BackendTextureCatalog,
};
#[cfg(any(
    not(any(target_os = "macos", target_os = "windows")),
    feature = "wgpu-backend"
))]
use zipzi_observe_backend::wgpu::{
    wgpu, WgpuContext, WgpuEncodeTarget, WgpuOutputMode as BackendOutputMode,
    WgpuRenderer as BackendRenderer, WgpuTargetConfig as BackendTargetConfig,
    WgpuTexture as BackendTexture, WgpuTextureCatalog as BackendTextureCatalog,
};
use zipzi_render::{texture::straight_rgba_mipmaps, Affine2, ViewportConfig};

use crate::{
    ObservationError, PreparedObservationTextures, RenderRequest, ResolvedObservation,
    ResolvedTexture, SceneFrame, ViewMapping,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObserverConfig {
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObservedTexture {
    pub asset_id: String,
    pub sha256: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DrawableBounds {
    pub id: String,
    pub visible: bool,
    /// Clipped pixel bounds with exclusive maximum coordinates.
    pub bounds: Option<(u32, u32, u32, u32)>,
}

#[derive(Clone, Debug)]
pub struct ObservedFrame {
    /// Hash of the evaluated frame, validated texture content, and output view.
    pub input_sha256: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
    pub source: zipzi_sdk::QuerySource,
    pub content_id: zipzi_sdk::ContentId,
    pub document_id: String,
    pub parameters: zipzi_core::PreviewValues,
    pub view: ViewMapping,
    pub drawable_bounds: Vec<DrawableBounds>,
    pub diagnostics: Option<serde_json::Value>,
    pub selected_bone_count: Option<usize>,
    pub bone_pick_targets: Option<Vec<crate::BonePickTarget>>,
    pub skin_weights: Option<crate::SkinWeightReport>,
    pub textures: Vec<ObservedTexture>,
    pub quality: Vec<zipzi_sdk::MeshQuality>,
    pub adapter_name: String,
    pub adapter_backend: String,
}

impl ObservedFrame {
    pub fn png_bytes(&self) -> Result<Vec<u8>, ObservationError> {
        encode_rgba_png(self.width, self.height, &self.rgba)
    }
}

struct BoundedPng {
    bytes: Vec<u8>,
    limit: usize,
}

impl std::io::Write for BoundedPng {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if self
            .bytes
            .len()
            .checked_add(bytes.len())
            .is_none_or(|n| n > self.limit)
        {
            return Err(std::io::Error::other(
                "PNG exceeds admitted output capacity",
            ));
        }
        self.bytes
            .try_reserve_exact(bytes.len())
            .map_err(std::io::Error::other)?;
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, ObservationError> {
    encode_png(width, height, rgba, false)
}

/// Encode top-left straight RGBA8 export pixels with their sRGB transfer metadata.
pub fn encode_render_png(
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, ObservationError> {
    encode_png(width, height, rgba, true)
}

fn encode_png(
    width: u32,
    height: u32,
    rgba: &[u8],
    srgb: bool,
) -> Result<Vec<u8>, ObservationError> {
    let limit = zipzi_core::image::rgba_png_capacity(width, height)
        .map_err(|s| error(&s.code, s.message))?;
    let mut output = BoundedPng {
        bytes: Vec::new(),
        limit,
    };
    {
        let mut encoder = png::Encoder::new(&mut output, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        if srgb {
            encoder.set_source_srgb(png::SrgbRenderingIntent::Perceptual);
        }
        encoder
            .write_header()
            .and_then(|mut writer| {
                writer.write_image_data(rgba)?;
                writer.finish()
            })
            .map_err(|failure| error("PNG_ENCODE", failure.to_string()))?;
    }
    Ok(output.bytes)
}

struct OwnedTexture {
    #[cfg(any(
        not(any(target_os = "macos", target_os = "windows")),
        feature = "wgpu-backend"
    ))]
    _texture: wgpu::Texture,
    #[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
    view: metal::Texture,
    #[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
    view: D3d11Texture,
    #[cfg(any(
        not(any(target_os = "macos", target_os = "windows")),
        feature = "wgpu-backend"
    ))]
    view: wgpu::TextureView,
    width: u32,
    height: u32,
    sha256: String,
    #[cfg(any(not(target_os = "windows"), feature = "wgpu-backend"))]
    revision: u64,
}

struct DigestWriter<'a>(&'a mut Sha256);

impl std::fmt::Write for DigestWriter<'_> {
    fn write_str(&mut self, value: &str) -> std::fmt::Result {
        self.0.update(value.as_bytes());
        Ok(())
    }
}

pub struct Observer {
    bone_fonts: Option<crate::topology::BoneFonts>,
    #[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
    context: MetalContext,
    #[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
    context: D3d11Context,
    #[cfg(any(
        not(any(target_os = "macos", target_os = "windows")),
        feature = "wgpu-backend"
    ))]
    context: WgpuContext,
    renderer: BackendRenderer,
    textures: HashMap<String, OwnedTexture>,
    #[cfg(any(not(target_os = "windows"), feature = "wgpu-backend"))]
    next_texture_revision: u64,
    adapter_name: String,
    adapter_backend: String,
}

fn error(code: &str, message: impl Into<String>) -> ObservationError {
    ObservationError {
        code: code.into(),
        message: message.into(),
        asset_id: None,
    }
}

impl Observer {
    pub fn backend_name(&self) -> &str {
        &self.adapter_backend
    }

    /// Render the frozen scene without observation overlays or per-frame digests.
    /// The handoff is top-left, tightly packed premultiplied sRGB RGBA8.
    pub fn render_scene(
        &mut self,
        input: &SceneFrame<'_>,
        textures: &PreparedObservationTextures,
        request: &RenderRequest,
        control: &zipzi_sdk::ConversionControl,
    ) -> Result<Vec<u8>, ObservationError> {
        crate::check_capture(control)?;
        let document = input.snapshot.snapshot.document();
        textures
            .source
            .check(input.snapshot.source, document.content_id(), document.id())?;
        self.check_scene_surface(input, request)?;
        let view = request.mapping()?;
        let viewport = scene_viewport(request.width, request.height, view);
        self.upload_textures(&textures.textures)?;
        let limit = self.max_texture_dimension();
        let rgba = if request.width > limit || request.height > limit {
            self.render_tiles(&input.frame, viewport, limit.min(4096), control)?
        } else {
            self.render_sample(&input.frame, viewport)?
        };
        crate::check_capture(control)?;
        Ok(rgba)
    }

    pub fn check_scene_surface(
        &self,
        input: &SceneFrame<'_>,
        request: &RenderRequest,
    ) -> Result<(), ObservationError> {
        if self.needs_tiles(request.width, request.height) {
            check_tile_scene(&input.frame)?;
        }
        Ok(())
    }

    pub fn needs_tiles(&self, width: u32, height: u32) -> bool {
        let limit = self.max_texture_dimension();
        width > limit || height > limit
    }

    pub(super) fn render_tiles(
        &mut self,
        frame: &DrawableFrame,
        viewport: ViewportConfig,
        edge: u32,
        control: &zipzi_sdk::ConversionControl,
    ) -> Result<Vec<u8>, ObservationError> {
        let width = viewport.target_extent.x as usize;
        let height = viewport.target_extent.y as usize;
        let len = width
            .checked_mul(height)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or_else(|| error("RESOURCE_LIMIT", "Tiled output size overflow"))?;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(len)
            .map_err(|e| error("RESOURCE_LIMIT", e.to_string()))?;
        rgba.resize(len, 0);
        let edge = edge as usize;
        for top in (0..height).step_by(edge) {
            for left in (0..width).step_by(edge) {
                crate::check_capture(control)?;
                let (w, h) = ((width - left).min(edge), (height - top).min(edge));
                let mut tile = viewport;
                tile.transform.origin.x -= left as f32;
                tile.transform.origin.y -= top as f32;
                tile.target_extent = Vec2::new(w as f32, h as f32);
                let pixels = self.render_sample(frame, tile)?;
                for (row, source) in pixels.chunks_exact(w * 4).enumerate() {
                    let offset = ((top + row) * width + left) * 4;
                    rgba[offset..offset + w * 4].copy_from_slice(source);
                }
            }
        }
        Ok(rgba)
    }

    pub fn new(config: ObserverConfig) -> Result<Self, ObservationError> {
        Self::build(config, false)
    }

    pub fn for_export(config: ObserverConfig) -> Result<Self, ObservationError> {
        Self::build(config, true)
    }

    fn build(config: ObserverConfig, allow_tiles: bool) -> Result<Self, ObservationError> {
        if config.width == 0 || config.height == 0 {
            return Err(error("INVALID_VIEW", "Output dimensions must be positive"));
        }
        let target = |limit: u32| {
            if config.width <= limit && config.height <= limit {
                return Ok(config);
            }
            if !allow_tiles {
                return Err(error(
                    "OUTPUT_SIZE_LIMIT",
                    format!("Output size exceeds the device limit {limit}x{limit}"),
                ));
            }
            let tile = limit.min(4096);
            Ok(ObserverConfig {
                width: config.width.min(tile),
                height: config.height.min(tile),
            })
        };
        #[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
        let (context, renderer, adapter_name) = {
            let context =
                MetalContext::new().map_err(|failure| error("GPU_ADAPTER", failure.to_string()))?;
            let config = target(context.max_texture_dimension())?;
            let renderer = BackendRenderer::new(
                &context,
                BackendTargetConfig {
                    width: config.width,
                    height: config.height,
                    format: metal::MTLPixelFormat::RGBA8Unorm,
                },
            )
            .map_err(|status| error(&status.code, status.message))?;
            let adapter_name = context.name().to_owned();
            (context, renderer, adapter_name)
        };
        #[cfg(any(
            not(any(target_os = "macos", target_os = "windows")),
            feature = "wgpu-backend"
        ))]
        let (context, renderer, adapter_name, adapter_backend) = {
            let context =
                WgpuContext::new().map_err(|status| error(&status.code, status.message))?;
            let config = target(context.device().limits().max_texture_dimension_2d)?;
            let renderer = BackendRenderer::new(
                context.device(),
                BackendTargetConfig {
                    width: config.width,
                    height: config.height,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                },
            )
            .map_err(|status| error(&status.code, status.message))?;
            let adapter_name = context.adapter_name().to_owned();
            let adapter_backend = context.adapter_backend().to_owned();
            (context, renderer, adapter_name, adapter_backend)
        };
        #[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
        let (context, renderer, adapter_name) = {
            let context = D3d11Context::new().map_err(|e| error("GPU_ADAPTER", e.to_string()))?;
            target(context.max_texture_dimension())?;
            let renderer = BackendRenderer::new(context.device().clone())
                .map_err(|e| error("GPU_DEVICE", e.to_string()))?;
            let name = context.name().to_owned();
            (context, renderer, name)
        };
        Ok(Self {
            bone_fonts: None,
            context,
            renderer,
            textures: HashMap::new(),
            #[cfg(any(not(target_os = "windows"), feature = "wgpu-backend"))]
            next_texture_revision: 1,
            adapter_name,
            #[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
            adapter_backend: "Metal".into(),
            #[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
            adapter_backend: "D3D11".into(),
            #[cfg(any(
                not(any(target_os = "macos", target_os = "windows")),
                feature = "wgpu-backend"
            ))]
            adapter_backend,
        })
    }

    fn max_texture_dimension(&self) -> u32 {
        #[cfg(any(
            not(any(target_os = "macos", target_os = "windows")),
            feature = "wgpu-backend"
        ))]
        {
            self.context.device().limits().max_texture_dimension_2d
        }
        #[cfg(all(
            any(target_os = "macos", target_os = "windows"),
            not(feature = "wgpu-backend")
        ))]
        {
            self.context.max_texture_dimension()
        }
    }

    fn check_target_dimensions(&self, width: u32, height: u32) -> Result<(), ObservationError> {
        let limit = self.max_texture_dimension();
        if width > limit || height > limit {
            return Err(error(
                "OUTPUT_SIZE_LIMIT",
                format!("Output size exceeds the device limit {limit}x{limit}"),
            ));
        }
        Ok(())
    }

    fn upload_textures(&mut self, resolved: &[ResolvedTexture]) -> Result<(), ObservationError> {
        let limit = self.max_texture_dimension();
        for texture in resolved {
            let width = texture.data.width;
            let height = texture.data.height;
            if width == 0 || height == 0 || width > limit || height > limit {
                return Err(ObservationError {
                    code: "TEXTURE_SIZE_LIMIT".into(),
                    message: format!(
                        "Texture {width}x{height} exceeds the device limit {limit}x{limit}"
                    ),
                    asset_id: Some(texture.asset.id.clone()),
                });
            }
        }
        let required: HashSet<_> = resolved
            .iter()
            .map(|texture| texture.asset.id.as_str())
            .collect();
        self.textures.retain(|id, _| required.contains(id.as_str()));
        for texture in resolved {
            let id = texture.asset.id.clone();
            if self.textures.get(&id).is_some_and(|cached| {
                cached.sha256 == texture.render_rgba_hash
                    && cached.width == texture.data.width
                    && cached.height == texture.data.height
            }) {
                continue;
            }
            let mipmaps =
                straight_rgba_mipmaps(texture.data.width, texture.data.height, &texture.data.rgba);
            #[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
            let view = self
                .context
                .upload_rgba8(
                    texture.data.width,
                    texture.data.height,
                    &texture.data.rgba,
                    &mipmaps,
                )
                .map_err(|status| error(&status.code, status.message))?;
            #[cfg(any(
                not(any(target_os = "macos", target_os = "windows")),
                feature = "wgpu-backend"
            ))]
            let (source, view) = {
                let source = self
                    .context
                    .upload_rgba8(
                        texture.data.width,
                        texture.data.height,
                        &texture.data.rgba,
                        &mipmaps,
                    )
                    .map_err(|status| error(&status.code, status.message))?;
                let view = source.create_view(&wgpu::TextureViewDescriptor::default());
                (source, view)
            };
            #[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
            let view = upload_rgba8(
                self.context.device(),
                texture.data.width,
                texture.data.height,
                &texture.data.rgba,
                &mipmaps,
            )
            .map_err(|e| error("GPU_TEXTURE", e.to_string()))?;
            #[cfg(any(not(target_os = "windows"), feature = "wgpu-backend"))]
            let revision = {
                let revision = self.next_texture_revision;
                self.next_texture_revision += 1;
                revision
            };
            self.textures.insert(
                id,
                OwnedTexture {
                    #[cfg(any(
                        not(any(target_os = "macos", target_os = "windows")),
                        feature = "wgpu-backend"
                    ))]
                    _texture: source,
                    view,
                    width: texture.data.width,
                    height: texture.data.height,
                    sha256: texture.render_rgba_hash.clone(),
                    #[cfg(any(not(target_os = "windows"), feature = "wgpu-backend"))]
                    revision,
                },
            );
        }
        Ok(())
    }

    /// Render frozen texture content at an explicit model-space view.
    pub fn render(
        &mut self,
        captured: &ResolvedObservation,
        request: RenderRequest,
    ) -> Result<ObservedFrame, ObservationError> {
        self.render_controlled(captured, request, &zipzi_sdk::ConversionControl::default())
    }

    pub fn render_controlled(
        &mut self,
        captured: &ResolvedObservation,
        request: RenderRequest,
        control: &zipzi_sdk::ConversionControl,
    ) -> Result<ObservedFrame, ObservationError> {
        let input = &captured.input;
        let resolved = &captured.textures;
        let view = request.mapping()?;
        let selected = crate::topology::selection(
            &input.authoring.meshes,
            &input.authoring.parts,
            request.topology.as_ref(),
            control,
        )?;
        let (width, height) = (request.width, request.height);
        self.check_target_dimensions(width, height)?;
        let mut digest = Sha256::new();
        {
            let mut digest_writer = DigestWriter(&mut digest);
            let texture_hashes = resolved
                .iter()
                .map(|texture| {
                    (
                        &texture.asset.id,
                        texture.data.width,
                        texture.data.height,
                        &texture.render_rgba_hash,
                    )
                })
                .collect::<Vec<_>>();
            write!(
                digest_writer,
                "zipzi-observation-explicit-v2:{:?}:{:?}",
                input.frame, texture_hashes,
            )
            .expect("digest writer is infallible");
        }
        digest.update(b"explicit-roi-v1");
        digest.update(request.width.to_le_bytes());
        digest.update(request.height.to_le_bytes());
        for value in [
            request.roi.x0,
            request.roi.y0,
            request.roi.x1,
            request.roi.y1,
            request.padding_model,
        ] {
            digest.update(value.to_bits().to_le_bytes());
        }
        digest.update(b"source-texture:linear-mipmap-linear-material-or-repeat");
        digest.update(crate::preparation::AREA_FILTER_VERSION.to_le_bytes());
        digest.update(crate::planning::MIPMAP_VERSION.to_le_bytes());
        digest.update(crate::alpha::SOURCE_ALPHA_SAMPLING_VERSION.to_le_bytes());
        digest.update(
            serde_json::to_vec(&(&request.topology, request.quality))
                .map_err(|e| error("OVERLAY_OPTIONS", e.to_string()))?,
        );
        if let Some(diag) = &request.diagnostics {
            digest.update(b"diagnostics-v1");
            digest.update(captured.scene_digest().as_bytes());
            digest.update(
                serde_json::to_vec(diag).map_err(|e| error("OVERLAY_OPTIONS", e.to_string()))?,
            );
        }
        let bones = request
            .bones
            .as_ref()
            .map(|o| input.selected_bones(o))
            .transpose()?;
        if let Some(records) = &bones {
            digest.update(b"bone-overlay-v4");
            digest.update(
                serde_json::to_vec(&(&request.bones, records))
                    .map_err(|e| error("OVERLAY_OPTIONS", e.to_string()))?,
            );
        }
        if let Some(selection) = &request.skin_weights {
            digest.update(b"skin-weights-v2");
            digest.update(captured.scene_digest().as_bytes());
            digest.update(
                serde_json::to_vec(selection)
                    .map_err(|e| error("OVERLAY_OPTIONS", e.to_string()))?,
            );
        }
        let mut input_sha256 = String::with_capacity(64);
        for byte in digest.finalize() {
            use std::fmt::Write;
            write!(&mut input_sha256, "{byte:02x}").unwrap();
        }
        self.upload_textures(resolved)?;
        let (scale, offset_x, offset_y) = (view.scale, view.offset.0, view.offset.1);
        let drawable_bounds: Vec<_> = input
            .frame
            .drawables
            .iter()
            .map(|drawable| {
                let visible = drawable.enabled && drawable.visible && drawable.opacity > 0.0;
                let bounds = if visible && !drawable.positions.is_empty() {
                    let mut min_x = f32::INFINITY;
                    let mut min_y = f32::INFINITY;
                    let mut max_x = f32::NEG_INFINITY;
                    let mut max_y = f32::NEG_INFINITY;
                    for position in &drawable.positions {
                        let x = position.x * scale + offset_x;
                        let y = -position.y * scale + offset_y;
                        min_x = min_x.min(x);
                        min_y = min_y.min(y);
                        max_x = max_x.max(x);
                        max_y = max_y.max(y);
                    }
                    let x0 = (min_x.floor() - 2.0).clamp(0.0, width as f32) as u32;
                    let y0 = (min_y.floor() - 2.0).clamp(0.0, height as f32) as u32;
                    let x1 = (max_x.ceil() + 2.0).clamp(0.0, width as f32) as u32;
                    let y1 = (max_y.ceil() + 2.0).clamp(0.0, height as f32) as u32;
                    (x1 > x0 && y1 > y0).then_some((x0, y0, x1, y1))
                } else {
                    None
                };
                DrawableBounds {
                    id: drawable.id.clone(),
                    visible,
                    bounds,
                }
            })
            .collect();
        let bones_only = request.bones.as_ref().is_some_and(|o| o.skeleton_only);
        let viewport = scene_viewport(width, height, view);
        let (mut rgba, diagnostics) = if let Some(diag) = &request.diagnostics {
            crate::diagnostics::render(
                input,
                diag,
                width,
                height,
                &drawable_bounds,
                control,
                |frame| self.render_sample(frame, viewport),
            )?
        } else if bones_only {
            (vec![0; width as usize * height as usize * 4], None)
        } else {
            (self.render_sample(&input.frame, viewport)?, None)
        };
        if bones_only || request.topology.as_ref().is_some_and(|o| o.topology_only) {
            rgba.fill(0);
        }
        let skin_weights = request
            .skin_weights
            .as_ref()
            .map(|selection| {
                crate::topology::draw_weights(&mut rgba, &request, view, input, selection)
            })
            .transpose()?;
        let quality = captured.quality(&request, selected.as_ref(), control)?;
        if let Some(overlay) = request.topology.as_ref().filter(|_| !bones_only) {
            crate::topology::draw(
                &mut rgba,
                &request,
                view,
                &input.frame,
                &input.authoring.meshes,
                selected.as_ref(),
                &quality,
                overlay,
            )?;
        }
        let bone_pick_targets = if let (Some(records), Some(overlay)) = (&bones, &request.bones) {
            crate::topology::draw_bones(
                &mut rgba,
                &request,
                view,
                records,
                overlay,
                &mut self.bone_fonts,
            )?
        } else {
            None
        };
        let mut textures: Vec<_> = self
            .textures
            .iter()
            .map(|(id, texture)| ObservedTexture {
                asset_id: id.clone(),
                sha256: texture.sha256.clone(),
            })
            .collect();
        textures.sort_by(|a, b| a.asset_id.cmp(&b.asset_id));
        Ok(ObservedFrame {
            input_sha256,
            width,
            height,
            rgba,
            source: input.provenance,
            content_id: input.content_id,
            document_id: input.document_id.clone(),
            parameters: input
                .frame
                .parameters
                .iter()
                .map(|parameter| (parameter.id.clone(), parameter.value))
                .collect(),
            view,
            drawable_bounds,
            diagnostics,
            selected_bone_count: bones.as_ref().map(Vec::len),
            bone_pick_targets,
            skin_weights,
            textures,
            quality: if request.quality { quality } else { vec![] },
            adapter_name: self.adapter_name.clone(),
            adapter_backend: self.adapter_backend.clone(),
        })
    }
}

fn check_tile_scene(frame: &DrawableFrame) -> Result<(), ObservationError> {
    if !frame.offscreens.is_empty()
        || !frame.polygon_clips.is_empty()
        || frame.drawables.iter().any(|draw| !draw.masks.is_empty())
    {
        return Err(error(
            "TILE_COMPOSITION_UNSUPPORTED",
            "Masks, polygon clipping and Offscreen groups require an entire render surface at this size",
        ));
    }
    Ok(())
}

pub(super) fn scene_viewport(width: u32, height: u32, view: ViewMapping) -> ViewportConfig {
    ViewportConfig {
        transform: Affine2 {
            a: Vec2::new(view.scale, 0.),
            b: Vec2::new(0., -view.scale),
            origin: Vec2::new(view.offset.0, view.offset.1),
        },
        target_extent: Vec2::new(width as f32, height as f32),
        mask_scale: f64::from(view.scale),
    }
}

#[cfg(any(not(target_os = "windows"), feature = "wgpu-backend"))]
fn texture_catalog(textures: &HashMap<String, OwnedTexture>) -> BackendTextureCatalog<'_> {
    let mut catalog = BackendTextureCatalog::new(
        textures
            .iter()
            .map(|(id, texture)| {
                (
                    id.clone(),
                    BackendTexture {
                        view: &texture.view,
                        width: texture.width,
                        height: texture.height,
                    },
                )
            })
            .collect(),
    );
    for (id, texture) in textures {
        catalog.set_revision(id.clone(), texture.revision);
        catalog.set_repeat(id.clone(), true);
    }
    catalog
}

impl Observer {
    #[cfg(all(target_os = "macos", not(feature = "wgpu-backend")))]
    fn render_sample(
        &mut self,
        frame: &DrawableFrame,
        view: ViewportConfig,
    ) -> Result<Vec<u8>, ObservationError> {
        let target = BackendTargetConfig {
            width: view.target_extent.x as u32,
            height: view.target_extent.y as u32,
            format: metal::MTLPixelFormat::RGBA8Unorm,
        };
        let catalog = texture_catalog(&self.textures);
        let status = |s: zipzi_core::Status| error(&s.code, s.message);
        metal::objc::rc::autoreleasepool(|| {
            let renderer = &mut self.renderer;
            renderer.resize(target).map_err(status)?;
            renderer.sync_model(frame, &catalog).map_err(status)?;
            renderer.update_view(view).map_err(status)?;
            let output = self.context.output_texture(target).map_err(status)?;
            let command = self.context.queue().new_command_buffer();
            renderer
                .encode(command, &output, BackendOutputMode::Replace, &catalog)
                .map_err(status)?;
            command.commit();
            command.wait_until_completed();
            if command.status() != metal::MTLCommandBufferStatus::Completed {
                return Err(error("GPU_SUBMIT", "Metal command buffer failed"));
            }
            read_rgba8(&output).map_err(status)
        })
    }

    #[cfg(any(
        not(any(target_os = "macos", target_os = "windows")),
        feature = "wgpu-backend"
    ))]
    fn render_sample(
        &mut self,
        frame: &DrawableFrame,
        view: ViewportConfig,
    ) -> Result<Vec<u8>, ObservationError> {
        let target = BackendTargetConfig {
            width: view.target_extent.x as u32,
            height: view.target_extent.y as u32,
            format: wgpu::TextureFormat::Rgba8Unorm,
        };
        let catalog = texture_catalog(&self.textures);
        let status = |s: zipzi_core::Status| error(&s.code, s.message);
        let context = &self.context;
        let renderer = &mut self.renderer;
        renderer.resize(context.device(), target).map_err(status)?;
        renderer
            .sync_model(context.device(), frame, &catalog)
            .map_err(status)?;
        renderer
            .update_view(context.device(), view)
            .map_err(status)?;
        let output = context.output_texture(target).map_err(status)?;
        let output_view = output.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder =
            context
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("observe.encode"),
                });
        renderer
            .encode(
                WgpuEncodeTarget {
                    device: context.device(),
                    queue: context.queue(),
                    encoder: &mut encoder,
                    output: &output_view,
                    output_mode: BackendOutputMode::Replace,
                },
                &catalog,
            )
            .map_err(status)?;
        context.queue().submit([encoder.finish()]);
        context.read_rgba8(&output).map_err(status)
    }

    #[cfg(all(target_os = "windows", not(feature = "wgpu-backend")))]
    fn render_sample(
        &mut self,
        frame: &DrawableFrame,
        view: ViewportConfig,
    ) -> Result<Vec<u8>, ObservationError> {
        let catalog = D3d11TextureCatalog::new(
            self.textures
                .iter()
                .map(|(id, texture)| (id.as_str(), &texture.view)),
        );
        let output = D3d11Target::new(
            self.context.device(),
            [view.target_extent.x as u32, view.target_extent.y as u32],
        )
        .map_err(|e| error("GPU_RENDER", e.to_string()))?;
        let commands = self
            .renderer
            .record(&output, Arc::new(frame.clone()), view, &catalog, |_| {})
            .map_err(|e| match e.downcast_ref::<D3d11ValidationError>() {
                Some(status) => error(&status.0.code, &status.0.message),
                None => error("GPU_RENDER", e.to_string()),
            })?;
        self.context
            .submit(&commands)
            .map_err(|e| error("GPU_SUBMIT", e.to_string()))?;
        self.context
            .read_rgba8(&output)
            .map_err(|e| error("GPU_READBACK", e.to_string()))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn png_output_is_bounded_and_roundtrips_incompressible_and_thin_images() {
        use std::io::Write;
        for (width, height) in [(1, 1), (1, 4096), (4096, 1), (73, 91)] {
            let mut seed = 13u32;
            let rgba: Vec<u8> = (0..width * height * 4)
                .map(|_| {
                    seed ^= seed << 13;
                    seed ^= seed >> 17;
                    seed ^= seed << 5;
                    seed as u8
                })
                .collect();
            let png = super::encode_rgba_png(width, height, &rgba).unwrap();
            assert!(png.len() <= zipzi_core::image::rgba_png_capacity(width, height).unwrap());
            assert_eq!(zipzi_core::image::decode_png(&png).unwrap().rgba, rgba);
        }
        let mut output = super::BoundedPng {
            bytes: Vec::new(),
            limit: 3,
        };
        output.write_all(b"abc").unwrap();
        assert!(output.write_all(b"d").is_err());
        assert_eq!(output.bytes, b"abc");
    }
    use super::straight_rgba_mipmaps;

    #[test]
    fn mipmaps_include_odd_edges_and_single_pixel_axes() {
        for (width, height) in [(3, 1), (1, 3), (3, 3), (5, 1)] {
            let mut rgba = vec![0; width * height * 4];
            rgba[(width * height - 1) * 4..].fill(255);
            let levels = straight_rgba_mipmaps(width as u32, height as u32, &rgba);
            let last = levels.last().unwrap();
            assert_eq!((last.0, last.1), (1, 1));
            assert_eq!(
                last.2,
                vec![
                    255,
                    255,
                    255,
                    (255.0 / (width * height) as f64).round() as u8
                ]
            );
        }
    }
}
