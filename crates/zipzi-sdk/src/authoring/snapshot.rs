use super::*;
use zipzi_animation::playback::{self, CompiledModel};
use zipzi_core::state::DocumentState;
use zipzi_project::ResourceView;

#[derive(Debug, Default)]
struct PlaybackCache {
    full: std::sync::OnceLock<Result<CompiledModel, Status>>,
    // Bound the viewport cache to the last selection. In-flight actors
    // keep older immutable plans alive without pinning the whole library.
    selected: std::sync::Mutex<Option<(String, CompiledModel)>>,
}

/// A validated model/resource pair. Resource ownership cannot be separated by callers.
#[derive(Debug, Clone)]
pub struct Snapshot {
    document: DocumentState,
    resources: ResourceView,
    base_playback: zipzi_animation::playback::WeakModel,
    playback: std::sync::Arc<PlaybackCache>,
}
impl Snapshot {
    pub fn new(document: DocumentState, resources: ResourceView) -> Result<Self, Status> {
        let resources = resources.for_state(&document)?;
        Ok(Self {
            document,
            base_playback: Default::default(),
            playback: Default::default(),
            resources,
        })
    }
    pub(super) fn derive_candidate(
        &self,
        document: DocumentState,
        resources: &ResourceView,
    ) -> Result<Self, Status> {
        // A Draft adds immutable images with unique resource keys. When its asset
        // records are shared with this verified input, it references exactly the
        // already paired versions and needs no second pass over the asset table.
        let resources = if self.document.shares_asset_records(&document) {
            self.resources.clone()
        } else {
            resources.for_state(&document)?
        };
        // Plans bind texture IDs, never pixels. Eval checks the ordered IDs,
        // geometry and motion layouts again before reusing a block. A new
        // resource view must still pair with a fresh handle generation.
        let base_playback = self
            .playback
            .full
            .get()
            .and_then(|v| v.as_ref().ok())
            .map(CompiledModel::downgrade)
            .or_else(|| {
                self.playback
                    .selected
                    .lock()
                    .unwrap()
                    .as_ref()
                    .map(|(_, m)| m.downgrade())
            })
            .unwrap_or_else(|| self.base_playback.clone());
        Ok(Self {
            document,
            resources,
            base_playback,
            playback: Default::default(),
        })
    }

    /// Compile the immutable playback model without an export or game dependency.
    pub fn compile_playback(&self) -> Result<zipzi_animation::playback::CompiledModel, Status> {
        self.playback
            .full
            .get_or_init(|| {
                let input = zipzi_animation::playback::model_input(&self.document)?;
                zipzi_animation::playback::prepare_model(
                    &self.document,
                    input,
                    self.base_playback.upgrade().as_ref(),
                )
            })
            .clone()
    }

    /// Compile the clip and rig dependencies for a plain viewport.
    /// Other motion roots and expression schedules require compile_playback.
    pub fn compile_motion_playback(&self, id: &str) -> Result<CompiledModel, Status> {
        let previous = {
            let cache = self.playback.selected.lock().unwrap();
            if let Some((clip, model)) = cache.as_ref() {
                if clip == id {
                    return Ok(model.clone());
                }
            }
            cache.as_ref().map(|(_, model)| model.clone())
        };
        let prior = previous
            .or_else(|| self.playback.full.get()?.as_ref().ok().cloned())
            .or_else(|| self.base_playback.upgrade());
        let input = playback::motion_input(&self.document, id)?;
        let model = playback::prepare_model(&self.document, input, prior.as_ref())?;
        let mut cache = self.playback.selected.lock().unwrap();
        if let Some((clip, existing)) = cache.as_ref() {
            if clip == id {
                return Ok(existing.clone());
            }
        }
        *cache = Some((id.into(), model.clone()));
        Ok(model)
    }

    pub fn document(&self) -> &DocumentState {
        &self.document
    }
    pub fn resources(&self) -> &ResourceView {
        &self.resources
    }
    pub fn content_id(&self) -> ContentId {
        self.document.content_id()
    }
}

/// Query provenance travels with the frozen input, including candidate sequence.
#[derive(Debug, Clone)]
pub struct SourcedSnapshot {
    pub source: QuerySource,
    pub snapshot: Snapshot,
}

/// Retain the exact image versions for explicitly copied textures. A copied
/// mesh alone continues to read the destination's current texture.
#[derive(Debug, Clone)]
pub struct ObjectClipboard {
    pub(super) objects: zipzi_core::state::ObjectClipboard,
    pub(super) images: Vec<zipzi_project::ImageResource>,
}

impl Snapshot {
    pub fn capture_objects(&self, ids: &[String]) -> Result<ObjectClipboard, Status> {
        let objects = self.document.capture_objects(ids)?;
        let images = ids
            .iter()
            .filter_map(|id| match &self.document.asset(id)?.content {
                zipzi_core::state::AssetContent::Image { resource, .. } => {
                    self.resources.image(*resource).cloned()
                }
                _ => None,
            })
            .collect();
        Ok(ObjectClipboard { objects, images })
    }
}
