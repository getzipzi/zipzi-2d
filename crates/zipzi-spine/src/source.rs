use super::UnmarkedAtlasAlpha;
use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};
use zipzi_core::Status;

/// Skeleton and the texture sources needed to import its attachments.
pub struct SpineSource {
    pub name: String,
    pub skeleton_path: PathBuf,
    pub data: Vec<u8>,
    /// Source path and contents for packed textures.
    pub atlas: Option<(PathBuf, String)>,
    /// Atlas page names or loose-image region keys paired with their source files.
    pub pages: Vec<(String, PathBuf)>,
    pub premultiplied_pages: HashSet<String>,
}

impl SpineSource {
    pub fn open(source: &Path) -> Result<Self, Status> {
        Self::open_with_atlas_alpha(source, UnmarkedAtlasAlpha::default())
    }

    pub fn open_with_atlas_alpha(
        source: &Path,
        unmarked_alpha: UnmarkedAtlasAlpha,
    ) -> Result<Self, Status> {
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
        let expected_atlas = parent.join(format!("{name}.atlas"));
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
            Some(path)
        } else {
            let mut candidates = fs::read_dir(parent)
                .map_err(io)?
                .filter_map(|v| v.ok().map(|e| e.path()))
                .filter(|p| {
                    p.extension()
                        .is_some_and(|s| s.eq_ignore_ascii_case("atlas"))
                        && p.is_file()
                });
            let found = candidates.next();
            if candidates.next().is_some() {
                return Err(Status::error(
                    "AMBIGUOUS_ATLAS",
                    "Multiple atlases; give the matching atlas the skeleton's file stem",
                ));
            }
            found
        };
        let data = fs::read(&source).map_err(io)?;
        let Some(atlas_path) = atlas_path else {
            if !source
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
            {
                return Err(Status::error(
                    "MISSING_ATLAS",
                    expected_atlas.display().to_string(),
                ));
            }
            let pages = super::regions::loose_image_paths(&data, parent, &expected_atlas)?;
            return Ok(Self {
                name: name.to_owned(),
                skeleton_path: source,
                data,
                atlas: None,
                pages,
                premultiplied_pages: HashSet::new(),
            });
        };
        let atlas = fs::read_to_string(&atlas_path).map_err(io)?;
        let mut names = HashSet::new();
        let mut pages = Vec::new();
        let mut premultiplied_pages = HashSet::new();
        for (line, pma) in super::atlas_pages(&atlas, &data, unmarked_alpha)? {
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
            if !names.insert(line) {
                return Err(Status::error("INVALID_ATLAS_PAGE", line));
            }
            pages.push((line.to_owned(), path));
            if pma {
                premultiplied_pages.insert(line.to_owned());
            }
        }
        Ok(Self {
            name: name.to_owned(),
            skeleton_path: source,
            data,
            atlas: Some((atlas_path, atlas)),
            pages,
            premultiplied_pages,
        })
    }
}
