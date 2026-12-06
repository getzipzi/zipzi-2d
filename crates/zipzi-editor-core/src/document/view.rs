use super::*;
use crate::{ObjectIndex, ObjectRef};
use std::sync::{
    Mutex, OnceLock, RwLock, Weak,
    atomic::{AtomicU64, Ordering},
};
use zipzi_core::state::{ContentId, DocumentState};
use zipzi_sdk::{QuerySource, SourcedSnapshot, Version};

/// One immutable capture of the published document or the active candidate.
/// Reading projections from this handle never takes a second model snapshot.
pub struct DocumentView {
    captured: SourcedSnapshot,
    capture: u64,
    pub(super) projections: Arc<DocumentProjections>,
    objects: OnceLock<Arc<ObjectIndex>>,
    runtime: Weak<RwLock<zipzi_runtime::Runtime>>,
    client: zipzi_runtime::ClientId,
}

pub(super) struct DocumentProjections {
    capture: AtomicU64,
    objects: Mutex<Option<IndexedObjects>>,
    pub(super) parameter_keyforms: Mutex<projection::KeyformCoverage>,
    pub(super) parameter_visuals: Mutex<projection::ParameterVisualCache>,
    pub(super) states: Mutex<Option<object_state::CachedObjectStates>>,
    pub(super) trees: Mutex<[Option<crate::tree::TreeProjection>; 3]>,
    #[cfg(test)]
    pub(super) object_index_builds: std::sync::atomic::AtomicUsize,
}

struct IndexedObjects {
    capture: u64,
    source: QuerySource,
    model: DocumentState,
    index: Arc<ObjectIndex>,
}

pub(super) enum IndexInput {
    Snapshot(ContentId),
    RestoredDraft(zipzi_sdk::DraftSource),
}

impl From<ContentId> for IndexInput {
    fn from(content: ContentId) -> Self {
        Self::Snapshot(content)
    }
}

impl From<zipzi_sdk::DraftSource> for IndexInput {
    fn from(source: zipzi_sdk::DraftSource) -> Self {
        Self::RestoredDraft(source)
    }
}

impl IndexedObjects {
    fn new(capture: u64, source: &SourcedSnapshot, index: Arc<ObjectIndex>) -> Self {
        Self {
            capture,
            source: source.source,
            model: source.snapshot.document().clone(),
            index,
        }
    }
}

impl DocumentProjections {
    pub(super) fn new(captured: SourcedSnapshot, index: Arc<ObjectIndex>) -> Self {
        Self {
            capture: AtomicU64::new(1),
            objects: Mutex::new(Some(IndexedObjects::new(0, &captured, index))),
            parameter_keyforms: Mutex::default(),
            parameter_visuals: Mutex::default(),
            states: Mutex::default(),
            trees: Mutex::default(),
            #[cfg(test)]
            object_index_builds: std::sync::atomic::AtomicUsize::new(1),
        }
    }

    fn build(&self, model: &DocumentState, previous: Option<&ObjectIndex>) -> Arc<ObjectIndex> {
        #[cfg(test)]
        self.object_index_builds.fetch_add(1, Ordering::Relaxed);
        Arc::new(ObjectIndex::build_from_previous(model, previous))
    }

    pub(super) fn published_model_before(&self, version: Version) -> Option<DocumentState> {
        let cached = self.objects.lock().unwrap();
        let cached = cached.as_ref()?;
        let QuerySource::Published(previous) = cached.source else {
            return None;
        };
        (previous.session == version.session
            && previous.generation == version.generation
            && previous.revision.checked_add(1) == Some(version.revision))
        .then(|| cached.model.clone())
    }
}

impl Document {
    pub fn view(&self) -> DocumentView {
        self.view_of(self.sourced_model())
    }

    pub(crate) fn committed_view(&self) -> DocumentView {
        self.view_of(self.session.sourced_snapshot())
    }

    pub fn object_details_json(&self, object: &ObjectRef) -> Option<serde_json::Value> {
        self.view().object_details_json(object)
    }

    pub(super) fn view_of(&self, captured: SourcedSnapshot) -> DocumentView {
        DocumentView {
            captured,
            capture: self.projections.capture.fetch_add(1, Ordering::Relaxed),
            projections: self.projections.clone(),
            objects: OnceLock::new(),
            runtime: Arc::downgrade(&self.session.host.runtime),
            client: self.session.host.client_id(),
        }
    }

    pub(crate) fn view_of_motion_edit(
        &self,
        baseline: &SourcedSnapshot,
        candidate: &SourcedSnapshot,
        motion: &str,
    ) -> DocumentView {
        let base = self.view_of(baseline.clone());
        let mut view = self.view_of(candidate.clone());
        let mut index = base.object_index();
        // Timeline drafts modify one clip. Keep their index separate from
        // the published cache so cancel does not invalidate that cache.
        if base.model().content_id() != view.model().content_id()
            && !base.model().motion(motion).is_some_and(|old| {
                ObjectIndex::update_shared(&mut index, |index| {
                    index.refresh_motion_clip(view.model(), old)
                })
            })
        {
            index = self
                .projections
                .build(view.model(), Some(&base.object_index()));
        }
        view.objects = OnceLock::from(index);
        view
    }

