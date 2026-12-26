use super::UnmarkedAtlasAlpha;
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    io::{BufRead, BufReader, Read},
    path::{Component, Path, PathBuf},
};
use zipzi_core::Status;

fn source_error(action: &str, path: &Path, error: std::io::Error) -> Status {
    Status::error("SPINE_IO", format!("{action} {}: {error}", path.display()))
}

/// Recognize Spine binary exports, including Unity's compound extension.
pub fn binary_skeleton_stem(path: &Path) -> Option<&OsStr> {
    let path = if path.extension()?.eq_ignore_ascii_case("bytes") {
        Path::new(path.file_stem()?)
    } else {
        path
    };
    if path.extension()?.eq_ignore_ascii_case("skel") {
        path.file_stem()
    } else {
        None
    }
}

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
        let source = source
            .canonicalize()
            .map_err(|e| source_error("Resolve skeleton", source, e))?;
        let parent = source
            .parent()
            .ok_or_else(|| Status::error("INVALID_SPINE", "Missing source directory"))?;
        // Reject Unity containers before scanning for atlases or loading a whole bundle.
        let io = |e| source_error("Read skeleton", &source, e);
        let mut reader = BufReader::new(fs::File::open(&source).map_err(io)?);
        if reader.fill_buf().map_err(io)?.starts_with(b"UnityFS\0") {
            return Err(Status::error(
                "UNSUPPORTED_SPINE_CONTAINER",
                "UnityFS AssetBundle. Select a Spine .json, .skel or .skel.bytes skeleton instead.",
            ));
        }
        let file_stem = source
            .file_stem()
            .and_then(OsStr::to_str)
            .ok_or_else(|| Status::error("INVALID_SPINE", "Missing file stem"))?;
        let stem = binary_skeleton_stem(&source)
            .and_then(OsStr::to_str)
            .unwrap_or(file_stem);
        let name = stem.strip_suffix(".4.3").unwrap_or(stem);
        let expected_atlas = parent.join(format!("{name}.atlas"));
        // A Unity text atlas must match the skeleton itself. Directory and
        // edition names are only hints for the original .atlas lookup.
        let matching = ["atlas", "atlas.txt"]
            .into_iter()
            .map(|ext| parent.join(format!("{stem}.{ext}")));
        let alternatives = [
            (file_stem != stem).then_some(file_stem),
            (name != stem).then_some(name),
            name.strip_suffix("-ui"),
            name.strip_suffix("-pro"),
            name.strip_suffix("-ess"),
            parent.file_name().and_then(|n| n.to_str()),
        ]
        .into_iter()
        .flatten()
        .map(|n| parent.join(format!("{n}.atlas")));
        let atlas_path = if let Some(path) = matching.chain(alternatives).find(|p| p.is_file()) {
            Some(path)
        } else {
            let mut candidates = fs::read_dir(parent)
                .map_err(|e| source_error("List atlas directory", parent, e))?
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
        let mut data = Vec::new();
        reader.read_to_end(&mut data).map_err(io)?;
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
        let atlas = fs::read_to_string(&atlas_path)
            .map_err(|e| source_error("Read atlas", &atlas_path, e))?;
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
            let path = parent.join(relative);
            let path = path
                .canonicalize()
                .map_err(|e| source_error("Resolve atlas page", &path, e))?;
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atlas_read_error_identifies_the_companion_file() {
        let dir = tempfile::tempdir().unwrap();
        let skeleton = dir.path().join("actor.skel");
        let atlas = dir.path().join("actor.atlas");
        fs::write(&skeleton, []).unwrap();
        fs::write(&atlas, [0xff]).unwrap();
        let error = SpineSource::open(&skeleton).err().unwrap();
        assert_eq!(error.code, "SPINE_IO");
        assert!(error.message.starts_with("Read atlas "));
        assert!(error
            .message
            .contains(&atlas.canonicalize().unwrap().display().to_string()));
    }

    #[test]
    fn unity_skeletons_resolve_matching_text_atlas_before_unrelated_atlases() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        fs::write(dir.join("other.atlas"), "missing.png").unwrap();
        fs::write(dir.join("hero.v2.atlas.txt"), "page.png\nsize: 16,16").unwrap();
        let page = dir.join("page.png");
        fs::write(&page, []).unwrap();

        for (file, data) in [
            (
                "hero.v2.SKEL.Bytes",
                include_bytes!("../../../fixtures/spine_compat/reach-4.2.skel").as_slice(),
            ),
            (
                "hero.v2.json",
                include_bytes!("../../../fixtures/spine_compat/source-3.7.json").as_slice(),
            ),
        ] {
            let path = dir.join(file);
            fs::write(&path, data).unwrap();
            let source = SpineSource::open(&path).unwrap();
            assert_eq!(source.name, "hero.v2");
            assert_eq!(source.data, data);
            assert_eq!(
                source.pages,
                [("page.png".into(), page.canonicalize().unwrap())]
            );
        }
        assert!(binary_skeleton_stem(Path::new("other.bytes")).is_none());
    }

    #[test]
    fn standard_atlas_wins_and_missing_atlas_is_still_reported_for_skeletons() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let path = dir.join("hero.skel.bytes");
        fs::write(
            &path,
            include_bytes!("../../../fixtures/spine_compat/reach-4.2.skel"),
        )
        .unwrap();
        let err = SpineSource::open(&path).err().unwrap();
        assert_eq!(err.code, "MISSING_ATLAS");
        assert!(err.message.ends_with("hero.atlas"));
        fs::write(dir.join("hero.atlas.txt"), "missing.png").unwrap();
        fs::write(dir.join("hero.atlas"), "page.png\nsize: 16,16").unwrap();
        fs::write(dir.join("page.png"), []).unwrap();
        let source = SpineSource::open(&path).unwrap();
        assert!(source.atlas.unwrap().0.ends_with("hero.atlas"));
    }

    #[test]
    fn text_atlases_never_match_directory_or_shortened_names() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path().join("characters");
        fs::create_dir_all(dir.join("images")).unwrap();
        let page = dir.join("images/tile.png");
        fs::write(&page, []).unwrap();
        let mut data: serde_json::Value = serde_json::from_str(include_str!(
            "../../../fixtures/spine_compat/source-3.7.json"
        ))
        .unwrap();
        data["skeleton"]["images"] = "images/".into();
        let path = dir.join("hero-pro.json");
        fs::write(&path, data.to_string()).unwrap();

        for atlas in ["characters.atlas.txt", "hero.atlas.txt"] {
            fs::write(dir.join(atlas), "missing.png").unwrap();
            let source = SpineSource::open(&path).unwrap();
            assert!(source.atlas.is_none());
            assert_eq!(
                source.pages,
                [("tile".into(), page.canonicalize().unwrap())]
            );
            fs::remove_file(dir.join(atlas)).unwrap();
        }
    }

    #[test]
    fn compound_extension_retains_the_original_file_stem_for_atlas_lookup() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let path = dir.join("hero.v2.skel.bytes");
        fs::write(
            &path,
            include_bytes!("../../../fixtures/spine_compat/reach-4.2.skel"),
        )
        .unwrap();
        fs::write(dir.join("other.atlas"), "missing.png").unwrap();
        fs::write(dir.join("hero.v2.skel.atlas"), "page.png\nsize: 16,16").unwrap();
        fs::write(dir.join("page.png"), []).unwrap();
        let source = SpineSource::open(&path).unwrap();
        assert_eq!(source.name, "hero.v2");
        assert!(source.atlas.unwrap().0.ends_with("hero.v2.skel.atlas"));

        fs::write(dir.join("hero.v2.atlas.txt"), "page.png\nsize: 16,16").unwrap();
        let source = SpineSource::open(&path).unwrap();
        assert!(source.atlas.unwrap().0.ends_with("hero.v2.atlas.txt"));
    }

    #[test]
    fn unityfs_is_diagnosed_before_atlas_lookup() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("scene.bundle");
        fs::write(&path, b"UnityFS\0").unwrap();
        for atlas in ["one.atlas", "two.atlas"] {
            fs::write(temp.path().join(atlas), []).unwrap();
        }
        let err = SpineSource::open(&path).err().unwrap();
        assert_eq!(err.code, "UNSUPPORTED_SPINE_CONTAINER");
    }
}
