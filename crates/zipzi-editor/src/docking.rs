use super::*;
use gpui_kit::component::dock::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::{rc::Rc, sync::Arc};
use zipzi_editor_core::{LayoutId, LayoutTemplate, PANELS, PanelKind};

pub(super) mod add_panel;
pub(crate) mod header;
mod input;
mod layout;
pub(crate) mod library;
mod persistence;
mod registry;
mod skin;
mod viewports;
mod workspace;
pub use layout::LayoutConfig;
pub(crate) use layout::LayoutPreset;
#[cfg(test)]
pub use layout::validate_layout;
use layout::{layout_version, timeline_height};
use persistence::LayoutWriter;

type PanelViews = HashMap<PanelKind, RegisteredPanel>;
type RemovePanel = Box<dyn Fn(&mut DockArea, &mut Window, &mut Context<DockArea>)>;

struct RegisteredPanel {
    handle: Arc<dyn BasePanelView>,
    remove: RemovePanel,
}

impl RegisteredPanel {
    fn new<P: Panel>(panel: Entity<P>) -> Self {
        Self {
            handle: panel_handle(panel.clone()),
            remove: Box::new(move |area, window, cx| area.remove_panel(panel.clone(), window, cx)),
        }
    }
}

const REGIONS: [DockPlacement; 4] = [
    DockPlacement::Center,
    DockPlacement::Left,
    DockPlacement::Right,
    DockPlacement::Bottom,
];

pub struct DockWorkspace {
    pub(crate) input_regions: HashMap<PanelKind, crate::input_routing::InputRegion>,
    pub area: Entity<DockArea>,
    viewports: viewports::ViewportPanels,
    pub timeline: Entity<crate::panels::timeline::FunctionEditor>,
    pub timeline_id: zipzi_editor_core::TimelineId,
    pub assets: Entity<crate::panels::animation_panel::AnimationPanel>,
    pub animation_inspectors:
        HashMap<PanelKind, Entity<crate::panels::animation_panel::AnimationPanel>>,
    pub properties: Entity<crate::panels::PropertiesPanel>,
    pub part_tree: Entity<crate::panels::HierarchyTreePanel>,
    pub bone_tree: Entity<crate::panels::HierarchyTreePanel>,
    pub deformer_tree: Entity<crate::panels::HierarchyTreePanel>,
    pub parameters: Entity<crate::panels::ParametersPanel>,
    pub document_panels: std::collections::HashMap<
        zipzi_editor_core::PanelKind,
        Entity<crate::panels::DocumentPanel>,
    >,
    panels: Rc<PanelViews>,
    pub last_valid: DockAreaState,
    pub(crate) preset: LayoutPreset,
    pending_layout_measurement: bool,
    layout_id: LayoutId,
    layouts: HashMap<LayoutId, LayoutConfig>,
    layout_epoch: u64,
    writer: LayoutWriter,
    errors: Option<async_channel::Receiver<String>>,
}

impl DockWorkspace {
    pub fn active_viewport(&self) -> &Entity<crate::viewports::ViewportSurface> {
        &self.viewports.active(self.layout_id.template()).surface
    }

    pub(super) fn activate_viewport(&mut self, id: EntityId) {
        self.viewports.activate(id);
    }

    pub(super) fn viewport_surfaces(
        &self,
    ) -> impl Iterator<Item = &Entity<crate::viewports::ViewportSurface>> {
        self.viewports.iter().map(|entry| &entry.surface)
    }

