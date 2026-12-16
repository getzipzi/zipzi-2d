//! Default layouts, restoration, switching and structural validation.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub struct LayoutConfig {
    pub workspace: WorkspaceKind,
    pub layout: DockAreaState,
    /// User-adjusted Timeline item width in unscaled logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_item_width: Option<f32>,
}

impl LayoutConfig {
    fn from_preset(preset: LayoutPreset, workspace: WorkspaceKind, viewport: Size<Pixels>) -> Self {
        Self {
            workspace,
            layout: default_layout(preset, workspace, viewport),
            timeline_item_width: None,
        }
    }
}

pub(super) fn layout_file(workspace: WorkspaceKind) -> &'static str {
    match workspace {
        WorkspaceKind::Modeling => "layout-modeling.json",
        WorkspaceKind::Animation => "layout-animation.json",
    }
}

pub(super) fn config_file(workspace: WorkspaceKind, unified: bool) -> &'static str {
    if !unified {
        return layout_file(workspace);
    }
    match workspace {
        WorkspaceKind::Modeling => "layout-function-modeling.json",
        WorkspaceKind::Animation => "layout-function-animation.json",
    }
}

// Keep the dock's stable factory IDs so hidden tabs, split sizes and active
// indices survive migration. The legacy files are never opened for writing.
fn read_config(
    store: &zipzi_editor_core::ConfigStore,
    workspace: WorkspaceKind,
    unified: bool,
) -> anyhow::Result<Option<LayoutConfig>> {
    let file = config_file(workspace, unified);
    let saved = store.read::<LayoutConfig>(file)?;
    let migrate = unified && saved.is_none();
    let saved = if migrate {
        store.read::<LayoutConfig>(layout_file(workspace))?
    } else {
        saved
    };
    if let Some(config) = &saved {
        anyhow::ensure!(
            config.workspace == workspace,
            "Layout workspace does not match"
        );
        validate_config(&config.layout, workspace, unified && !migrate)?;
        if migrate {
            store.write(file, config)?;
            let copy = store
                .read::<LayoutConfig>(file)?
                .ok_or_else(|| anyhow::anyhow!("Missing migrated layout"))?;
            anyhow::ensure!(
                copy.workspace == workspace,
                "Layout workspace does not match"
            );
            validate_config(&copy.layout, workspace, true)?;
        }
    }
    Ok(saved)
}

