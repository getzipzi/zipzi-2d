use super::{import_animation, resolve_atlas_regions};
use crate::{ImportedProject, ProjectImporter, ResourceView};
use std::{
    collections::HashMap,
    fs,
    path::{Component, Path, PathBuf},
};
use zipzi_core::{
    state::{AssetContent, AssetRecord, DocumentState, OwnedDocument},
    Part, Status,
};

impl ProjectImporter {
    /// Import a JSON or binary skeleton, its adjacent atlas and the pages referenced by that atlas.
    pub fn import_spine(&self, source: &Path) -> Result<ImportedProject, Status> {
        let io = |e: std::io::Error| Status::error("SPINE_IO", e.to_string());
        let source = source.canonicalize().map_err(io)?;
        let parent = source
            .parent()
            .ok_or_else(|| Status::error("INVALID_SPINE", "Missing source directory"))?;
        let stem = source
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or_else(|| Status::error("INVALID_SPINE", "Missing file stem"))?;
        let name = stem.strip_suffix(".4.3").unwrap_or(stem);
        let atlas_path = parent.join(format!("{name}.atlas"));
        let atlas_names = [
            Some(stem),
            Some(name),
            name.strip_suffix("-ui"),
            name.strip_suffix("-pro"),
            name.strip_suffix("-ess"),
            parent.file_name().and_then(|n| n.to_str()),
        ];
        let atlas_path = if let Some(path) = atlas_names
            .into_iter()
            .flatten()
            .map(|n| parent.join(format!("{n}.atlas")))
            .find(|p| p.is_file())
        {
            path
        } else {
            let mut candidates = fs::read_dir(parent)
                .map_err(io)?
                .filter_map(|v| v.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("atlas"))
                        && p.is_file()
                });
            let found = candidates
                .next()
                .ok_or_else(|| Status::error("MISSING_ATLAS", atlas_path.display().to_string()))?;
            if candidates.next().is_some() {
                return Err(Status::error(
                    "AMBIGUOUS_ATLAS",
                    "Multiple atlases; give the matching atlas the skeleton's file stem",
                ));
            }
            found
        };
        let data = fs::read(&source).map_err(io)?;
        let atlas = fs::read_to_string(&atlas_path).map_err(io)?;
        let uid = || uuid::Uuid::new_v4().to_string();
        let part = uid();
        let mut input = OwnedDocument {
            id: uid(),
            parts: vec![Part {
                id: part.clone(),
                runtime_id: "Skeleton".into(),
                name: name.to_owned(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let mut images = Vec::new();
        let mut paths: Vec<PathBuf> = vec![source.clone(), atlas_path];
        let mut pages = HashMap::new();
        let mut page = true;
        for line in atlas.lines().map(str::trim) {
            if line.is_empty() {
                page = true;
                continue;
            }
            if !page {
                continue;
            }
            page = false;
            let relative = Path::new(line);
            if !relative
                .components()
                .all(|c| matches!(c, Component::Normal(_)))
                || line.contains(['\\', ':'])
            {
                return Err(Status::error("INVALID_ATLAS_PAGE", line));
            }
            let path = parent.join(relative).canonicalize().map_err(io)?;
            if !path.starts_with(parent) {
                return Err(Status::error("INVALID_ATLAS_PAGE", line));
            }
            let image = self.resources.import_image(&path)?;
            let id = uid();
            if pages.insert(line.to_owned(), id.clone()).is_some() {
                return Err(Status::error("INVALID_ATLAS_PAGE", line));
            }
            input.assets.push(AssetRecord {
                id,
                name: line.into(),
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
        let regions = resolve_atlas_regions(&draft, &atlas, &pages)?;
        import_animation(&mut draft, part.into(), &data, &regions)?;
        let document = draft.freeze()?.state;
        Ok(ImportedProject {
            resources: ResourceView::default()
                .with_images(images)
                .for_state(&document)?,
            document,
            protected_paths: paths,
        })
    }
}
