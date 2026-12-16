//! Default layouts, restoration, switching and structural validation.
use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub struct LayoutConfig {
    #[serde(rename = "workspace")]
    pub id: LayoutId,
    #[serde(deserialize_with = "read_dock")]
    pub layout: DockAreaState,
    /// User-adjusted Timeline item width in unscaled logical pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeline_item_width: Option<f32>,
}

// Normalize old factory names before validation and dock restoration.
fn read_dock<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<DockAreaState, D::Error> {
    fn migrate(node: &mut PanelState) {
        if node.panel_name == "AnimationTimeline" {
            node.panel_name = "FunctionEditor".into();
        }
        node.children.iter_mut().for_each(migrate);
    }
    let mut layout = DockAreaState::deserialize(reader)?;
    migrate(&mut layout.center);
    for dock in [
        &mut layout.left_dock,
        &mut layout.right_dock,
        &mut layout.bottom_dock,
    ]
    .into_iter()
    .flatten()
    {
        let mut panel = dock.panel().clone();
        migrate(&mut panel);
        *dock = DockState::new(panel, dock.placement(), dock.size(), dock.open());
    }
    Ok(layout)
}

impl LayoutConfig {
    fn from_preset(preset: LayoutPreset, id: LayoutId, viewport: Size<Pixels>) -> Self {
        Self {
            id,
            layout: default_layout(preset, id.template(), viewport),
            timeline_item_width: None,
        }
    }
}

pub(super) fn legacy_file(workspace: LayoutTemplate) -> &'static str {
    match workspace {
        LayoutTemplate::Modeling => "layout-modeling.json",
        LayoutTemplate::Animation => "layout-animation.json",
    }
}

pub(super) fn config_file(id: LayoutId) -> String {
    match id {
        LayoutId::BuiltIn(LayoutTemplate::Modeling) => "layout-function-modeling.json".into(),
        LayoutId::BuiltIn(LayoutTemplate::Animation) => "layout-function-animation.json".into(),
        LayoutId::Named { id, .. } => format!("layout-{id}.json"),
    }
}

// The legacy files are never opened for writing.
fn read_config(
    store: &zipzi_editor_core::ConfigStore,
    id: LayoutId,
) -> anyhow::Result<Option<LayoutConfig>> {
    let file = config_file(id);
    let validate = |config: &LayoutConfig| {
        anyhow::ensure!(config.id == id, "Layout identity does not match");
        validate_config(&config.layout, id.template())
    };
    if let Some(saved) = store.read::<LayoutConfig>(&file)? {
        validate(&saved)?;
        return Ok(Some(saved));
    }
    let LayoutId::BuiltIn(template) = id else {
        anyhow::bail!("Missing saved layout");
    };
    let Some(original) = store.read::<LayoutConfig>(legacy_file(template))? else {
        return Ok(None);
    };
    validate(&original)?;
    store.write(&file, &original)?;
    let copy = store
        .read::<LayoutConfig>(&file)?
        .ok_or_else(|| anyhow::anyhow!("Missing migrated layout"))?;
    validate(&copy)?;
    Ok(Some(copy))
}

