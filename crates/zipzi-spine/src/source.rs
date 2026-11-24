use std::{
    collections::HashSet,
    fs,
    path::{Component, Path, PathBuf},
};
use zipzi_core::Status;

/// Skeleton, adjacent atlas and validated texture page paths in atlas order.
pub struct SpineSource {
    pub name: String,
    pub skeleton_path: PathBuf,
    pub atlas_path: PathBuf,
    pub data: Vec<u8>,
    pub atlas: String,
    pub pages: Vec<(String, PathBuf)>,
    pub premultiplied_pages: HashSet<String>,
}

impl SpineSource {
    pub fn open(source: &Path) -> Result<Self, Status> {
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
        let mut names = HashSet::new();
        let mut pages = Vec::new();
        let mut premultiplied_pages = HashSet::new();
        for (line, pma) in super::atlas_pages(&atlas)? {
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
            atlas_path,
            data,
            atlas,
            pages,
            premultiplied_pages,
        })
    }
}
