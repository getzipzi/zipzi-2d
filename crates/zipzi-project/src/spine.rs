//! Project resource adapter and public Spine import APIs.
use crate::{ImportedProject, ProjectImporter, ResourceView};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};
use zipzi_core::{
    state::{AssetContent, AssetRecord, DocumentState, OwnedDocument},
    Part, Status,
};
pub use zipzi_spine::*;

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
        let source = SpineSource::open(path)?;
        let uid = || uuid::Uuid::new_v4().to_string();
        let part = uid();
        let mut input = OwnedDocument {
            id: uid(),
            parts: vec![Part {
                id: part.clone(),
                runtime_id: "Skeleton".into(),
                name: source.name,
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut images = Vec::new();
        let mut paths: Vec<PathBuf> = vec![source.skeleton_path];
        let mut pages = HashMap::new();
        for (name, path) in source.pages {
            let image = self.resources.import_image(&path)?;
            let image = if source.premultiplied_pages.contains(&name) {
                image.unpremultiply()?
            } else {
                image
            };
            let id = uid();
            pages.insert(name.clone(), id.clone());
            input.assets.push(AssetRecord {
                id,
                name,
                content: AssetContent::Image {
                    resource: image.key(),
                    width: image.width(),
                    height: image.height(),
                },
            });
            images.push(image);
            paths.push(path);
        }
        let mut draft = DocumentState::from_owned(input)?.builder();
        let (regions, atlas_assets) = if let Some((path, atlas)) = source.atlas {
            paths.push(path);
            let regions = resolve_atlas_regions(&draft, &atlas, &pages)?;
            // Whole-page regions already use the captured image coordinates. Cropping
            // them adds a border and changes both UVs and repeat addressing.
            let mut packed: std::collections::HashSet<_> = pages.values().cloned().collect();
            for region in regions.values() {
                let whole = ResolvedRegion::whole_image(region.asset_id.clone());
                if region.repeat
                    || (region.uvs == whole.uvs && region.trim_bounds == whole.trim_bounds)
                {
                    packed.remove(&region.asset_id);
                }
            }
            (regions, packed)
        } else {
            (
                pages
                    .into_iter()
                    .map(|(name, asset)| (name, ResolvedRegion::whole_image(asset)))
                    .collect(),
                std::collections::HashSet::new(),
            )
        };
        import_animation_with_options(
            &mut draft,
            part.into(),
            &source.data,
            &regions,
            merge_single_mesh_slots,
        )?;
        let document = draft.freeze()?.state;
        let resources = ResourceView::default().with_images(images);
        let (document, resources) = if atlas_assets.is_empty() {
            let resources = resources.for_state(&document)?;
            (document, resources)
        } else {
            crate::atlas::unpack_atlas_images(
                &document,
                &resources,
                &self.resources,
                &atlas_assets,
            )?
        };
        Ok(ImportedProject {
            resources,
            document,
            protected_paths: paths,
        })
    }
}