    pub(super) fn canvas_node(&self, cx: &App) -> Option<NodeId> {
        let id = self.viewport_panel_id();
        let area = self.area.read(cx);
        REGIONS
            .into_iter()
            .find_map(|placement| area.layout(placement)?.find_panel_node(id))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn viewport_panel(&self) -> Arc<dyn BasePanelView> {
        self.viewports
            .active(self.layout_id.template())
            .panel
            .clone()
    }
    pub(crate) fn viewport_panel_id(&self) -> PanelId {
        self.viewports.panel_id(self.layout_id.template())
    }
    pub(crate) fn visible_viewports(&self, cx: &App) -> Vec<zipzi_editor_core::ViewportId> {
        self.viewports
            .iter()
            .filter(|entry| self.panel_displayed(entry.panel.panel_id(cx), cx))
            .map(|entry| entry.id)
            .collect()
    }

    pub fn contains(&self, kind: PanelKind, cx: &App) -> bool {
        self.area
            .read(cx)
            .panel(self.panels[&kind].handle.panel_id(cx))
            .is_some()
    }

    pub(crate) fn displayed(&self, kind: PanelKind, cx: &App) -> bool {
        let id = self.panels[&kind].handle.panel_id(cx);
        self.panel_displayed(id, cx)
    }
    pub(crate) fn notify_displayed(&self, kinds: &[PanelKind], cx: &mut App) {
        for &kind in kinds {
            if self.displayed(kind, cx) {
                App::notify(cx, self.panels[&kind].handle.view().entity_id());
            }
        }
    }
    fn panel_displayed(&self, id: PanelId, cx: &App) -> bool {
        let area = self.area.read(cx);
        let Some(region) = panel_region(area, id) else {
            return false;
        };
        if region != DockPlacement::Center && !area.is_dock_open(region) {
            return false;
        }
        let tree = area.layout(region).unwrap();
        let node = tree.find_panel_node(id).unwrap();
        if area.is_zoomed() && area.zoomed_group() != Some(node) {
            return false;
        }
        matches!(tree.find_node(node).unwrap().kind(), PaneRef::Tabs { panels, active_ix }
            if panels.get(active_ix) == Some(&id))
    }

    pub fn toggle(&self, kind: PanelKind, window: &mut Window, cx: &mut App) {
        if !kind.spec().available_in_layout(self.layout_id.template()) || kind.is_viewport() {
            return;
        }
        let panel = &self.panels[&kind];
        let id = panel.handle.panel_id(cx);
        let Some(region) = panel_region(self.area.read(cx), id) else {
            self.show(kind, None, window, cx);
            return;
        };
        self.area.update(cx, |area, cx| {
            if region != DockPlacement::Center && !area.is_dock_open(region) {
                area.toggle_dock(region, window, cx);
                area.select_panel(id, window, cx);
            } else {
                (panel.remove)(area, window, cx);
                prune_empty_docks(area, window, cx);
            }
        });
    }

    fn default_target(&self, kind: PanelKind, cx: &App) -> InsertTarget {
        let area = self.area.read(cx);
        use PanelKind::*;
        use gpui_kit::base::Placement;

        // The panel menu can reopen a panel near related tools in any saved layout.
        let (peers, anchor, placement): (&[_], _, _) = match kind {
            kind if self.layout_id.template() == LayoutTemplate::Animation
                && LayoutPreset::ANIMATION_HIERARCHY.contains(&kind) =>
            {
                (&LayoutPreset::ANIMATION_HIERARCHY, None, Placement::Left)
            }
            PartsTree | DrawOrder | Skins => (
                &[PartsTree, DrawOrder, Skins],
                [Deformers, BoneTree]
                    .into_iter()
                    .find(|kind| self.contains(*kind, cx)),
                Placement::Bottom,
            ),
            Assets if self.layout_id.template() == LayoutTemplate::Animation => {
                (&[], Some(FunctionEditor), Placement::Left)
            }
            Deformers | BoneTree | Assets => (
                &[Deformers, BoneTree, Assets],
                Some(PartsTree),
                Placement::Top,
            ),
            FunctionEditor => (
                &[],
                (self.layout_id.template() == LayoutTemplate::Animation).then_some(Assets),
                Placement::Right,
            ),
            Parameters | Constraints | AnimationPose => (
                &[Parameters, Constraints, AnimationPose],
                Some(Properties),
                Placement::Bottom,
            ),
            Keyforms => (&[], None, Placement::Bottom),
            _ => (
                &[Properties, Relations, BlendShapes, Glue, Pose, Resources],
                None,
                Placement::Right,
            ),
        };
        let panel_node = |kind| {
            let id = self.panels[&kind].handle.panel_id(cx);
            REGIONS
                .into_iter()
                .find_map(|region| area.layout(region)?.find_panel_node(id))
        };
        if let Some(node) = peers
            .iter()
            .filter(|&&peer| peer != kind)
            .find_map(|&peer| panel_node(peer))
        {
            return InsertTarget::Tabs {
                node,
                ix: None,
                activate: true,
            };
        }
        if let Some(node) = anchor.and_then(panel_node) {
            return InsertTarget::Split {
                node,
                placement,
                size: None,
            };
        }
        InsertTarget::Split {
            node: self.canvas_node(cx).expect("workspace contains a canvas"),
            placement: match kind {
                PartsTree | DrawOrder | Deformers | BoneTree => Placement::Left,
                Parameters | Constraints | AnimationPose => Placement::Right,
                _ => placement,
            },
            size: Some(px(240.)),
        }
    }

    #[cfg(any(test, feature = "benchmark", feature = "test-support"))]
    pub(crate) fn show_assets(
        &self,
        kind: zipzi_editor_core::AssetKind,
        w: &mut Window,
        cx: &mut App,
    ) {
        self.show(PanelKind::Assets, None, w, cx);
        self.assets
            .update(cx, |p, cx| p.choose_section(Some(kind), w, cx));
    }

    /// Add once at an explicit live target, or reveal an existing singleton.
    pub(crate) fn show(
        &self,
        kind: PanelKind,
        target: Option<InsertTarget>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if kind.is_viewport() || !kind.spec().available_in_layout(self.layout_id.template()) {
            return;
        }
        let panel = self.panels[&kind].handle.clone();
        let id = panel.panel_id(cx);
        let animation_bottom = kind == PanelKind::FunctionEditor
            || (kind == PanelKind::Assets
                && self.layout_id.template() == LayoutTemplate::Animation);
        if animation_bottom
            && target.is_none()
            && !self.contains(PanelKind::FunctionEditor, cx)
            && (self.layout_id.template() != LayoutTemplate::Animation
                || !self.contains(PanelKind::Assets, cx))
        {
            self.area.update(cx, |area, cx| {
                let new_dock = !area.has_dock(DockPlacement::Bottom);
                area.add_panel_view(panel, DockPlacement::Bottom, None, window, cx);
                if new_dock {
                    area.set_dock_size(
                        DockPlacement::Bottom,
                        timeline_height(window.viewport_size().height),
                        window,
                        cx,
                    );
                }
                if !area.is_dock_open(DockPlacement::Bottom) {
                    area.toggle_dock(DockPlacement::Bottom, window, cx);
                }
                area.select_panel(id, window, cx);
            });
            return;
        }
        let target = target.unwrap_or_else(|| self.default_target(kind, cx));
        let node = match target {
            InsertTarget::Tabs { node, .. } | InsertTarget::Split { node, .. } => node,
        };
        let area = self.area.read(cx);
        let Some(destination) = REGIONS.into_iter().find(|region| {
            area.layout(*region)
                .is_some_and(|tree| tree.find_node(node).is_some())
        }) else {
            return;
        };
        if matches!(target, InsertTarget::Tabs { .. }) {
            let tree = area.layout(destination).unwrap();
            let Some(PaneRef::Tabs { .. }) = tree.find_node(node).map(|node| node.kind()) else {
                return;
            };
        }
        self.area.update(cx, |area, cx| {
            area.set_zoomed_out(window, cx);
            if area.panel(id).is_none() {
                // Register the view in a side region before moving it to the
                // explicit target. The final tree is observed as one UI update.
                let staging = REGIONS
                    .into_iter()
                    .skip(1)
                    .find(|region| !area.has_dock(*region))
                    .unwrap_or(DockPlacement::Bottom);
                fn first_active(node: &PaneNode) -> Option<PanelId> {
                    match node.kind() {
                        PaneRef::Tabs { panels, active_ix } => panels.get(active_ix).copied(),
                        PaneRef::Split { children, .. } => children.iter().find_map(first_active),
                    }
                }
                let previous_active = area
                    .layout(staging)
                    .and_then(|tree| first_active(tree.root()));
                area.add_panel_view(panel, staging, None, window, cx);
                area.move_panel(id, target, window, cx);
                if let Some(previous) = previous_active {
                    area.select_panel(previous, window, cx);
                }
                prune_empty_docks(area, window, cx);
            }
            if let Some(region) = panel_region(area, id) {
                if region != DockPlacement::Center && !area.is_dock_open(region) {
                    area.toggle_dock(region, window, cx);
                }
            }
            area.select_panel(id, window, cx);
        });
    }
}

fn panel_region(area: &DockArea, id: PanelId) -> Option<DockPlacement> {
    REGIONS.into_iter().find(|region| {
        area.layout(*region)
            .is_some_and(|tree| tree.find_panel_node(id).is_some())
    })
}

fn prune_empty_docks(area: &mut DockArea, window: &mut Window, cx: &mut Context<DockArea>) {
    for placement in REGIONS.into_iter().skip(1) {
        if area
            .layout(placement)
            .is_some_and(|tree| tree.panels().next().is_none())
        {
            area.remove_dock(placement, window, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{LayoutConfig, validate_layout};
    use gpui_kit::component::dock::{DockAreaState, PanelInfo, PanelState};
    use zipzi_editor_core::{ConfigStore, LayoutTemplate};

    #[test]
    fn workspace_layouts_require_their_concrete_viewport_and_version() {
        let mut state = DockAreaState {
            version: Some(super::layout::layout_version(LayoutTemplate::Modeling)),
            center: PanelState::new("ModelingViewport"),
            ..Default::default()
        };
        assert!(validate_layout(&state, LayoutTemplate::Modeling).is_ok());
        assert!(validate_layout(&state, LayoutTemplate::Animation).is_err());
        state.version = Some(super::layout::layout_version(LayoutTemplate::Animation));
        state.center = PanelState::new("AnimationViewport");
        // A deliberately closed Timeline is still a valid new Animation layout.
        assert!(validate_layout(&state, LayoutTemplate::Animation).is_ok());
        assert!(validate_layout(&state, LayoutTemplate::Modeling).is_err());
    }
    fn layout() -> DockAreaState {
        DockAreaState {
            version: Some(super::layout::layout_version(LayoutTemplate::Modeling)),
            center: PanelState {
                panel_name: "StackPanel".into(),
                children: vec![
                    PanelState::new("PartsTree"),
                    PanelState::new("ModelingViewport"),
                    PanelState::new("Properties"),
                ],
                info: PanelInfo::stack(vec![], gpui_kit::Axis::Horizontal),
            },
            ..Default::default()
        }
    }
    #[test]
    fn layouts_roundtrip_and_accept_canvas_groups_but_reject_invalid_panels() -> anyhow::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        let default = layout();
        validate_layout(&default, LayoutTemplate::Modeling)?;
        let mut edited = default.clone();
        edited.center.children.remove(0);
        validate_layout(&edited, LayoutTemplate::Modeling)?;
        store.write(
            "layout-function-modeling.json",
            &LayoutConfig {
                id: zipzi_editor_core::LayoutId::BuiltIn(LayoutTemplate::Modeling),
                layout: edited.clone(),
                timeline_item_width: None,
            },
        )?;
        assert_eq!(
            store
                .read::<LayoutConfig>("layout-function-modeling.json")?
                .unwrap()
                .layout,
            edited
        );
        store.write(
            "layout-function-modeling.json",
            &LayoutConfig {
                id: zipzi_editor_core::LayoutId::BuiltIn(LayoutTemplate::Modeling),
                layout: default.clone(),
                timeline_item_width: None,
            },
        )?;
        assert_eq!(
            store
                .read::<LayoutConfig>("layout-function-modeling.json")?
                .unwrap()
                .layout,
            default
        );
        let mut invalid = default.clone();
        invalid.center.info = PanelInfo::tabs(0);
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_ok());
        invalid = default.clone();
        invalid.version = Some(1);
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
        invalid = default.clone();
        invalid.center.children.push(PanelState::new("Layers"));
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
        invalid = default.clone();
        invalid.center.children.push(PanelState::new("unknown"));
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
        invalid = default.clone();
        invalid
            .center
            .children
            .push(PanelState::new("ModelingViewport"));
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
        std::fs::write(dir.path().join("layout-function-modeling.json"), "{")?;
        assert!(
            store
                .read::<LayoutConfig>("layout-function-modeling.json")
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn invalid_dock_regions_and_nested_tab_groups_are_rejected() {
        use gpui_kit::component::dock::{DockPlacement, DockState};
        let mut invalid = layout();
        invalid.right_dock = Some(DockState::new(
            PanelState::new("Resources"),
            DockPlacement::Center,
            gpui_kit::px(240.),
            true,
        ));
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
        invalid = layout();
        invalid.center.children[0] = PanelState {
            panel_name: "TabPanel".into(),
            children: vec![PanelState::new("PartsTree")],
            info: PanelInfo::tabs(1),
        };
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
        invalid.center.children[0].info = PanelInfo::tabs(0);
        invalid.center.children[0].children[0].info = PanelInfo::tabs(0);
        assert!(validate_layout(&invalid, LayoutTemplate::Modeling).is_err());
    }

    #[test]
    fn layout_writer_does_not_revive_deleted_copies_or_drop_their_siblings() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        let (writer, errors) = super::LayoutWriter::new(store.clone());
        let removed = zipzi_editor_core::LayoutId::named(LayoutTemplate::Modeling);
        let kept = zipzi_editor_core::LayoutId::named(LayoutTemplate::Modeling);
        let mut copy = LayoutConfig {
            id: removed,
            layout: layout(),
            timeline_item_width: None,
        };
        store.write(&super::layout::config_file(removed), &copy)?;
        writer.save(copy.clone())?;
        copy.id = kept;
        writer.save(copy.clone())?;
        copy.timeline_item_width = Some(325.);
        writer.save(copy)?;
        writer.remove(removed)?;
        drop(writer);
        assert!(errors.try_recv().is_err());
        assert!(
            store
                .read::<LayoutConfig>(&super::layout::config_file(removed))?
                .is_none()
        );
        let persisted = store
            .read::<LayoutConfig>(&super::layout::config_file(kept))?
            .unwrap();
        assert_eq!(persisted.id, kept);
        assert_eq!(persisted.timeline_item_width, Some(325.));
        Ok(())
    }

    #[test]
    fn layout_writer_flushes_latest_state_on_shutdown_and_reports_io_errors() -> anyhow::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        let (writer, errors) = super::LayoutWriter::new(store.clone());
        let modeling = LayoutConfig {
            id: zipzi_editor_core::LayoutId::BuiltIn(LayoutTemplate::Modeling),
            layout: layout(),
            timeline_item_width: None,
        };
        writer.save(modeling.clone())?;
        let mut latest = modeling.clone();
        latest.layout.center.children.remove(0);
        writer.save(latest.clone())?;
        let mut animation = LayoutConfig {
            id: zipzi_editor_core::LayoutId::BuiltIn(LayoutTemplate::Animation),
            layout: DockAreaState {
                version: Some(super::layout_version(LayoutTemplate::Animation)),
                center: PanelState::new("AnimationViewport"),
                ..Default::default()
            },
            timeline_item_width: Some(275.),
        };
        writer.save(animation.clone())?;
        animation.timeline_item_width = Some(325.);
        writer.save(animation.clone())?;
        writer.save(latest.clone())?;
        drop(writer);
        assert_eq!(
            store
                .read::<LayoutConfig>("layout-function-modeling.json")?
                .unwrap()
                .layout,
            latest.layout
        );
        assert!(errors.try_recv().is_err());
        let persisted = store
            .read::<LayoutConfig>("layout-function-animation.json")?
            .unwrap();
        assert_eq!(persisted.layout, animation.layout);
        assert_eq!(persisted.timeline_item_width, animation.timeline_item_width);
        assert!(validate_layout(&latest.layout, LayoutTemplate::Animation).is_err());

        let blocked = dir.path().join("not-a-directory");
        std::fs::write(&blocked, "blocked")?;
        let (writer, errors) = super::LayoutWriter::new(ConfigStore::new(blocked));
        writer.save(modeling)?;
        drop(writer);
        assert!(errors.try_recv().is_ok());
        Ok(())
    }
}
