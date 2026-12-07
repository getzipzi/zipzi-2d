//! Project resource adapter and public Spine import APIs.
use crate::{ImageResource, ImportedProject, ProjectImporter, ResourceView};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
};
use zipzi_core::{
    state::{
        AssetContent, AssetRecord, DocumentBuilder, DocumentState, OwnedDocument, ResourceKey,
    },
    Part, Status,
};
pub use zipzi_spine::*;

enum PageImage {
    File {
        image: ImageResource,
        premultiplied: bool,
    },
    ExistingPremultiplied(ImageResource),
}

/// Texture bindings for skeleton import and the new image resources they reference.
pub struct SpineImportTextures {
    pub regions: HashMap<String, ResolvedRegion>,
    pub images: Vec<ImageResource>,
}

struct ImportPages<'a> {
    assets: Cow<'a, HashMap<String, String>>,
    converted: HashMap<ResourceKey, String>,
    images: Vec<ImageResource>,
}

impl<'a> ImportPages<'a> {
    fn new(assets: Cow<'a, HashMap<String, String>>) -> Self {
        Self {
            assets,
            converted: HashMap::new(),
            images: Vec::new(),
        }
    }

    fn register(
        &mut self,
        draft: &mut DocumentBuilder,
        name: &str,
        source: PageImage,
    ) -> Result<(), Status> {
        let (image, premultiplied, reuse_key) = match source {
            PageImage::File {
                image,
                premultiplied,
            } => (image, premultiplied, None),
            PageImage::ExistingPremultiplied(image) => {
                let key = image.key();
                (image, true, Some(key))
            }
        };
        if let Some(id) = reuse_key.and_then(|key| self.converted.get(&key)) {
            self.assets.to_mut().insert(name.to_owned(), id.clone());
            return Ok(());
        }

        let image = if premultiplied {
            image.unpremultiply()?
        } else {
            image
        };
        let id = uuid::Uuid::new_v4().to_string();
        draft.create_asset(AssetRecord {
            id: id.clone(),
            name: name.to_owned(),
            content: AssetContent::Image {
                resource: image.key(),
                width: image.width(),
                height: image.height(),
            },
        })?;
        if let Some(key) = reuse_key {
            self.converted.insert(key, id.clone());
        }
        self.assets.to_mut().insert(name.to_owned(), id);
        self.images.push(image);
        Ok(())
    }

    fn resolve(
        self,
        draft: &DocumentBuilder,
        atlas: Option<&str>,
    ) -> Result<SpineImportTextures, Status> {
        let regions = if let Some(atlas) = atlas {
            resolve_atlas_regions(draft, atlas, &self.assets)?
        } else {
            self.assets
                .into_owned()
                .into_iter()
                .map(|(name, asset)| (name, ResolvedRegion::whole_image(asset)))
                .collect()
        };
        Ok(SpineImportTextures {
            regions,
            images: self.images,
        })
    }
}

/// Bind atlas pages backed by existing assets. Adds one straight-alpha asset
/// to the draft for each premultiplied resource. Install the returned images
/// with the draft when the skeleton import succeeds.
pub fn prepare_existing_atlas(
    draft: &mut DocumentBuilder,
    resources: &ResourceView,
    skeleton: &[u8],
    atlas: &str,
    pages: &HashMap<String, String>,
) -> Result<SpineImportTextures, Status> {
    let mut prepared = ImportPages::new(Cow::Borrowed(pages));
    for (name, premultiplied) in atlas_pages(atlas, skeleton, UnmarkedAtlasAlpha::default())? {
        if !premultiplied {
            continue;
        }
        let asset = pages
            .get(name)
            .and_then(|id| draft.asset(id))
            .ok_or_else(|| {
                Status::error("INVALID_SPINE", format!("Unresolved atlas page {name}"))
            })?;
        let AssetContent::Image { resource, .. } = asset.content else {
            return Err(Status::error(
                "INVALID_SPINE",
                format!("Atlas page {name} requires an image"),
            ));
        };
        let image = resources
            .image(resource)
            .ok_or_else(|| Status::error("MISSING_RESOURCE", name))?;
        prepared.register(draft, name, PageImage::ExistingPremultiplied(image.clone()))?;
    }
    prepared.resolve(draft, Some(atlas))
}

pub(crate) fn is_spine_report(report: &serde_json::Value) -> bool {
    matches!(report["format"].as_str(), Some("spine-4.2" | "spine-4.3"))
}

#[derive(serde::Deserialize)]
struct Playback {
    animation: String,
    #[serde(rename = "loop")]
    looping: bool,
    fade_in: Option<f32>,
    fade_out: Option<f32>,
    fps: Option<f32>,
    duration: Option<f32>,
}

