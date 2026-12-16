//! Concrete panel identity and shared input surface identity are distinct.
use crate::viewports::{ViewportPanel, ViewportSurface};
use gpui_kit::component::dock::{BasePanelView, PanelId, panel_handle};
use gpui_kit::{App, Entity, EntityId};
use std::{collections::HashMap, sync::Arc};
use zipzi_editor_core::{LayoutTemplate, ViewportId};

pub(super) struct ViewportEntry {
    pub id: ViewportId,
    pub panel_id: PanelId,
    pub workspace: LayoutTemplate,
    pub surface: Entity<ViewportSurface>,
    pub panel: Arc<dyn BasePanelView>,
}
pub(super) struct ViewportPanels {
    active: EntityId,
    views: HashMap<EntityId, ViewportEntry>,
}
impl ViewportPanels {
    pub fn new(
        modeling: Entity<ViewportPanel>,
        animation: Entity<ViewportPanel>,
        cx: &App,
    ) -> Self {
        let active = modeling.read(cx).surface.entity_id();
        let views = [
            (LayoutTemplate::Modeling, modeling),
            (LayoutTemplate::Animation, animation),
        ]
        .into_iter()
        .map(|(workspace, panel)| {
            let surface = panel.read(cx).surface.clone();
            let id = surface.read(cx).viewport;
            (
                surface.entity_id(),
                ViewportEntry {
                    id,
                    panel_id: PanelId::from(panel.entity_id()),
                    workspace,
                    surface,
                    panel: panel_handle(panel),
                },
            )
        })
        .collect();
        Self { active, views }
    }
    pub fn active(&self, workspace: LayoutTemplate) -> &ViewportEntry {
        self.views
            .get(&self.active)
            .filter(|view| view.workspace == workspace)
            .unwrap_or_else(|| {
                self.views
                    .values()
                    .find(|view| view.workspace == workspace)
                    .unwrap()
            })
    }
    pub fn activate(&mut self, id: EntityId) {
        if self.views.contains_key(&id) {
            self.active = id;
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = &ViewportEntry> {
        self.views.values()
    }
    pub fn panel_id(&self, workspace: LayoutTemplate) -> PanelId {
        self.active(workspace).panel_id
    }
}