pub(super) fn layout_version(workspace: WorkspaceKind) -> usize {
    match workspace {
        WorkspaceKind::Modeling => 5,
        // Compatible with previously saved Animation dock trees.
        WorkspaceKind::Animation => 11,
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LayoutPreset {
    #[default]
    Live2d,
    Spine,
}

impl LayoutPreset {
    pub(crate) fn timeline_item_width(self, compact: bool) -> f32 {
        match self {
            Self::Live2d | Self::Spine => {
                if compact {
                    160.
                } else {
                    248.
                }
            }
        }
    }

    fn hierarchy_panel(self) -> PanelKind {
        match self {
            Self::Live2d => PanelKind::Deformers,
            Self::Spine => PanelKind::BoneTree,
        }
    }

    pub(super) fn animation_hierarchy(self) -> [PanelKind; 3] {
        [
            self.hierarchy_panel(),
            PanelKind::PartsTree,
            PanelKind::DrawOrder,
        ]
    }
}

pub(super) fn timeline_height(viewport_height: Pixels) -> Pixels {
    content_height(viewport_height) * 0.35
}

fn content_height(height: Pixels) -> Pixels {
    // Document tabs (34), workspace toolbar (40), status (24).
    (height - px(98.)).max(px(0.))
}

fn default_layout(
    preset: LayoutPreset,
    workspace: WorkspaceKind,
    viewport: Size<Pixels>,
) -> DockAreaState {
    use PanelKind::*;
    use WorkspaceKind::*;

    // The first tab in each group is active.
    let animation = workspace == Animation;
    let spine = preset == LayoutPreset::Spine;
    let live2d_animation = animation && !spine;
    let properties: &[_] = if animation {
        &[Properties]
    } else {
        &[Properties, Relations]
    };
    let controls: &[_] = match (preset, workspace) {
        (LayoutPreset::Live2d, Modeling) => &[Parameters],
        (_, Animation) => &[],
        (LayoutPreset::Spine, Modeling) => &[Constraints],
    };
    let resources: &[_] = if spine {
        &[AnimationMotions]
    } else {
        &[AnimationMotions, AnimationExpressions, AnimationPhysics]
    };
    let height = content_height(viewport.height);
    let timeline = timeline_height(viewport.height);
    let height = if animation { height - timeline } else { height };
    let left = viewport.width * 0.22;
    let resource_width = viewport.width * 0.16;
    // Keep room for the inspector's table actions on laptop-sized windows.
    let right = if live2d_animation {
        (viewport.width * 0.23)
            .max(px(304.))
            .min(viewport.width * 0.28)
    } else {
        (viewport.width * 0.25)
            .max(px(320.))
            .min(viewport.width * 0.31)
    };

    fn tabs(kinds: &[PanelKind]) -> PanelState {
        PanelState {
            panel_name: "TabPanel".into(),
            children: kinds
                .iter()
                .map(|kind| PanelState::new(kind.name()))
                .collect(),
            info: PanelInfo::tabs(0),
        }
    }

    fn split(axis: Axis, sizes: Vec<Pixels>, children: Vec<PanelState>) -> PanelState {
        PanelState {
            panel_name: "StackPanel".into(),
            children,
            info: PanelInfo::stack(sizes, axis),
        }
    }

    let column = |top: &[PanelKind], bottom: &[PanelKind]| {
        if bottom.is_empty() {
            tabs(top)
        } else {
            let top_height = height * 0.512;
            split(
                Axis::Vertical,
                vec![top_height, height - top_height],
                vec![tabs(top), tabs(bottom)],
            )
        }
    };

    let hierarchy = match (preset, workspace) {
        (LayoutPreset::Live2d, Animation) => column(&preset.animation_hierarchy(), &[Parameters]),
        (LayoutPreset::Spine, Animation) => tabs(&preset.animation_hierarchy()),
        (_, Modeling) => column(&[preset.hierarchy_panel()], &[PartsTree, DrawOrder]),
    };

    DockAreaState {
        version: Some(layout_version(workspace)),
        center: split(
            Axis::Horizontal,
            vec![left, viewport.width - left - right, right],
            vec![
                hierarchy,
                tabs(&[PanelKind::primary_viewport(workspace)]),
                column(properties, controls),
            ],
        ),
        bottom_dock: animation.then(|| {
            DockState::new(
                split(
                    Axis::Horizontal,
                    vec![resource_width, viewport.width - resource_width],
                    vec![tabs(resources), tabs(&[AnimationTimeline])],
                ),
                DockPlacement::Bottom,
                timeline,
                true,
            )
        }),
        ..Default::default()
    }
}

impl DockWorkspace {
    pub(super) fn layout_config(&self, layout: DockAreaState, cx: &App) -> LayoutConfig {
        LayoutConfig {
            workspace: self.workspace,
            layout,
            timeline_item_width: if self.unified || self.workspace == WorkspaceKind::Animation {
                self.timeline.read(cx).saved_item_column_width()
            } else {
                None
            },
        }
    }

    pub(super) fn reset(&mut self, preset: LayoutPreset, window: &mut Window, cx: &mut App) {
        let layout = LayoutConfig::from_preset(preset, self.workspace, window.viewport_size());
        self.load(layout, window, cx).expect("valid preset layout");
    }

    pub(super) fn apply_preset(
        &mut self,
        preset: LayoutPreset,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        self.preset = preset;
        self.pending_layout_measurement = true;
        self.layout_epoch += 1;
        self.reset(preset, window, cx);
        for workspace in WorkspaceKind::ALL {
            let layout = if workspace == self.workspace {
                self.layout_config(self.last_valid.clone(), cx)
            } else {
                LayoutConfig::from_preset(preset, workspace, window.viewport_size())
            };
            self.layouts.insert(workspace, layout.clone());
            self.writer.save(layout)?;
        }
        Ok(())
    }

    fn load(
        &mut self,
        config: LayoutConfig,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        self.area
            .update(cx, |area, cx| area.load(config.layout, window, cx))?;
        self.last_valid = self.area.read(cx).dump(cx);
        if self.unified || self.workspace == WorkspaceKind::Animation {
            self.timeline.update(cx, |timeline, cx| {
                timeline.restore_item_column_layout(self.preset, config.timeline_item_width, cx);
            });
        }
        Ok(())
    }

    pub(super) fn restore(&mut self, window: &mut Window, cx: &mut App) -> anyhow::Result<()> {
        if self.workspace == WorkspaceKind::Modeling {
            self.active_viewport()
                .update(cx, |surface, cx| surface.prepare_brush_bar(window, cx));
        }
        let saved = if let Some(layout) = self.layouts.get(&self.workspace) {
            Some(layout.clone())
        } else {
            read_config(
                &cx.global::<settings::Settings>().store,
                self.workspace,
                self.unified,
            )?
        };
        let Some(saved) = saved else {
            self.reset(self.preset, window, cx);
            return Ok(());
        };
        anyhow::ensure!(
            saved.workspace == self.workspace,
            "Layout workspace does not match"
        );
        validate_config(&saved.layout, self.workspace, self.unified)?;
        self.load(saved, window, cx)
    }

    pub(super) fn switch(
        &mut self,
        workspace: WorkspaceKind,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        if self.workspace == workspace {
            return Ok(());
        }
        let previous = self.area.update(cx, |area, cx| {
            prune_empty_docks(area, window, cx);
            area.dump(cx)
        });
        let previous = if validate_config(&previous, self.workspace, self.unified).is_ok() {
            previous
        } else {
            self.last_valid.clone()
        };
        let previous = self.layout_config(previous, cx);
        self.layouts.insert(self.workspace, previous.clone());
        // Preserve accepted structure even if switching again before the
        // measurement callback. DockArea::dump supplies valid fallback sizes.
        let saved = self.writer.save(previous);
        self.workspace = workspace;
        self.layout_epoch += 1;
        self.pending_layout_measurement = true;
        let result = self.restore(window, cx);
        if result.is_err() {
            self.reset(self.preset, window, cx);
        }
        result.and(saved)
    }
}

#[cfg(test)]
pub fn validate_layout(state: &DockAreaState, workspace: WorkspaceKind) -> anyhow::Result<()> {
    validate_config(state, workspace, false)
}

pub(super) fn validate_config(
    state: &DockAreaState,
    workspace: WorkspaceKind,
    unified: bool,
) -> anyhow::Result<()> {
    use anyhow::ensure;
    fn walk(
        node: &PanelState,
        seen: &mut std::collections::HashSet<String>,
        depth: usize,
        workspace: WorkspaceKind,
        unified: bool,
    ) -> anyhow::Result<usize> {
        ensure!(
            depth < 16 && node.children.len() < 32,
            "Layout nesting is invalid"
        );
        match &node.info {
            PanelInfo::Panel(_) => {
                ensure!(
                    node.children.is_empty(),
                    "Leaf panel cannot contain children"
                );
                let kind = PanelKind::from_name(&node.panel_name)
                    .ok_or_else(|| anyhow::anyhow!("Unknown panel"))?;
                ensure!(
                    kind.spec().available_in_layout(workspace, unified),
                    "Panel is unavailable in this workspace"
                );
                ensure!(seen.insert(node.panel_name.clone()), "Duplicate panel");
                Ok(usize::from(kind == PanelKind::primary_viewport(workspace)))
            }
            PanelInfo::Tabs { active_index } => {
                ensure!(
                    (*active_index < node.children.len()
                        || (node.children.is_empty() && *active_index == 0))
                        && node
                            .children
                            .iter()
                            .all(|child| matches!(child.info, PanelInfo::Panel(_))),
                    "Invalid tab group"
                );
                let mut canvas = 0;
                for child in &node.children {
                    canvas += walk(child, seen, depth + 1, workspace, unified)?;
                }
                Ok(canvas)
            }
            PanelInfo::Stack { sizes, axis } => {
                ensure!(
                    *axis <= 1
                        && sizes
                            .iter()
                            .all(|s| s.as_f32().is_finite() && s.as_f32() >= 0.),
                    "Invalid split size"
                );
                let mut canvas = 0;
                for child in &node.children {
                    canvas += walk(child, seen, depth + 1, workspace, unified)?;
                }
                Ok(canvas)
            }
        }
    }
    ensure!(
        state.version == Some(layout_version(workspace)),
        "Unsupported layout version"
    );
    let mut seen = std::collections::HashSet::new();
    let mut canvases = walk(&state.center, &mut seen, 0, workspace, unified)?;
    for (placement, dock) in [
        (DockPlacement::Left, &state.left_dock),
        (DockPlacement::Right, &state.right_dock),
        (DockPlacement::Bottom, &state.bottom_dock),
    ] {
        let Some(dock) = dock else {
            continue;
        };
        ensure!(
            dock.placement() == placement,
            "Dock placement does not match its region"
        );
        ensure!(
            dock.size().as_f32().is_finite() && dock.size().as_f32() >= 0.,
            "Invalid dock size"
        );
        canvases += walk(dock.panel(), &mut seen, 0, workspace, unified)?;
    }
    // Product workspaces declare one required viewport kind. Simultaneous
    // instances are exercised by the test scene without expanding product layouts.
    ensure!(canvases == 1, "Exactly one primary viewport is required");
    Ok(())
}

#[cfg(test)]
mod function_editor_tests {
    use super::{LayoutConfig, LayoutPreset, WorkspaceKind, config_file, layout_file, read_config};
    use gpui_kit::px;

    #[test]
    fn function_editor_migrates_layouts_independently_and_keeps_originals() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = zipzi_editor_core::ConfigStore::new(dir.path());
        let size = gpui_kit::size(px(1440.), px(900.));
        for (workspace, preset) in [
            (WorkspaceKind::Animation, LayoutPreset::Spine),
            (WorkspaceKind::Modeling, LayoutPreset::Live2d),
        ] {
            let mut old = LayoutConfig::from_preset(preset, workspace, size);
            old.timeline_item_width = Some(217.);
            old.layout.center.children.swap(0, 1);
            store.write(layout_file(workspace), &old)?;
            let before = std::fs::read(dir.path().join(layout_file(workspace)))?;
            let mut migrated = read_config(&store, workspace, true)?.unwrap();
            assert_eq!(
                serde_json::to_value(&old)?,
                serde_json::to_value(&migrated)?
            );
            migrated.timeline_item_width = Some(191.);
            let (writer, _) = super::super::LayoutWriter::new(store.clone(), true);
            writer.save(migrated)?;
            drop(writer);
            assert_eq!(
                std::fs::read(dir.path().join(layout_file(workspace)))?,
                before
            );
            assert_eq!(
                read_config(&store, workspace, true)?
                    .unwrap()
                    .timeline_item_width,
                Some(191.)
            );
            assert_eq!(
                read_config(&store, workspace, false)?
                    .unwrap()
                    .timeline_item_width,
                Some(217.)
            );
        }
        std::fs::write(
            dir.path().join(config_file(WorkspaceKind::Modeling, true)),
            "{",
        )?;
        assert!(read_config(&store, WorkspaceKind::Modeling, true).is_err());
        assert_eq!(
            read_config(&store, WorkspaceKind::Animation, true)?
                .unwrap()
                .timeline_item_width,
            Some(191.)
        );
        Ok(())
    }
}
