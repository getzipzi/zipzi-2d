//! Host texture metadata for backends supporting versioned mask inputs.
use crate::{TextureCatalog, TextureInfo};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug)]
pub struct SourceTexture<V> {
    /// Premultiplied source view owned by the host.
    pub view: V,
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Debug)]
pub struct SourceTextures<V> {
    textures: HashMap<String, SourceTexture<V>>,
    revisions: HashMap<String, u64>,
    repeating: HashSet<String>,
}

impl<V> Default for SourceTextures<V> {
    fn default() -> Self {
        Self::new(HashMap::new())
    }
}

impl<V> SourceTextures<V> {
    pub fn new(textures: HashMap<String, SourceTexture<V>>) -> Self {
        Self {
            textures,
            revisions: HashMap::new(),
            repeating: HashSet::new(),
        }
    }

    pub fn get(&self, id: &str) -> Option<&SourceTexture<V>> {
        self.textures.get(id)
    }

    /// Consecutive draws often share a source atlas. Keep the most recent
    /// lookup local to one encoding so a later catalog can replace its view.
    #[inline]
    pub fn resolver<'a>(
        &'a self,
    ) -> impl FnMut(&'a str) -> Result<V, zipzi_contract::model::Status> + 'a
    where
        V: Copy,
    {
        let mut last = None;
        move |id| {
            if let Some((key, view)) = last {
                if key == id {
                    return Ok(view);
                }
            }
            let view = self
                .get(id)
                .ok_or_else(|| zipzi_contract::model::Status::error("MISSING_TEXTURE", id))?
                .view;
            last = Some((id, view));
            Ok(view)
        }
    }

    pub fn set_repeat(&mut self, id: impl Into<String>, repeat: bool) {
        let id = id.into();
        if repeat {
            self.repeating.insert(id);
        } else {
            self.repeating.remove(&id);
        }
    }

    pub fn repeats(&self, id: &str) -> bool {
        self.repeating.contains(id)
    }

    pub fn set_revision(&mut self, id: impl Into<String>, revision: u64) {
        self.revisions.insert(id.into(), revision);
    }

    pub fn revision(&self, id: &str) -> Option<u64> {
        self.revisions.get(id).copied()
    }
}

impl<V> TextureCatalog for SourceTextures<V> {
    fn texture_info(&self, id: &str) -> Option<TextureInfo> {
        self.get(id).map(|texture| TextureInfo {
            width: texture.width,
            height: texture.height,
        })
    }
}

#[test]
fn revision_and_sampling_are_independent_of_view_ownership() {
    let mut textures = SourceTextures::new(HashMap::from([(
        "image".into(),
        SourceTexture {
            view: (),
            width: 3,
            height: 7,
        },
    )]));
    assert_eq!(textures.revision("image"), None);
    textures.set_revision("image", 0);
    textures.set_repeat("image", true);
    assert!(textures.repeats("image"));
    textures.set_repeat("image", false);
    assert!(!textures.repeats("image"));
    assert_eq!(textures.revision("image"), Some(0));
    assert_eq!(
        textures.texture_info("image"),
        Some(TextureInfo {
            width: 3,
            height: 7
        })
    );
}
