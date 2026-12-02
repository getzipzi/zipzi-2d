//! Project resource adapter and public Spine import APIs.
use crate::{ImportedProject, ProjectImporter, ResourceView};
use std::{
    collections::{HashMap, HashSet},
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
        let regions = if let Some((path, atlas)) = source.atlas {
            paths.push(path);
            resolve_atlas_regions(&draft, &atlas, &pages)?
        } else {
            pages
                .into_iter()
                .map(|(name, asset)| (name, ResolvedRegion::whole_image(asset)))
                .collect()
        };
        let mut packed: HashMap<String, HashSet<Option<usize>>> = HashMap::new();
        import_animation_with_region_visitor(
            &mut draft,
            part.into(),
            &source.data,
            &regions,
            merge_single_mesh_slots,
            |mesh, frame, region| {
                if region.needs_extraction() {
                    packed.entry(mesh.to_owned()).or_default().insert(frame);
                }
            },
        )?;
        let document = draft.freeze()?.state;
        let resources = ResourceView::default().with_images(images);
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