    /// Apply a narrow candidate patch only to an index of its exact input.
    pub(super) fn update_object_index(
        &self,
        before: impl Into<IndexInput>,
        after: &SourcedSnapshot,
        update: impl FnOnce(&mut Arc<ObjectIndex>, &DocumentState) -> bool,
    ) {
        let mut cache = self.projections.objects.lock().unwrap();
        let before = before.into();
        let Some(cached) = cache.as_mut().filter(|cached| match before {
            IndexInput::Snapshot(content) => cached.model.content_id() == content,
            IndexInput::RestoredDraft(draft) => {
                after.source == QuerySource::Published(draft.base)
                    && matches!(cached.source, QuerySource::Draft(source) if source.draft == draft.draft && source.base == draft.base)
            }
        })
        else {
            return;
        };
        if update(&mut cached.index, after.snapshot.document()) {
            let capture = self.projections.capture.fetch_add(1, Ordering::Relaxed);
            *cached = IndexedObjects::new(capture, after, cached.index.clone());
        } else {
            *cache = None;
        }
    }

    pub(super) fn published_at(&self, version: Version) -> Option<SourcedSnapshot> {
        let snapshot = self.session.sourced_snapshot();
        (snapshot.source == QuerySource::Published(version)).then_some(snapshot)
    }
}

impl DocumentView {
    pub fn object_details_json(&self, object: &ObjectRef) -> Option<serde_json::Value> {
        self.object_index().details_json(self.model(), object)
    }

    pub fn source(&self) -> QuerySource {
        self.captured.source
    }

    pub fn model(&self) -> &DocumentState {
        self.captured.snapshot.document()
    }

    pub fn export_settings(&self) -> zipzi_core::ExportSettings {
        self.model().setup().export
    }

    pub(super) fn layer(&self, id: &str) -> Option<Layer> {
        let model = self.model();
        let mesh = model.mesh(id)?;
        Some(Layer {
            id: mesh.id.clone(),
            name: mesh.name.clone(),
            opacity: mesh.appearance.opacity,
            visible: !model.editor_state().get(id).hidden_in_editor,
            vertices: mesh.vertex_ids.len(),
            triangles: mesh.triangles.len(),
        })
    }

    pub fn layers(&self) -> Vec<Layer> {
        self.model()
            .mesh_order()
            .iter()
            .filter_map(|id| self.layer(id))
            .collect()
    }

    pub fn object_index(&self) -> Arc<ObjectIndex> {
        self.objects
            .get_or_init(|| self.resolve_object_index())
            .clone()
    }

    fn resolve_object_index(&self) -> Arc<ObjectIndex> {
        let model = self.model();
        let mut cache = self.projections.objects.lock().unwrap();
        if let Some(cached) = cache.as_mut() {
            if cached.model.content_id() == model.content_id() {
                if self.capture > cached.capture {
                    cached.capture = self.capture;
                    cached.source = self.source();
                }
                return cached.index.clone();
            }
            if self.capture < cached.capture {
                return self.projections.build(model, Some(&cached.index));
            }
            if self.advance_published_index(cached) {
                return cached.index.clone();
            }
        }
        let index = self
            .projections
            .build(model, cache.as_ref().map(|cached| cached.index.as_ref()));
        *cache = Some(IndexedObjects::new(
            self.capture,
            &self.captured,
            index.clone(),
        ));
        index
    }

    fn advance_published_index(&self, cached: &mut IndexedObjects) -> bool {
        let (QuerySource::Published(from), QuerySource::Published(to)) =
            (cached.source, self.source())
        else {
            return false;
        };
        if from.session != to.session
            || from.generation != to.generation
            || from.revision >= to.revision
        {
            return false;
        }
        let Some(runtime) = self.runtime.upgrade() else {
            return false;
        };
        let receipts = runtime
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .publications_since(self.client, from);
        let Ok(mut receipts) = receipts else {
            return false;
        };
        receipts
            .truncate(receipts.partition_point(|receipt| receipt.version.revision <= to.revision));
        if !receipts
            .last()
            .is_some_and(|r| r.version == to && r.content == self.model().content_id())
            || receipts.len() as u64 != to.revision - from.revision
        {
            return false;
        }
        let keep_trees = receipts.iter().all(|r| {
            r.writes.only_editor_state_changed()
                || authoring::keeps_hierarchy_trees(&r.writes, &cached.model, self.model())
        });
        let previous = keep_trees.then(|| cached.index.clone());
        for receipt in receipts {
            if receipt.writes.only_editor_state_changed() {
                continue;
            }
            if !ObjectIndex::update_shared(&mut cached.index, |index| {
                super::authoring::refresh_index(index, &receipt.writes, &cached.model, self.model())
            }) {
                return false;
            }
        }
        if let Some(previous) = previous {
            self.projections
                .retain_hierarchy_trees(&previous, &cached.index);
        }
        *cached = IndexedObjects::new(self.capture, &self.captured, cached.index.clone());
        true
    }

    pub fn object_state_index(&self) -> Arc<ObjectStateIndex> {
        object_state::read_object_states(self.model(), self.capture, &self.projections.states)
    }
}
