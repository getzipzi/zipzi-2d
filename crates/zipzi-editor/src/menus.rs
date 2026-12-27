//! Native menu structure and state derived from the core command catalog.
use super::*;
use crate::actions::*;
use gpui_kit::component::{WindowExt, input};
use std::path::{Path, PathBuf};
use zipzi_editor_core::{COMMANDS, CommandId};

/// Structural creation availability is independent of pose previews and textures.
#[derive(Default)]
pub(super) struct SceneCreationMenuCache {
    document: Option<zipzi_editor_core::DocumentId>,
    layout: Option<zipzi_core::state::ContentId>,
    locks: Vec<String>,
    pending: bool,
    selection: Vec<zipzi_editor_core::ObjectRef>,
    states: std::collections::HashMap<
        CommandId,
        std::sync::Arc<anyhow::Result<zipzi_contract::authoring::CapabilityState>>,
    >,
    #[cfg(test)]
    pub builds: usize,
}
impl SceneCreationMenuCache {
    fn refresh(&mut self, editor: &Editor) {
        let Some(document) = editor.document() else {
            return;
        };
        let layout = document.evaluation_layout_id();
        let locks = document.locked_object_ids();
        if self.document == editor.active_id()
            && self.layout == Some(layout)
            && self.locks == locks
            && self.pending == document.has_pending_edit()
            && self.selection == document.context().selections
        {
            return;
        }
        self.document = editor.active_id();
        self.layout = Some(layout);
        self.locks = locks;
        self.pending = document.has_pending_edit();
        self.selection = document.context().selections.clone();
        self.states = crate::authoring::scene_creation::all_commands()
            .map(|id| {
                (
                    id,
                    std::sync::Arc::new(editor.authoring_command_capability(id)),
                )
            })
            .collect();
        #[cfg(test)]
        {
            self.builds += 1;
        }
    }
}

#[derive(Default)]
pub(super) struct MenuController {
    pub(crate) state: MenuState,
    pub(crate) scene_creation: SceneCreationMenuCache,
    pending_after_draw: bool,
    pub(super) after_commit: Option<zipzi_editor_core::AnimationViewportIdentity>,
    revision: u64,
    refreshed: Option<u64>,
}

impl MenuController {
    pub(super) fn invalidate(&mut self) {
        self.revision = self.revision.wrapping_add(1);
    }

