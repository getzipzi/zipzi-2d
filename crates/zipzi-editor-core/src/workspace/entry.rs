//! A busy document retains presentation data while Runtime owns the operation.
use super::*;

pub(super) struct Entry {
    pub(super) id: DocumentId,
    pub(super) workspace: WorkspaceKind,
    pub(super) context: crate::EditingContext,
    state: EntryState,
}
enum EntryState {
    Ready(DocumentSession),
    Busy(BusyState),
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BusyKind {
    LocalSave(OperationId),
    LocalReopen(OperationId),
    ExternalSave(zipzi_runtime::JobId),
}
pub(super) struct BusyState {
    pub(super) kind: BusyKind,
    session: Option<DocumentSession>,
    pub(super) close_after_save: Option<DeferredClose>,
    frozen: FrozenDocument,
}
struct FrozenDocument {
    summary: DocumentSummary,
    layers: Vec<Layer>,
    selected: Option<Layer>,
    trees: [Vec<TreeNode>; 3],
    views: HashMap<crate::ViewportId, crate::ViewportState>,
}
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum DeferredClose {
    Document,
    Exit,
}
impl Entry {
    pub(super) fn new(
        id: DocumentId,
        workspace: WorkspaceKind,
        mut session: DocumentSession,
        unified: bool,
    ) -> Self {
        if unified {
            session.document.tabs.mode = crate::timeline::TargetMode::Function;
        }
        Self {
            id,
            workspace,
            context: if unified {
                crate::EditingContext::Animation
            } else {
                workspace.into()
            },
            state: EntryState::Ready(session),
        }
    }
    /// A window may attach during a hosted save. Only change the retained
    /// UI target. Runtime still owns the operation and its frozen snapshot.
    pub(super) fn enable_function_editor(&mut self) {
        self.context = crate::EditingContext::Animation;
        let session = match &mut self.state {
            EntryState::Ready(s) => s,
            EntryState::Busy(s) => s.session.as_mut().expect("busy entry retains session"),
        };
        session.document.tabs.mode = crate::timeline::TargetMode::Function;
    }

    pub(super) fn restore_session(&mut self) -> Option<DeferredClose> {
        let saving = match &mut self.state {
            EntryState::Busy(saving) => saving,
            _ => return None,
        };
        let close = saving.close_after_save;
        let mut session = saving.session.take().unwrap();
        for (&id, &state) in &saving.frozen.views {
            session.views.entry(id).or_insert(state);
        }
        for state in session.views.values_mut() {
            state.revision += 1;
        }
        // Busy unbound the viewports and retired their GPU images. A paused
        // animation needs a new request even when IO did not change its pose.
        session.animation.playback.barrier();
        self.state = EntryState::Ready(session);
        close
    }
    pub(super) fn hosted_session_id(&self) -> zipzi_sdk::SessionKey {
        match &self.state {
            EntryState::Ready(s) => s.document.session.id,
            EntryState::Busy(s) => s.session.as_ref().unwrap().document.session.id,
        }
    }
    pub(super) fn session(&self) -> Option<&DocumentSession> {
        match &self.state {
            EntryState::Ready(session) => Some(session),
            EntryState::Busy(_) => None,
        }
    }
    pub(super) fn session_mut(&mut self) -> Option<&mut DocumentSession> {
        match &mut self.state {
            EntryState::Ready(session) => Some(session),
            EntryState::Busy(_) => None,
        }
    }
    pub(super) fn busy(&self) -> Option<&BusyState> {
        match &self.state {
            EntryState::Busy(saving) => Some(saving),
            EntryState::Ready(_) => None,
        }
    }
    pub(super) fn busy_mut(&mut self) -> Option<&mut BusyState> {
        match &mut self.state {
            EntryState::Busy(saving) => Some(saving),
            EntryState::Ready(_) => None,
        }
    }
    pub(super) fn begin_busy(
        &mut self,
        kind: BusyKind,
        close_after_save: Option<DeferredClose>,
    ) -> Result<()> {
        let session = self
            .session()
            .ok_or_else(|| anyhow!("Document file operation is in progress"))?;
        let view = session.document().view();
        let layers = view.layers();
        let selected = session
            .document()
            .selected_id()
            .and_then(|id| layers.iter().find(|layer| layer.id == id))
            .cloned();
        let frozen = FrozenDocument {
            summary: DocumentSummary::read(self.id, session),
            layers,
            selected,
            trees: [
                crate::HierarchyKind::Part,
                crate::HierarchyKind::Deformer,
                crate::HierarchyKind::Bone,
            ]
            .map(|kind| view.structure_tree(kind)),
            views: session.views.clone(),
        };
        let state = std::mem::replace(
            &mut self.state,
            EntryState::Busy(BusyState {
                kind,
                session: None,
                close_after_save,
                frozen,
            }),
        );
        let EntryState::Ready(session) = state else {
            unreachable!("session checked before busy transition")
        };
        self.busy_mut().unwrap().session = Some(session);
        Ok(())
    }
    pub(super) fn summary(&self) -> DocumentSummary {
        match &self.state {
            EntryState::Ready(session) => DocumentSummary::read(self.id, session),
            EntryState::Busy(saving) => saving.frozen.summary.clone(),
        }
    }
    pub(super) fn layers(&self) -> Vec<Layer> {
        match &self.state {
            EntryState::Ready(session) => session.document().layers(),
            EntryState::Busy(saving) => saving.frozen.layers.clone(),
        }
    }
    pub(super) fn structure_tree(&self, kind: crate::HierarchyKind) -> Vec<TreeNode> {
        match &self.state {
            EntryState::Ready(session) => session.document().structure_tree(kind),
            EntryState::Busy(saving) => saving.frozen.trees[kind as usize].clone(),
        }
    }
    pub(super) fn selected_layer_id(&self) -> Option<&str> {
        match &self.state {
            EntryState::Ready(session) => session.document().selected_id(),
            EntryState::Busy(saving) => saving
                .frozen
                .selected
                .as_ref()
                .map(|layer| layer.id.as_str()),
        }
    }
    pub(super) fn selected_layer(&self) -> Option<Layer> {
        match &self.state {
            EntryState::Ready(session) => session.document().selected_layer(),
            EntryState::Busy(saving) => saving.frozen.selected.clone(),
        }
    }
    pub(super) fn viewport_state(
        &self,
        viewport: crate::ViewportId,
    ) -> Option<crate::ViewportState> {
        match &self.state {
            EntryState::Ready(session) => session
                .views
                .contains_key(&viewport)
                .then(|| session.view_state(viewport)),
            EntryState::Busy(saving) => saving.frozen.views.get(&viewport).copied(),
        }
    }
    pub(super) fn ensure_viewport_state(&mut self, viewport: crate::ViewportId) {
        match &mut self.state {
            EntryState::Ready(session) => {
                session.views.entry(viewport).or_default();
            }
            EntryState::Busy(saving) => {
                saving.frozen.views.entry(viewport).or_default();
            }
        }
    }
}