fn restore_playback(
    draft: &mut DocumentBuilder,
    skeleton: &Path,
    data: &[u8],
) -> Result<Option<PathBuf>, Status> {
    if skeleton
        .file_name()
        .is_none_or(|name| name != "skeleton.json")
    {
        return Ok(None);
    }
    let path = skeleton.with_file_name("export-report.json");
    if !path.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Ok(None);
    }
    let bytes = fs::read(&path).map_err(crate::filesystem::io_error)?;
    let Ok(mut report) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Ok(None);
    };
    if !is_spine_report(&report)
        || report["managed_files"]["skeleton.json"].as_str() != Some(&crate::content_sha256(data))
    {
        return Ok(None);
    }
    let invalid = |reason: String| Status::error("INVALID_SPINE_PLAYBACK", reason);
    let records: Vec<Playback> =
        serde_json::from_value(report["playback"].take()).map_err(|e| invalid(e.to_string()))?;
    let mut motions: HashMap<_, _> = draft
        .motion_order()
        .iter()
        .map(|id| (draft.motion(id).unwrap().name.clone(), id.clone()))
        .collect();
    for record in records {
        let id = motions
            .remove(&record.animation)
            .ok_or_else(|| invalid(record.animation.clone()))?;
        let source = draft.motion(&id).unwrap();
        let mut clip = source.clone();
        clip.looping = record.looping;
        clip.fade_in = record.fade_in;
        clip.fade_out = record.fade_out;
        match (record.fps, record.duration) {
            (Some(fps), Some(duration)) => {
                clip.fps = fps;
                clip.duration = duration;
            }
            // Older reports stored only the loop flag. The final Spine key
            // includes the extra frame, so recover a duration inside that period.
            (None, None) if clip.looping => {
                let period = clip.duration;
                let last_event = clip.events.iter().map(|e| e.time).fold(0., f32::max);
                let duration = period - 1. / clip.fps;
                if duration > 0. && duration >= last_event && duration + 1. / clip.fps == period {
                    clip.duration = duration;
                } else {
                    clip.duration = (period * 0.5).max(last_event);
                    clip.fps = if clip.duration == period {
                        f32::MAX
                    } else {
                        1. / (period - clip.duration)
                    };
                }
            }
            (None, None) => {}
            _ => return Err(invalid(record.animation)),
        }
        if (
            source.looping,
            source.fade_in,
            source.fade_out,
            source.fps,
            source.duration,
        ) != (
            clip.looping,
            clip.fade_in,
            clip.fade_out,
            clip.fps,
            clip.duration,
        ) {
            draft.replace_motion(clip)?;
        }
    }
    Ok(Some(path))
}

impl ProjectImporter {
    /// Import a skeleton and retain its image resources with the frozen document.
    pub fn import_spine(&self, path: &Path) -> Result<ImportedProject, Status> {
        self.import_spine_with_options(path, false)
    }

    /// Import a fresh project, optionally folding eligible slots into their only mesh.
    pub fn import_spine_with_options(
        &self,
        path: &Path,
        merge_single_mesh_slots: bool,
    ) -> Result<ImportedProject, Status> {
        self.import_spine_with_atlas_alpha(path, merge_single_mesh_slots, Default::default())
    }

    /// Import with a texture workflow for atlas pages without an explicit PMA declaration.
    pub fn import_spine_with_atlas_alpha(
        &self,
        path: &Path,
        merge_single_mesh_slots: bool,
        unmarked_alpha: UnmarkedAtlasAlpha,
    ) -> Result<ImportedProject, Status> {
        let source = SpineSource::open_with_atlas_alpha(path, unmarked_alpha)?;
        let uid = || uuid::Uuid::new_v4().to_string();
        let part = uid();
        let input = OwnedDocument {
            id: uid(),
            parts: vec![Part {
                id: part.clone(),
                runtime_id: "Skeleton".into(),
                name: source.name,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut draft = DocumentState::from_owned(input)?.builder();
        let mut paths = Vec::new();
        let mut pages = ImportPages::new(Cow::Owned(HashMap::new()));
        for (name, path) in source.pages {
            let image = self.resources.import_image(&path)?;
            pages.register(
                &mut draft,
                &name,
                PageImage::File {
                    image,
                    premultiplied: source.premultiplied_pages.contains(&name),
                },
            )?;
            paths.push(path);
        }
        let textures = pages.resolve(
            &draft,
            source.atlas.as_ref().map(|(_, atlas)| atlas.as_str()),
        )?;
        if let Some((path, _)) = source.atlas {
            paths.push(path);
        }
        let mut packed: HashMap<String, HashSet<Option<usize>>> = HashMap::new();
        import_animation_with_region_visitor(
            &mut draft,
            part.into(),
            &source.data,
            &textures.regions,
            merge_single_mesh_slots,
            |mesh, frame, region| {
                if region.needs_extraction() {
                    packed.entry(mesh.to_owned()).or_default().insert(frame);
                }
            },
        )?;
        paths.extend(restore_playback(
            &mut draft,
            &source.skeleton_path,
            &source.data,
        )?);
        paths.insert(0, source.skeleton_path);
        let document = draft.freeze()?.state;
        let resources = ResourceView::default().with_images(textures.images);
        let (document, resources) = if packed.is_empty() {
            let resources = resources.for_state(&document)?;
            (document, resources)
        } else {
            crate::atlas::unpack_selected_images(
                &document,
                &resources,
                &self.resources,
                |mesh, frame, _| {
                    packed
                        .get(mesh)
                        .is_some_and(|frames| frames.contains(&frame))
                },
            )?
        };
        Ok(ImportedProject {
            resources,
            document,
            protected_paths: paths,
        })
    }
}