    pub(super) fn needs_refresh(&self) -> bool {
        self.refreshed != Some(self.revision)
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct MenuState {
    pub commands: Vec<zipzi_editor_core::CommandState>,
    pub creation_reasons: Vec<Option<String>>,
    pub targets: Vec<zipzi_editor_core::CommandTarget>,
    pub text: bool,
    pub clipboard_counts: (usize, usize),
    pub clipboard_kinds: (
        Option<zipzi_editor_core::ObjectKind>,
        Option<zipzi_editor_core::ObjectKind>,
    ),
    pub timeline_clipboard: bool,
    pub modal: bool,
    pub welcome: bool,
    pub recent_files: Vec<PathBuf>,
    pub language: Option<String>,
    pub deformer_visibility: zipzi_editor_core::DeformerVisibility,
    pub layout: zipzi_editor_core::LayoutId,
    pub color_theme: theme::ColorTheme,
}

pub fn path_title(path: &Path) -> String {
    path.file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

pub fn format_parent_path(path: &Path) -> String {
    let parent = path.parent();
    let Some(parent) = parent else {
        return String::new();
    };
    let parent_str = parent.to_string_lossy();
    if let Ok(home) = zipzi_editor_core::platform_paths::user_home() {
        let home_str = home.to_string_lossy();
        if parent_str.starts_with(&*home_str) {
            return format!("~{}", &parent_str[home_str.len()..]);
        }
    }
    parent_str.into_owned()
}

pub fn recent_file_label(path: &Path, all_paths: &[PathBuf]) -> String {
    let title = path_title(path);
    let duplicates = all_paths.iter().filter(|p| path_title(p) == title).count();
    if duplicates > 1 {
        let parent_display = format_parent_path(path);
        if !parent_display.is_empty() {
            format!("{title} — {parent_display}")
        } else {
            title
        }
    } else {
        title
    }
}
/// View controls the canvas and presentation; Window owns navigation.
fn view_menu(item: impl Fn(CommandId) -> MenuItem, selected_theme: theme::ColorTheme) -> Menu {
    Menu::new(t!("menu.view")).items([
        MenuItem::submenu(
            Menu::new(t!("editor.color_theme")).items(theme::ColorTheme::ALL.map(|choice| {
                MenuItem::action(choice.label(), SetColorTheme { theme: choice })
                    .checked(choice == selected_theme)
            })),
        ),
        MenuItem::action(t!("menu.toggle_theme"), ToggleTheme),
        MenuItem::separator(),
        item(CommandId::FitView),
        item(CommandId::ResetView),
        item(CommandId::ZoomIn),
        item(CommandId::ZoomOut),
        item(CommandId::ToggleViewportIsolation),
        MenuItem::separator(),
        MenuItem::submenu(Menu::new(t!("menu.playback")).items([
            item(CommandId::PlayPause),
            item(CommandId::RewindAnimation),
            item(CommandId::ClearExpression),
            item(CommandId::ResetAnimation),
        ])),
        MenuItem::separator(),
        MenuItem::submenu(Menu::new(t!("menu.tools")).items([
            item(CommandId::SelectTool),
            item(CommandId::BoneTranslate),
            item(CommandId::BoneRotate),
            item(CommandId::BoneScale),
            item(CommandId::BoneShear),
            item(CommandId::BoneKeyTransform),
            item(CommandId::LassoTool),
            item(CommandId::BrushSelectTool),
            item(CommandId::GlueTool),
            item(CommandId::BoneWeightsTool),
            item(CommandId::HandTool),
            MenuItem::separator(),
            item(CommandId::CancelGesture),
        ])),
        MenuItem::submenu(Menu::new(t!("menu.mesh_editing")).items([
            item(CommandId::GenerateMesh),
            item(CommandId::ManualMesh),
            MenuItem::separator(),
            item(CommandId::ManualSelect),
            item(CommandId::ManualLasso),
            item(CommandId::ManualCreate),
            item(CommandId::ManualDelete),
            item(CommandId::ManualRemoveSelection),
            item(CommandId::ManualReconnect),
            item(CommandId::ManualSourceView),
            item(CommandId::ManualPadSource),
        ])),
        MenuItem::submenu(Menu::new(t!("menu.deformer_visibility")).items([
            item(CommandId::ToggleBones),
            item(CommandId::ToggleAncestorDeformers),
            item(CommandId::ToggleDeformers),
        ])),
        MenuItem::separator(),
        item(CommandId::ShowShortcuts),
        item(CommandId::ResetShortcuts),
    ])
}

impl EditorView {
    pub(crate) fn refresh_native_menus_after_draw(&mut self, window: &Window, cx: &Context<Self>) {
        if self.menus.pending_after_draw {
            return;
        }
        self.menus.pending_after_draw = true;
        let owner = cx.weak_entity();
        // Frame callbacks run before drawing. Let the first frame show the edit.
        window.on_next_frame(move |window, _| {
            window.on_next_frame(move |window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    view.menus.pending_after_draw = false;
                    view.menus.after_commit = None;
                    let modal = view.modal || window.has_active_dialog(cx);
                    view.refresh_menus(modal, window, cx);
                });
            });
        });
    }

