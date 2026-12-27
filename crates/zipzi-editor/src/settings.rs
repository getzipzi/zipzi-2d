use crate::docking::LayoutPreset;
use gpui_kit::{App, Global, KeybindingKeystroke, Keystroke, PlatformKeyboardMapper};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use zipzi_editor_core::{ConfigStore, EffectiveBinding, LayoutId, RecentFiles, ShortcutOverrides};

#[derive(Clone, Default, Deserialize, Serialize)]
struct LanguagePreference {
    language: Option<String>,
}
const LAYOUT_LIBRARY: &str = "layouts.json";

#[derive(Clone, Default, Deserialize, Serialize)]
pub(crate) struct LayoutLibrary {
    pub active: LayoutId,
    pub named: Vec<(LayoutId, String)>,
}

impl LayoutLibrary {
    pub fn contains(&self, id: LayoutId) -> bool {
        matches!(id, LayoutId::BuiltIn(_)) || self.named.iter().any(|(key, _)| *key == id)
    }

    fn validate(&self) -> anyhow::Result<()> {
        let mut ids = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for (layout, name) in &self.named {
            let LayoutId::Named { id, .. } = layout else {
                anyhow::bail!("Invalid layout ID")
            };
            anyhow::ensure!(
                ids.insert(id) && !name.trim().is_empty() && names.insert(name.to_lowercase()),
                "Invalid or duplicate saved layout"
            );
        }
        anyhow::ensure!(self.contains(self.active), "Unknown active layout");
        Ok(())
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub enum UiScale {
    #[default]
    #[serde(rename = "100")]
    Standard,
    #[serde(rename = "110")]
    Large,
    #[serde(rename = "125")]
    Largest,
}
impl UiScale {
    pub const ALL: [Self; 3] = [Self::Standard, Self::Large, Self::Largest];
    pub fn factor(self) -> f32 {
        match self {
            Self::Standard => 1.,
            Self::Large => 1.1,
            Self::Largest => 1.25,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "100%",
            Self::Large => "110%",
            Self::Largest => "125%",
        }
    }
}
#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default)]
struct AppearancePreference {
    ui_scale: UiScale,
    color_theme: crate::theme::ColorTheme,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    object_colors: BTreeMap<crate::theme::ObjectColorKind, [u8; 3]>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct MeshPreferences {
    pub show_all_fills: bool,
}

#[derive(Clone)]
pub struct Settings {
    pub store: ConfigStore,
    pub bindings: Vec<EffectiveBinding>,
    pub shortcut_preset: zipzi_editor_core::ShortcutPreset,
    pub recent_files: RecentFiles,
    pub language: Option<String>,
    pub(crate) layouts: LayoutLibrary,
    pub(crate) layout_preset: Option<LayoutPreset>,
    pub ui_scale: UiScale,
    pub color_theme: crate::theme::ColorTheme,
    pub object_colors: BTreeMap<crate::theme::ObjectColorKind, [u8; 3]>,
    pub spine_version_label: Option<String>,
    pub bake_spine: bool,
    pub mesh: MeshPreferences,
    pub import: zipzi_editor_core::ImportSettings,
    pub notices: Vec<String>,
}
impl Global for Settings {}
impl Settings {
    pub fn load(cx: &App) -> Self {
        Self::from_store(
            ConfigStore::from_platform().expect("persistent Editor configuration directory"),
            cx.keyboard_mapper().as_ref(),
        )
    }

    pub fn from_store(store: ConfigStore, mapper: &dyn PlatformKeyboardMapper) -> Self {
        let policy = keyboard_policy();
        let normalize = |key: &str| normalize_key(key, mapper);
        let mut notices = Vec::new();
        let mut requested_preset = zipzi_editor_core::ShortcutPreset::default();
        let requested = store
            .read::<ShortcutOverrides>("keybindings.json")
            .and_then(|config| {
                let config = config.unwrap_or_default();
                requested_preset = config.preset;
                let mut conflicts = Vec::new();
                let effective = config.resolve_with_notices(&policy, normalize, &mut conflicts)?;
                notices.extend(conflicts.iter().map(crate::keybindings::conflict_label));
                Ok((config, effective))
            });
        let (bindings, shortcut_preset) = match requested {
            Ok((config, effective)) => {
                if let Err(e) = store.write("keybindings.last-good.json", &config) {
                    notices.push(e.to_string());
                }
                (effective, config.preset)
            }
            Err(e) => {
                notices.push(crate::keybindings::error_label(&e, requested_preset));
                store
                    .read::<ShortcutOverrides>("keybindings.last-good.json")
                    .ok()
                    .flatten()
                    .and_then(|c| Some((c.resolve(&policy, normalize).ok()?, c.preset)))
                    .unwrap_or_else(|| {
                        (
                            ShortcutOverrides::default()
                                .resolve(&policy, normalize)
                                .expect("valid defaults"),
                            Default::default(),
                        )
                    })
            }
        };
        let mut recent_files = store
            .read::<RecentFiles>("recent-files.json")
            .ok()
            .flatten()
            .unwrap_or_default();
        let stored_recent_files = recent_files.clone();
        recent_files.normalize();
        if recent_files != stored_recent_files {
            if let Err(error) = store.write("recent-files.json", &recent_files) {
                notices.push(error.to_string());
            }
        }
        let language = match store.read::<LanguagePreference>("language.json") {
            Ok(preference) => preference.and_then(|preference| preference.language),
            Err(error) => {
                notices.push(error.to_string());
                None
            }
        };
        // The retired workspace preference selected a mode. A new library
        // starts on the former Animation dock, including its saved edits.
        let layouts = store
            .read::<LayoutLibrary>(LAYOUT_LIBRARY)
            .and_then(|saved| {
                let layouts = saved.unwrap_or_default();
                layouts.validate()?;
                Ok(layouts)
            })
            .unwrap_or_else(|error| {
                notices.push(error.to_string());
                LayoutLibrary::default()
            });
        let layout_preset = match store.read::<LayoutPreset>("layout-preset.json") {
            Ok(preset) => preset,
            Err(error) => {
                notices.push(error.to_string());
                None
            }
        };
        let appearance = match store.read::<AppearancePreference>("appearance.json") {
            Ok(preference) => preference.unwrap_or_default(),
            Err(error) => {
                notices.push(error.to_string());
                AppearancePreference::default()
            }
        };
        let import = match store.read::<zipzi_editor_core::ImportSettings>("import.json") {
            Ok(preference) => preference.unwrap_or_default(),
            Err(error) => {
                notices.push(error.to_string());
                Default::default()
            }
        };
        let spine_version_label = store
            .read::<String>("spine-version-label.json")
            .unwrap_or_else(|e| {
                notices.push(e.to_string());
                None
            })
            .filter(|s| !s.trim().is_empty());
        let bake_spine = store
            .read::<bool>("spine-bake.json")
            .unwrap_or_else(|e| {
                notices.push(e.to_string());
                None
            })
            .unwrap_or_default();
        let mesh = match store.read::<MeshPreferences>("mesh.json") {
            Ok(fills) => fills.unwrap_or_default(),
            Err(error) => {
                notices.push(error.to_string());
                MeshPreferences::default()
            }
        };
        Self {
            spine_version_label,
            bake_spine,
            mesh,
            import,
            store,
            bindings,
            shortcut_preset,
            recent_files,
            language,
            layouts,
            layout_preset,
            ui_scale: appearance.ui_scale,
            color_theme: appearance.color_theme,
            object_colors: appearance.object_colors,
            notices,
        }
    }

    pub fn set_show_all_mesh_fills(&mut self, enabled: bool) -> anyhow::Result<()> {
        let mesh = MeshPreferences {
            show_all_fills: enabled,
        };
        self.store.write("mesh.json", &mesh)?;
        self.mesh = mesh;
        Ok(())
    }

    pub fn set_import(&mut self, import: zipzi_editor_core::ImportSettings) -> anyhow::Result<()> {
        self.store.write("import.json", &import)?;
        self.import = import;
        Ok(())
    }

    pub fn set_ui_scale(&mut self, ui_scale: UiScale) -> anyhow::Result<()> {
        self.store.write(
            "appearance.json",
            &AppearancePreference {
                ui_scale,
                ..self.appearance()
            },
        )?;
        self.ui_scale = ui_scale;
        Ok(())
    }

    pub fn set_color_theme(&mut self, color_theme: crate::theme::ColorTheme) -> anyhow::Result<()> {
        self.store.write(
            "appearance.json",
            &AppearancePreference {
                color_theme,
                ..self.appearance()
            },
        )?;
        self.color_theme = color_theme;
        Ok(())
    }

    fn appearance(&self) -> AppearancePreference {
        AppearancePreference {
            ui_scale: self.ui_scale,
            color_theme: self.color_theme,
            object_colors: self.object_colors.clone(),
        }
    }

    pub fn set_object_color(
        &mut self,
        kind: crate::theme::ObjectColorKind,
        color: Option<[u8; 3]>,
    ) -> anyhow::Result<()> {
        let mut appearance = self.appearance();
        if let Some(color) = color {
            appearance.object_colors.insert(kind, color);
        } else {
            appearance.object_colors.remove(&kind);
        }
        self.store.write("appearance.json", &appearance)?;
        self.object_colors = appearance.object_colors;
        Ok(())
    }

    pub(crate) fn save_layouts(&mut self, layouts: LayoutLibrary) -> anyhow::Result<()> {
        layouts.validate()?;
        self.store.write(LAYOUT_LIBRARY, &layouts)?;
        self.layouts = layouts;
        Ok(())
    }

    pub(crate) fn select_layout(&mut self, id: LayoutId) -> anyhow::Result<()> {
        if self.layouts.active == id {
            return Ok(());
        }
        self.save_layouts(LayoutLibrary {
            active: id,
            ..self.layouts.clone()
        })
    }

    pub(crate) fn set_layout_preset(&mut self, preset: LayoutPreset) -> anyhow::Result<()> {
        if self.layout_preset != Some(preset) {
            self.store.write("layout-preset.json", &preset)?;
            self.layout_preset = Some(preset);
        }
        Ok(())
    }

    pub fn set_language(&mut self, language: Option<String>) -> anyhow::Result<()> {
        self.store.write(
            "language.json",
            &LanguagePreference {
                language: language.clone(),
            },
        )?;
        self.language = language;
        Ok(())
    }

    pub fn push_recent_file(&mut self, path: impl AsRef<Path>) -> anyhow::Result<()> {
        self.recent_files.push(path.as_ref());
        self.store.write("recent-files.json", &self.recent_files)
    }

    pub fn remove_recent_file(&mut self, path: &Path) -> anyhow::Result<()> {
        self.recent_files.remove(path);
        self.store.write("recent-files.json", &self.recent_files)
    }

    pub fn clear_recent_files(&mut self) -> anyhow::Result<()> {
        self.recent_files.clear();
        self.store.write("recent-files.json", &self.recent_files)
    }
}

pub fn keyboard_policy() -> zipzi_editor_core::KeyboardPolicy {
    use zipzi_editor_core::ShortcutPlatform;
    zipzi_editor_core::KeyboardPolicy::for_platform(if cfg!(target_os = "macos") {
        ShortcutPlatform::Macos
    } else if cfg!(target_os = "windows") {
        ShortcutPlatform::Windows
    } else {
        ShortcutPlatform::Linux
    })
}

pub(crate) fn primary_modifier(modifiers: gpui_kit::Modifiers) -> bool {
    primary_modifier_for(keyboard_policy().platform, modifiers)
}

fn primary_modifier_for(
    platform: zipzi_editor_core::ShortcutPlatform,
    modifiers: gpui_kit::Modifiers,
) -> bool {
    match platform {
        zipzi_editor_core::ShortcutPlatform::Macos => modifiers.platform,
        zipzi_editor_core::ShortcutPlatform::Windows
        | zipzi_editor_core::ShortcutPlatform::Linux => modifiers.control,
    }
}

pub(crate) fn keyboard_os() -> gpui_kit::OperatingSystem {
    use gpui_kit::OperatingSystem;
    use zipzi_editor_core::ShortcutPlatform;
    match keyboard_policy().platform {
        ShortcutPlatform::Macos => OperatingSystem::Mac,
        ShortcutPlatform::Windows => OperatingSystem::Windows,
        ShortcutPlatform::Linux => OperatingSystem::Linux,
    }
}

pub fn normalize_key(key: &str, mapper: &dyn PlatformKeyboardMapper) -> anyhow::Result<String> {
    let key = Keystroke::parse_with_os(key, crate::settings::keyboard_os())?;
    let named = [
        "escape",
        "enter",
        "tab",
        "backspace",
        "delete",
        "space",
        "up",
        "down",
        "left",
        "right",
        "home",
        "end",
        "pageup",
        "pagedown",
    ];
    anyhow::ensure!(
        key.key_char.is_none()
            && (key.key.chars().count() == 1
                || named.contains(&key.key.as_str())
                || key
                    .key
                    .strip_prefix('f')
                    .and_then(|n| n.parse::<u8>().ok())
                    .is_some_and(|n| (1..=24).contains(&n))),
        "Unknown key: {}",
        key.key
    );
    Ok(KeybindingKeystroke::new_with_mapper(key, true, mapper).unparse(keyboard_os()))
}

#[cfg(test)]
mod tests {
    use super::{Settings, normalize_key, primary_modifier_for};
    use gpui_kit::{DummyKeyboardMapper, Modifiers};
    use zipzi_editor_core::{
        CommandId, ConfigStore, ShortcutOverride, ShortcutOverrides, ShortcutPlatform,
    };
    #[test]
    fn pointer_primary_modifier_matches_shortcut_policy() {
        let command = Modifiers {
            platform: true,
            ..Default::default()
        };
        let control = Modifiers {
            control: true,
            ..Default::default()
        };
        assert!(primary_modifier_for(ShortcutPlatform::Macos, command));
        assert!(!primary_modifier_for(ShortcutPlatform::Macos, control));
        assert!(primary_modifier_for(ShortcutPlatform::Windows, control));
        assert!(!primary_modifier_for(ShortcutPlatform::Windows, command));
    }
    #[test]
    fn recent_files_load_deduplicates_and_persists_project_directories() -> anyhow::Result<()> {
        use zipzi_editor_core::RecentFiles;
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        let first = dir.path().join("first.zipzi");
        let second = dir.path().join("second.zipzi");
        store.write(
            "recent-files.json",
            &RecentFiles {
                paths: vec![first.clone(), second.clone(), first.clone()],
            },
        )?;
        let mut settings = Settings::from_store(store.clone(), &DummyKeyboardMapper);
        assert_eq!(
            settings.recent_files.paths,
            vec![first.clone(), second.clone()]
        );
        assert_eq!(
            store.read::<RecentFiles>("recent-files.json")?,
            Some(settings.recent_files.clone())
        );
        settings.push_recent_file(second.clone())?;
        assert_eq!(settings.recent_files.paths, vec![second, first]);
        assert_eq!(
            Settings::from_store(store, &DummyKeyboardMapper).recent_files,
            settings.recent_files
        );
        Ok(())
    }

    #[test]
    fn appearance_preferences_preserve_each_other_and_default_missing_fields() -> anyhow::Result<()>
    {
        use super::UiScale;
        use crate::theme::{ColorTheme, ObjectColorKind};
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        store.write("appearance.json", &serde_json::json!({"ui_scale": "110"}))?;
        let mut settings = Settings::from_store(store.clone(), &DummyKeyboardMapper);
        assert_eq!(settings.color_theme, ColorTheme::Dark);
        assert_eq!(settings.ui_scale, UiScale::Large);
        assert!(settings.object_colors.is_empty());
        settings.set_object_color(ObjectColorKind::Mesh, Some([90, 120, 200]))?;
        for theme in ColorTheme::ALL {
            settings.set_color_theme(theme)?;
            settings.set_ui_scale(UiScale::Largest)?;
            let restored = Settings::from_store(store.clone(), &DummyKeyboardMapper);
            assert_eq!(restored.color_theme, theme);
            assert_eq!(restored.ui_scale, UiScale::Largest);
            assert_eq!(
                restored.object_colors[&ObjectColorKind::Mesh],
                [90, 120, 200]
            );
        }
        settings.set_object_color(ObjectColorKind::Mesh, None)?;
        assert!(
            Settings::from_store(store.clone(), &DummyKeyboardMapper)
                .object_colors
                .is_empty()
        );
        std::fs::write(dir.path().join("appearance.json"), "{")?;
        let restored = Settings::from_store(store, &DummyKeyboardMapper);
        assert_eq!(restored.color_theme, ColorTheme::Dark);
        assert_eq!(restored.ui_scale, UiScale::Standard);
        assert!(!restored.notices.is_empty());
        Ok(())
    }
    #[test]
    fn language_preference_survives_reload() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        let mut settings = Settings::from_store(store.clone(), &DummyKeyboardMapper);
        assert_eq!(settings.language, None);
        settings.set_language(Some("zh-CN".into()))?;
        assert_eq!(
            Settings::from_store(store.clone(), &DummyKeyboardMapper)
                .language
                .as_deref(),
            Some("zh-CN")
        );
        settings.set_language(None)?;
        assert_eq!(
            Settings::from_store(store, &DummyKeyboardMapper).language,
            None
        );
        Ok(())
    }
    #[test]
    fn layouts_start_on_animation_and_restore_the_last_selection() -> anyhow::Result<()> {
        use zipzi_editor_core::{LayoutId, LayoutTemplate};
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        store.write(
            "workspace.json",
            &serde_json::json!({"workspace":"modeling"}),
        )?;
        let mut settings = Settings::from_store(store.clone(), &DummyKeyboardMapper);
        assert_eq!(
            settings.layouts.active,
            LayoutId::BuiltIn(LayoutTemplate::Animation)
        );
        let other = LayoutId::BuiltIn(LayoutTemplate::Modeling);
        settings.select_layout(other)?;
        assert_eq!(
            Settings::from_store(store.clone(), &DummyKeyboardMapper)
                .layouts
                .active,
            other
        );
        std::fs::write(dir.path().join("layouts.json"), "{")?;
        let settings = Settings::from_store(store, &DummyKeyboardMapper);
        assert_eq!(settings.layouts.active, LayoutId::default());
        assert!(!settings.notices.is_empty());
        Ok(())
    }
    #[test]
    fn failed_config_keeps_previous_valid_bindings_and_defaults_can_be_restored()
    -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let store = ConfigStore::new(dir.path());
        let valid = ShortcutOverrides {
            preset: Default::default(),
            bindings: vec![
                ShortcutOverride {
                    platform: None,
                    command: CommandId::Open,
                    keys: vec!["cmd-alt-o".into()],
                },
                ShortcutOverride {
                    platform: None,
                    command: CommandId::Save,
                    keys: vec![],
                },
            ],
        };
        store.write("keybindings.json", &valid)?;
        let first = Settings::from_store(store.clone(), &DummyKeyboardMapper);
        assert!(first.notices.is_empty());
        assert!(!first.bindings.iter().any(|b| b.command == CommandId::Save));
        let conflict = ShortcutOverrides {
            preset: Default::default(),
            bindings: vec![ShortcutOverride {
                platform: None,
                command: CommandId::Open,
                keys: vec!["cmd-s".into()],
            }],
        };
        store.write("keybindings.json", &conflict)?;
        let second = Settings::from_store(store.clone(), &DummyKeyboardMapper);
        assert!(!second.notices.is_empty());
        assert_eq!(
            first
                .bindings
                .iter()
                .map(|b| (&b.key, b.command))
                .collect::<Vec<_>>(),
            second
                .bindings
                .iter()
                .map(|b| (&b.key, b.command))
                .collect::<Vec<_>>()
        );
        std::fs::write(dir.path().join("keybindings.json"), "{")?;
        assert!(
            !Settings::from_store(store.clone(), &DummyKeyboardMapper)
                .notices
                .is_empty()
        );
        store.write("keybindings.json", &ShortcutOverrides::default())?;
        let restored = Settings::from_store(store, &DummyKeyboardMapper);
        assert!(restored.notices.is_empty());
        assert!(
            restored
                .bindings
                .iter()
                .any(|b| b.command == CommandId::Save)
        );
        Ok(())
    }
    #[test]
    fn gpui_normalization_diagnoses_alias_conflicts_and_invalid_keys() -> anyhow::Result<()> {
        assert_eq!(
            normalize_key("secondary-o", &DummyKeyboardMapper)?,
            normalize_key("cmd-o", &DummyKeyboardMapper)?
        );
        assert!(normalize_key("cmd-this-key-does-not-exist", &DummyKeyboardMapper).is_err());
        assert!(normalize_key("cmd-unicorn", &DummyKeyboardMapper).is_err());
        let config = ShortcutOverrides {
            preset: Default::default(),
            bindings: vec![ShortcutOverride {
                platform: None,
                command: CommandId::Open,
                keys: vec!["secondary-s".into()],
            }],
        };
        assert!(
            config
                .resolve(&super::keyboard_policy(), |s| normalize_key(
                    s,
                    &DummyKeyboardMapper
                ))
                .is_err()
        );
        for key in ["a", "cmd-c", "ctrl-a"] {
            let config = ShortcutOverrides {
                preset: Default::default(),
                bindings: vec![ShortcutOverride {
                    platform: None,
                    command: CommandId::CancelProperty,
                    keys: vec![key.into()],
                }],
            };
            assert!(
                config
                    .resolve(&super::keyboard_policy(), |s| normalize_key(
                        s,
                        &DummyKeyboardMapper
                    ))
                    .is_err()
            );
        }
        Ok(())
    }
}
