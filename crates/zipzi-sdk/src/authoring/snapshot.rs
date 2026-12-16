use super::*;
use zipzi_core::state::DocumentState;
use zipzi_project::ResourceView;

/// A validated model/resource pair. Resource ownership cannot be separated by callers.
#[derive(Debug, Clone)]
pub struct Snapshot {
    document: DocumentState,
    resources: ResourceView,
}
impl Snapshot {
    pub fn new(document: DocumentState, resources: ResourceView) -> Result<Self, Status> {
        let resources = resources.for_state(&document)?;
        Ok(Self {
            document,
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
        if self.document.shares_asset_records(&document) {
            return Ok(Self {
                document,
                resources: self.resources.clone(),
            });
        }
        Self::new(document, resources.clone())
    }
    pub(super) fn with_stage_format(mut self) -> Self {
        self.document = self.document.with_stage_format();
        self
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