    pub(super) fn refresh_menus(
        &mut self,
        modal: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _span = benchmark::parameter_overlay::ui_span("ui.refresh_menus");
        self.menus.refreshed = Some(self.menus.revision);
        let text = self.has_focused_input(window, cx);
        let property_form_edit = self.dock.as_ref().is_some_and(|dock| {
            dock.properties.read(cx).active_property_edit(
                &self.authoring.property_forms,
                window,
                cx,
            )
        });
        let property_state = |id, mut state: zipzi_editor_core::CommandState| {
            if property_form_edit
                && matches!(id, CommandId::CommitProperty | CommandId::CancelProperty)
            {
                state.enabled = true;
                state.disabled_reason = None;
            }
            state
        };
        if !self.editor.is_busy()
            && self.editor.editing_context() == Some(zipzi_editor_core::EditingContext::Modeling)
        {
            self.menus.scene_creation.refresh(&self.editor);
        }
        // Only structural creation queries are cached; preview/focus-dependent
        // checked and enabled states still use the current editor context.
        let capabilities: std::collections::HashMap<_, _> = crate::authoring::creation_commands()
            .filter(|id| {
                let expected = if id.scene_creation_type().is_some()
                    || matches!(
                        id,
                        CommandId::CreateParameter | CommandId::CreateParameterGroup
                    ) {
                    zipzi_editor_core::EditingContext::Modeling
                } else {
                    zipzi_editor_core::EditingContext::Animation
                };
                !self.editor.is_busy() && self.editor.editing_context() == Some(expected)
            })
            .map(|id| {
                let capability = if id.scene_creation_type().is_some() {
                    self.menus.scene_creation.states[&id].clone()
                } else {
                    std::sync::Arc::new(self.editor.authoring_command_capability(id))
                };
                (id, capability)
            })
            .collect();
        let settings = cx.global::<settings::Settings>();
        let mut targets = Vec::with_capacity(COMMANDS.len());
        let clipboard_target = self
            .focused_input_target(window, cx)
            .or(self.input_router.menu_target.get());
        let timeline_clipboard = matches!(
            clipboard_target,
            Some(crate::input_routing::LocalTarget::Timeline(_))
        );
        let copy_target =
            crate::input_routing::command_at(self, cx, CommandId::CopyObjects, clipboard_target)
                .target;
        let rows = self.editor.object_clipboard_selection(copy_target);
        let clipboard_counts = (rows.len(), self.editor.object_clipboard_count());
        let clipboard_kinds = (
            rows.first()
                .map(|o| o.kind)
                .filter(|kind| rows.iter().all(|o| o.kind == *kind)),
            self.editor.object_clipboard_kind(),
        );
        let state = MenuState {
            clipboard_counts,
            clipboard_kinds,
            timeline_clipboard,
            color_theme: theme::current(cx),
            layout: self.editor.layout_id(),
            deformer_visibility: self.editor.deformer_visibility(),
            commands: COMMANDS
                .iter()
                .map(|s| {
                    let command = if s.id.is_object_clipboard()
                        || matches!(
                            s.id,
                            CommandId::TimelineCopy
                                | CommandId::TimelinePaste
                                | CommandId::TimelineSelectAll
                        ) {
                        crate::input_routing::command_at(self, cx, s.id, clipboard_target)
                            .with_source(zipzi_editor_core::CommandSource::NativeMenu)
                    } else if s.id == CommandId::DeleteObject {
                        self.object_deletion_invocation(
                            zipzi_editor_core::CommandSource::NativeMenu,
                            window,
                            cx,
                        )
                    } else {
                        self.viewport_command(s.id, zipzi_editor_core::CommandSource::NativeMenu)
                    };
                    targets.push(command.target);
                    let state = if let Some(capability) = capabilities.get(&s.id) {
                        self.editor
                            .command_state_with_authoring_capability(command, capability)
                    } else {
                        self.editor.command_state(command)
                    };
                    property_state(s.id, state)
                })
                .collect(),
            creation_reasons: crate::authoring::creation_commands()
                .map(|id| {
                    let capability = capabilities.get(&id)?;
                    match capability.as_ref() {
                        Ok(zipzi_contract::authoring::CapabilityState::Available) => None,
                        Ok(
                            zipzi_contract::authoring::CapabilityState::Unavailable { code }
                            | zipzi_contract::authoring::CapabilityState::Unsupported { code },
                        ) => Some(crate::authoring::availability_reason(code)),
                        Err(error) => {
                            Some(crate::authoring::scene_creation::creation_error(&error))
                        }
                    }
                })
                .collect(),
            targets,
            text,
            modal,
            welcome: self.welcome.is_some(),
            recent_files: settings.recent_files.paths.clone(),
            language: settings.language.clone(),
        };
        if self.menus.state == state {
            return;
        }
        self.menus.state = state;
        let recent_files = &settings.recent_files.paths;
        let recent_menu = if recent_files.is_empty() {
            Menu::new(t!("menu.open_recent"))
                .disabled(true)
                .items([MenuItem::action(t!("menu.no_recent_files"), ClearRecent).disabled(true)])
        } else {
            let mut items: Vec<MenuItem> = recent_files
                .iter()
                .map(|path| {
                    let label = recent_file_label(path, recent_files);
                    MenuItem::action(label, OpenRecent { path: path.clone() }).disabled(modal)
                })
                .collect();
            items.push(MenuItem::separator());
            items.push(MenuItem::action(t!("menu.clear_recent"), ClearRecent).disabled(modal));
            Menu::new(t!("menu.open_recent"))
                .disabled(modal)
                .items(items)
        };
        let item = |id: CommandId| {
            let ordinal = id as usize;
            let command = zipzi_editor_core::Command {
                id,
                target: self.menus.state.targets[ordinal],
                source: zipzi_editor_core::CommandSource::NativeMenu,
            };
            let state = self.menus.state.commands[ordinal];
            let mut label = match id {
                CommandId::CopyObjects
                    if clipboard_kinds.0
                        == Some(zipzi_editor_core::ObjectKind::MotionRegistration) =>
                {
                    t!(
                        "object_clipboard.copy_reference",
                        count = clipboard_counts.0
                    )
                    .into_owned()
                }
                CommandId::PasteObjects
                    if clipboard_kinds.1
                        == Some(zipzi_editor_core::ObjectKind::MotionRegistration) =>
                {
                    t!("object_clipboard.paste_reference").into_owned()
                }
                CommandId::PasteObjects
                    if clipboard_kinds.1 == Some(zipzi_editor_core::ObjectKind::Motion) =>
                {
                    t!("object_clipboard.paste_content").into_owned()
                }
                CommandId::CopyObjects if clipboard_counts.0 > 0 => {
                    t!("object_clipboard.copy_count", count = clipboard_counts.0).into_owned()
                }
                CommandId::PasteObjects if clipboard_counts.1 > 0 => {
                    t!("object_clipboard.paste_count", count = clipboard_counts.1).into_owned()
                }
                _ => t!(id.spec().label).into_owned(),
            };
            if !state.enabled {
                if let Some(reason) = crate::authoring::creation_commands()
                    .position(|command| command == id)
                    .and_then(|i| self.menus.state.creation_reasons[i].as_ref())
                {
                    label = format!("{label} · {reason}");
                }
            }
            MenuItem::action(label, RunCommand::targeted(command))
                .disabled(
                    (modal && !(self.welcome.is_some() && crate::ui::welcome::allows_command(id)))
                        || !state.enabled
                        || (text && (id == CommandId::DeleteObject || id.is_object_clipboard()))
                        || (matches!(id, CommandId::CopyObjects | CommandId::DuplicateObjects)
                            && clipboard_counts.0 == 0),
                )
                .checked(state.checked)
        };
        let edit = if text {
            vec![
                MenuItem::os_action(t!("menu.undo"), input::Undo, OsAction::Undo),
                MenuItem::os_action(t!("menu.redo"), input::Redo, OsAction::Redo),
            ]
        } else {
            vec![item(CommandId::Undo), item(CommandId::Redo)]
        };
        let trace = frame_trace::next_id();
        frame_trace::emit(trace, "native_menus_begin", &[]);
        cx.set_menus([
            Menu::new(t!("app.title")).items([
                MenuItem::action(t!("app.about"), About),
                MenuItem::action(t!("agent.title"), AgentSetup).disabled(modal),
                item(CommandId::Settings),
                MenuItem::action(t!("welcome.show"), ShowWelcome).disabled(modal),
                MenuItem::action(t!("updates.check"), CheckUpdates).disabled(modal),
                MenuItem::submenu(
                    Menu::new(t!("menu.language")).items([
                        MenuItem::action(t!("menu.follow_system"), SetLanguage { language: None })
                            .checked(settings.language.is_none()),
                        MenuItem::action(
                            t!("menu.english"),
                            SetLanguage {
                                language: Some("en".into()),
                            },
                        )
                        .checked(settings.language.as_deref() == Some("en")),
                        MenuItem::action(
                            t!("menu.simplified_chinese"),
                            SetLanguage {
                                language: Some("zh-CN".into()),
                            },
                        )
                        .checked(settings.language.as_deref() == Some("zh-CN")),
                        MenuItem::action(
                            t!("menu.japanese"),
                            SetLanguage {
                                language: Some("ja".into()),
                            },
                        )
                        .checked(settings.language.as_deref() == Some("ja")),
                    ]),
                ),
                MenuItem::separator(),
                MenuItem::os_submenu(t!("menu.services"), SystemMenuType::Services),
                MenuItem::action(t!("app.hide"), Hide),
                MenuItem::action(t!("app.hide_others"), HideOthers),
                MenuItem::action(t!("app.show_all"), ShowAll),
                MenuItem::separator(),
                item(CommandId::Quit),
            ]),
            Menu::new(t!("menu.file")).items([
                item(CommandId::New),
                item(CommandId::Open),
                MenuItem::submenu(recent_menu),
                MenuItem::submenu(Menu::new(t!("menu.import")).items([
                    item(CommandId::ImportModel3),
                    item(CommandId::ImportPsd),
                    item(CommandId::ImportSpine),
                ])),
                MenuItem::separator(),
                item(CommandId::Save),
                item(CommandId::SaveAs),
                item(CommandId::SaveUpgradeCopy),
                MenuItem::submenu(Menu::new(t!("menu.export")).items([
                    item(CommandId::ExportAnimation),
                    item(CommandId::PreflightRuntime),
                    item(CommandId::ExportRuntime),
                    item(CommandId::PreflightSpine),
                    item(CommandId::ExportSpine),
                    item(CommandId::ExportPsd),
                ])),
                item(CommandId::Close),
                MenuItem::action(t!("menu.close_window"), CloseWindow)
                    .disabled(modal && self.welcome.is_none()),
            ]),
            Menu::new(t!("menu.edit")).items(
                edit.into_iter().chain([
                    MenuItem::separator(),
                    MenuItem::os_action(t!("menu.cut"), input::Cut, OsAction::Cut),
                    if text {
                        MenuItem::os_action(t!("menu.copy"), input::Copy, OsAction::Copy)
                    } else if timeline_clipboard {
                        item(CommandId::TimelineCopy)
                    } else {
                        item(CommandId::CopyObjects)
                    },
                    if text {
                        MenuItem::os_action(t!("menu.paste"), input::Paste, OsAction::Paste)
                    } else if timeline_clipboard {
                        item(CommandId::TimelinePaste)
                    } else {
                        item(CommandId::PasteObjects)
                    },
                    item(CommandId::DuplicateObjects),
                    if text {
                        MenuItem::os_action(
                            t!("menu.select_all"),
                            input::SelectAll,
                            OsAction::SelectAll,
                        )
                    } else if timeline_clipboard {
                        item(CommandId::TimelineSelectAll)
                    } else {
                        item(CommandId::SelectAll)
                    },
                    item(CommandId::Deselect),
                    item(CommandId::DeleteObject),
                    item(CommandId::CommitProperty),
                    item(CommandId::CancelProperty),
                    MenuItem::separator(),
                    MenuItem::submenu(
                        Menu::new(t!("menu.create_object")).items(
                            crate::authoring::scene_creation::COMMANDS
                                .into_iter()
                                .map(&item)
                                .chain([
                                    MenuItem::submenu(
                                        Menu::new(t!("authoring.deformation_creation")).items(
                                            crate::authoring::scene_creation::DEFORMATION_COMMANDS
                                                .into_iter()
                                                .map(&item),
                                        ),
                                    ),
                                    MenuItem::separator(),
                                    item(CommandId::CreateBoneTreeMesh),
                                    item(CommandId::CreateSkin),
                                    item(CommandId::CreateParameter),
                                    item(CommandId::CreateParameterGroup),
                                    MenuItem::separator(),
                                    item(CommandId::CreatePhysicsGroup),
                                    item(CommandId::CreatePoseGroup),
                                    item(CommandId::CreatePoseEntry),
                                    item(CommandId::CreatePoseLink),
                                    item(CommandId::CreateMotion),
                                    item(CommandId::CreateMotionGroup),
                                    item(CommandId::CreateExpression),
                                    item(CommandId::CreateExpressionEntry),
                                ]),
                        ),
                    ),
                ]),
            ),
            view_menu(item, theme::current(cx)),
            Menu::new(t!("menu.window")).items([
                item(CommandId::SearchAssets),
                item(CommandId::FunctionEditor),
                MenuItem::separator(),
                item(CommandId::Previous),
                item(CommandId::Next),
                MenuItem::separator(),
                MenuItem::action(t!("menu.minimize"), Minimize),
                MenuItem::action(t!("menu.zoom_window"), ZoomWindow),
            ]),
        ]);
        frame_trace::emit(trace, "native_menus_end", &[]);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn recent_file_label_formatting() {
        use super::{path_title, recent_file_label};
        use std::path::PathBuf;

        let p1 = PathBuf::from("/models/mao.zipzi");
        let p2 = PathBuf::from("/models/shirousagi.zipzi");
        let all = vec![p1.clone(), p2.clone()];

        assert_eq!(path_title(&p1), "mao.zipzi");
        assert_eq!(path_title(&p2), "shirousagi.zipzi");

        assert_eq!(recent_file_label(&p1, &all), "mao.zipzi");
        assert_eq!(recent_file_label(&p2, &all), "shirousagi.zipzi");

        // Disambiguate duplicates with parent path
        let dup1 = PathBuf::from("/work/mao.zipzi");
        let dup2 = PathBuf::from("/backup/mao.zipzi");
        let dups = vec![dup1.clone(), dup2.clone()];

        assert_eq!(recent_file_label(&dup1, &dups), "mao.zipzi — /work");
        assert_eq!(recent_file_label(&dup2, &dups), "mao.zipzi — /backup");
    }
}