pub(super) fn layout_version(workspace: LayoutTemplate) -> usize {
    match workspace {
        LayoutTemplate::Modeling => 5,
        // Compatible with previously saved Animation dock trees.
        LayoutTemplate::Animation => 11,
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

    pub(super) const ANIMATION_HIERARCHY: [PanelKind; 5] = [
        PanelKind::BoneTree,
        PanelKind::Deformers,
        PanelKind::PartsTree,
        PanelKind::DrawOrder,
        PanelKind::Assets,
    ];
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
    workspace: LayoutTemplate,
    viewport: Size<Pixels>,
) -> DockAreaState {
    use LayoutTemplate::*;
    use PanelKind::*;

    // The first tab in each group is active.
    let animation = workspace == Animation;
    let spine = preset == LayoutPreset::Spine;
    let live2d_animation = animation && !spine;
    let controls: &[_] = match (preset, workspace) {
        (LayoutPreset::Live2d, Modeling) => &[Parameters],
        (LayoutPreset::Spine, Modeling) => &[Constraints],
        (LayoutPreset::Live2d, Animation) => &[Parameters, Constraints],
        (LayoutPreset::Spine, Animation) => &[Constraints, Parameters],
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

    let hierarchy = match workspace {
        Animation => tabs(&LayoutPreset::ANIMATION_HIERARCHY),
        Modeling => column(&[preset.hierarchy_panel(), Assets], &[PartsTree, DrawOrder]),
    };

    DockAreaState {
        version: Some(layout_version(workspace)),
        center: split(
            Axis::Horizontal,
            vec![left, viewport.width - left - right, right],
            vec![
                hierarchy,
                tabs(&[PanelKind::primary_viewport(workspace)]),
                column(&[Properties, Relations], controls),
            ],
        ),
        bottom_dock: animation.then(|| {
            DockState::new(
                split(
                    Axis::Horizontal,
                    vec![resource_width, viewport.width - resource_width],
                    vec![tabs(resources), tabs(&[FunctionEditor])],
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
            id: self.layout_id,
            layout,
            timeline_item_width: self.timeline.read(cx).saved_item_column_width(),
        }
    }

    pub(super) fn reset(&mut self, preset: LayoutPreset, window: &mut Window, cx: &mut App) {
        let layout = LayoutConfig::from_preset(preset, self.layout_id, window.viewport_size());
        self.load(layout, window, cx).expect("valid preset layout");
    }

    pub(super) fn apply_preset(
        &mut self,
        preset: LayoutPreset,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            matches!(self.layout_id, LayoutId::BuiltIn(_)),
            "Cannot replace a saved layout"
        );
        self.preset = preset;
        self.pending_layout_measurement = true;
        self.layout_epoch += 1;
        self.reset(preset, window, cx);
        for template in LayoutTemplate::ALL {
            let id = LayoutId::BuiltIn(template);
            let layout = if id == self.layout_id {
                self.layout_config(self.last_valid.clone(), cx)
            } else {
                LayoutConfig::from_preset(preset, id, window.viewport_size())
            };
            self.layouts.insert(id, layout.clone());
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
        self.timeline.update(cx, |timeline, cx| {
            timeline.restore_item_column_layout(self.preset, config.timeline_item_width, cx);
        });
        Ok(())
    }

    pub(super) fn restore(&mut self, window: &mut Window, cx: &mut App) -> anyhow::Result<()> {
        let saved = if let Some(layout) = self.layouts.get(&self.layout_id) {
            Some(layout.clone())
        } else {
            read_config(&cx.global::<settings::Settings>().store, self.layout_id)?
        };
        let Some(saved) = saved else {
            self.reset(self.preset, window, cx);
            return Ok(());
        };
        anyhow::ensure!(
            saved.id == self.layout_id,
            "Layout workspace does not match"
        );
        validate_config(&saved.layout, self.layout_id.template())?;
        self.load(saved, window, cx)
    }

    pub(super) fn switch(
        &mut self,
        id: LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> anyhow::Result<()> {
        if self.layout_id == id {
            return Ok(());
        }
        let previous = self.area.update(cx, |area, cx| {
            prune_empty_docks(area, window, cx);
            area.dump(cx)
        });
        let previous = if validate_config(&previous, self.layout_id.template()).is_ok() {
            previous
        } else {
            self.last_valid.clone()
        };
        let previous = self.layout_config(previous, cx);
        self.layouts.insert(self.layout_id, previous.clone());
        // Preserve accepted structure even if switching again before the
        // measurement callback. DockArea::dump supplies valid fallback sizes.
        let saved = self.writer.save(previous);
        self.layout_id = id;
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
pub fn validate_layout(state: &DockAreaState, workspace: LayoutTemplate) -> anyhow::Result<()> {
    validate_config(state, workspace)
}

pub(super) fn validate_config(
    state: &DockAreaState,
    workspace: LayoutTemplate,
) -> anyhow::Result<()> {
    use anyhow::ensure;
    fn walk(
        node: &PanelState,
        seen: &mut std::collections::HashSet<String>,
        depth: usize,
        workspace: LayoutTemplate,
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
                    kind.spec().available_in_layout(workspace),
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
                    canvas += walk(child, seen, depth + 1, workspace)?;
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
                    canvas += walk(child, seen, depth + 1, workspace)?;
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
    let mut canvases = walk(&state.center, &mut seen, 0, workspace)?;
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
        canvases += walk(dock.panel(), &mut seen, 0, workspace)?;
    }
    // Product workspaces declare one required viewport kind. Simultaneous
    // instances are exercised by the test scene without expanding product layouts.
    ensure!(canvases == 1, "Exactly one primary viewport is required");
    Ok(())
}

#[cfg(test)]
mod function_editor_tests {
    use super::{
        LayoutConfig, LayoutId, LayoutPreset, LayoutTemplate, config_file, legacy_file, read_config,
    };
    use gpui_kit::px;

    #[test]
    fn legacy_panel_name_restores_the_same_layout() -> anyhow::Result<()> {
        let id = LayoutId::BuiltIn(LayoutTemplate::Animation);
        let config =
            LayoutConfig::from_preset(LayoutPreset::Spine, id, gpui_kit::size(px(1440.), px(900.)));
        let current = serde_json::to_string(&config)?;
        let old = current.replace("FunctionEditor", "AnimationTimeline");
        assert_ne!(old, current);
        let restored: LayoutConfig = serde_json::from_str(&old)?;
        assert_eq!(restored.layout, config.layout);
        Ok(())
    }

    #[test]
    fn function_editor_migrates_layouts_independently_and_keeps_originals() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = zipzi_editor_core::ConfigStore::new(dir.path());
        let size = gpui_kit::size(px(1440.), px(900.));
        for (workspace, preset) in [
            (LayoutTemplate::Animation, LayoutPreset::Spine),
            (LayoutTemplate::Modeling, LayoutPreset::Live2d),
        ] {
            let id = LayoutId::BuiltIn(workspace);
            let mut old = LayoutConfig::from_preset(preset, id, size);
            old.timeline_item_width = Some(217.);
            old.layout.center.children.swap(0, 1);
            store.write(legacy_file(workspace), &old)?;
            let before = std::fs::read(dir.path().join(legacy_file(workspace)))?;
            let mut migrated = read_config(&store, id)?.unwrap();
            assert_eq!(
                serde_json::to_value(&old)?,
                serde_json::to_value(&migrated)?
            );
            migrated.timeline_item_width = Some(191.);
            let (writer, _) = super::super::LayoutWriter::new(store.clone());
            writer.save(migrated)?;
            drop(writer);
            assert_eq!(
                std::fs::read(dir.path().join(legacy_file(workspace)))?,
                before
            );
            assert_eq!(
                read_config(&store, id)?.unwrap().timeline_item_width,
                Some(191.)
            );
            assert_eq!(
                store
                    .read::<LayoutConfig>(legacy_file(workspace))?
                    .unwrap()
                    .timeline_item_width,
                Some(217.)
            );
        }
        std::fs::write(
            dir.path()
                .join(config_file(LayoutId::BuiltIn(LayoutTemplate::Modeling))),
            "{",
        )?;
        assert!(read_config(&store, LayoutId::BuiltIn(LayoutTemplate::Modeling)).is_err());
        assert_eq!(
            read_config(&store, LayoutId::BuiltIn(LayoutTemplate::Animation))?
                .unwrap()
                .timeline_item_width,
            Some(191.)
        );
        Ok(())
    }
}
