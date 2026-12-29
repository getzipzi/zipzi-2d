use super::controls;
use crate::{EditorView, t, ui::compact};
use gpui_kit::base::actions::Cancel;
use gpui_kit::component::{
    ActiveTheme, Disableable, IconName, TitleBar,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenuItem},
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::{CommandId, EditTarget, EditingContext, PanelKind};

/// Independently repaint the Setup indicator on the first slider move.
#[derive(Default)]
pub(crate) struct SetupLight(bool);

impl SetupLight {
    pub(crate) fn sync(view: &EditorView, cx: &mut App) {
        let active = view.editor.edit_target() == EditTarget::SetupPreview;
        if view.setup_light.read(cx).0 != active {
            view.setup_light.update(cx, |light, cx| {
                light.0 = active;
                cx.notify();
            });
            if let Some(dock) = &view.dock {
                App::notify(cx, dock.properties.entity_id());
            }
        }
    }
}

fn setup_lamp(cx: &App) -> impl IntoElement + use<> {
    div()
        .id("setup-preview-light")
        .test_support()
        .size(compact::rem(6.))
        .rounded_full()
        .bg(rgb(0xff4141))
        .shadow(vec![BoxShadow {
            color: rgba(0xff303080).into(),
            offset: point(px(0.), px(0.)),
            blur_radius: compact::scaled(5., cx),
            spread_radius: px(0.),
            inset: false,
        }])
}

impl Render for SetupLight {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .absolute()
            .inset_0()
            .id("setup-preview-hint")
            .when(self.0, |area| {
                area.cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_end()
                    .pr(compact::rem(24.))
                    .aria_label(t!("workspace.setup_preview").into_owned())
                    .tooltip(|w, cx| {
                        gpui_kit::component::tooltip::Tooltip::new(
                            t!("workspace.setup_preview").into_owned(),
                        )
                        .build(w, cx)
                    })
                    .child(setup_lamp(cx))
            })
    }
}

const MODE_WIDTH: f32 = 248.;
const MODE_HEIGHT: f32 = 24.;

/// Extend the client area into the native title bar while retaining macOS controls.
pub fn window_options() -> WindowOptions {
    WindowOptions {
        titlebar: Some(TitlebarOptions {
            title: Some(t!("app.title").into()),
            ..TitleBar::title_bar_options()
        }),
        ..TitleBar::window_options()
    }
}

pub fn render_title_bar(
    view: &EditorView,
    modal: bool,
    window: &mut Window,
    cx: &mut Context<EditorView>,
) -> impl IntoElement {
    SetupLight::sync(view, cx);
    let owner = cx.entity();
    let application_menu = view.application_menu.clone();
    let menu_expanded = !cfg!(target_os = "macos") && application_menu.read(cx).expanded();
    // Kit reserves 80px for macOS traffic lights, otherwise a 12px inset.
    let native_inset = px(if cfg!(target_os = "macos") && !window.is_fullscreen() {
        80.
    } else {
        12.
    });
    // Center on the whole window, independent of native controls and project width.
    let switch_width = compact::scaled(MODE_WIDTH, cx);
    let switch_left = (window.viewport_size().width - switch_width) * 0.5;
    let show_switch = !menu_expanded && view.editor.active_id().is_some();
    let menu_width = if cfg!(target_os = "macos") {
        px(0.)
    } else {
        compact::scaled(42., cx)
    };
    let left_width = switch_left - native_inset - menu_width;
    let mut project_width = compact::scaled(160., cx);
    if show_switch {
        project_width = project_width.min((left_width - compact::scaled(20., cx)).max(px(48.)));
    }
    let chrome = div()
        .absolute()
        .size_full()
        .flex()
        .items_center()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .when(show_switch, |left| left.max_w(switch_left - native_inset))
                .gap(compact::rem(compact::PADDING))
                .when(!cfg!(target_os = "macos"), |left| {
                    left.child(
                        control_region("application-menu-control")
                            .min_w_0()
                            .flex_shrink_1()
                            .child(application_menu),
                    )
                })
                .when(!menu_expanded, |left| {
                    left.child(
                        control_region("project-select-control")
                            .w(project_width)
                            .min_w_0()
                            .child(render_project_select(view, modal, project_width, cx)),
                    )
                })
                .child(
                    div()
                        .id("window-titlebar-drag-region")
                        .test_support()
                        .h_full()
                        .min_w(compact::rem(12.))
                        .flex_1(),
                ),
        )
        .when(show_switch, |bar| bar.child(div().flex_1().h_full()))
        .when(crate::updates::ready(cx), |bar| {
            bar.child(
                control_region("workspace-update-control").child(
                    compact::button(Button::new("workspace-update-ready"))
                        .ghost()
                        .icon(IconName::RefreshCw)
                        .text_color(cx.theme().muted_foreground)
                        .accessibility_label(t!("updates.ready_hint"))
                        .tooltip(t!("updates.ready_hint"))
                        .disabled(modal)
                        .on_click(|_, window, cx| crate::updates::ui::show(window, cx, false)),
                ),
            )
        })
        .child(
            // A layout switch invalidates the open menu and its captured dock targets.
            control_region((
                "workspace-titlebar-more",
                view.editor.workspace_revision() as usize,
            ))
            .mr(compact::chrome_inset(cx))
            .child(controls::render_more_menu(
                &owner,
                modal || view.editor.exiting(),
            )),
        );

    div()
        .id("workspace-titlebar")
        .relative()
        .test_support()
        .flex_shrink_0()
        .child(
            TitleBar::new()
                .h(px(32.))
                .bg(compact::workspace(cx))
                .border_0()
                .when(window.is_fullscreen(), |bar| bar.pl(native_inset))
                .child(div().relative().flex_1().min_w_0().h_full().child(chrome)),
        )
        .when(show_switch, |bar| {
            bar.child(
                control_region("edit-target")
                    .test_support()
                    .absolute()
                    .left(switch_left)
                    .top_0()
                    .h_full()
                    .child(mode_switcher(view, &owner, modal, window, cx))
                    .when_some(
                        view.editor
                            .active_id()
                            .filter(|_| view.editor.is_setup_target()),
                        |bar, document| {
                            bar.child(
                                div()
                                    .absolute()
                                    .left(compact::rem(MODE_WIDTH / 2. - 20.))
                                    .top(compact::rem(8.))
                                    .child(crate::viewports::setup_preview_menu(
                                        owner.downgrade(),
                                        document,
                                        modal || view.editor.is_busy(),
                                    )),
                            )
                        },
                    ),
            )
        })
}

fn mode_switcher(
    view: &EditorView,
    owner: &Entity<EditorView>,
    modal: bool,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement {
    use gpui_kit::base::{Tab, Tabs, spring};

    const SEGMENT_WIDTH: f32 = (MODE_WIDTH - 6.) / 2.;
    const SEGMENT_STEP: f32 = SEGMENT_WIDTH + 2.;
    let token = view.editor.editing_context_token();
    let target = view.editor.edit_target();
    let setup = if target == EditTarget::SetupWeights {
        t!("timeline.setup_weights")
    } else {
        t!("workspace.mode_setup")
    };
    let name = view.editor.current_function_name();
    let destination = match target {
        EditTarget::Result => t!("workspace.result_read_only").into_owned(),
        EditTarget::Motion if view.editor.read_only_preview() => {
            t!("workspace.parent_read_only").into_owned()
        }
        EditTarget::Unavailable => t!("workspace.target_unavailable").into_owned(),
        _ => name.unwrap_or_else(|| t!("workspace.choose_target").into_owned()),
    };
    let modes = [
        (EditingContext::Modeling, "edit-setup", setup.into_owned()),
        (EditingContext::Animation, "edit-function", destination),
    ];
    let active = usize::from(!matches!(
        view.editor.edit_target(),
        EditTarget::Setup | EditTarget::SetupPreview | EditTarget::SetupWeights
    ));
    let disabled = modal || token.is_none();
    let owner = owner.downgrade();
    let foreground = cx.theme().foreground;
    let muted = cx.theme().muted_foreground;
    let dark = cx.theme().is_dark();
    let indicator_left = spring(
        "edit-mode-indicator",
        compact::scaled(2. + active as f32 * SEGMENT_STEP, cx),
        cx.theme().motion_tokens().spring_move,
        window,
        cx,
    );

    Tabs::new("edit-mode-tabs")
        .relative()
        .flex()
        .items_center()
        .w(compact::rem(MODE_WIDTH))
        .h(compact::rem(MODE_HEIGHT))
        .p(compact::rem(2.))
        .gap(compact::rem(2.))
        .rounded(compact::rem(compact::RADIUS))
        .border_0()
        .when(disabled, |tabs| tabs.opacity(0.5))
        .child(
            div()
                .absolute()
                .left(indicator_left)
                .top(compact::rem(2.))
                .w(compact::rem(SEGMENT_WIDTH))
                .h(compact::rem(20.))
                .rounded(compact::rem(2.))
                .bg(foreground.opacity(if dark { 0.08 } else { 0.07 })),
        )
        .children(
            modes
                .into_iter()
                .enumerate()
                .map(|(index, (context, id, label))| {
                    let selected = index == active;
                    let owner = owner.clone();
                    Tab::new(id)
                        .relative()
                        .flex_1()
                        .h_full()
                        .rounded(compact::rem(2.))
                        .text_xs()
                        .text_color(if selected { foreground } else { muted })
                        .font_weight(if selected {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::NORMAL
                        })
                        .selected(selected)
                        .disabled(disabled)
                        .min_w_0()
                        .accessibility_label(label.clone())
                        .set_position(index + 1, 2)
                        .when(!selected && !disabled, |tab| {
                            tab.cursor_pointer().hover(|style| {
                                style.bg(foreground.opacity(0.06)).text_color(foreground)
                            })
                        })
                        .child(
                            div()
                                .min_w_0()
                                .when(index == 0 && view.editor.is_setup_target(), |label| {
                                    label.pr(compact::rem(16.))
                                })
                                .truncate()
                                .child(label),
                        )
                        .when(index == 0 && !disabled, |tab| {
                            tab.child(view.setup_light.clone())
                        })
                        .on_click(move |event, w, cx| {
                            let Some(token) = token else { return };
                            let _ = owner.update(cx, |o, cx| {
                                if o.modal
                                    || !o.editor.editing_context_token_valid(token)
                                    || !o.prepare_property_inputs(token.document, w, cx)
                                {
                                    return;
                                }
                                // Keep arrow navigation for keyboard activation, but
                                // release the tab's focus after a pointer click.
                                if matches!(event, ClickEvent::Mouse(_)) {
                                    w.focus(&o.focus, cx);
                                }
                                // Clicking the active mode can reveal a closed Function Editor
                                // without restarting playback or leaving a read-only preview.
                                let open = context == EditingContext::Animation;
                                let target = o.editor.edit_target();
                                if (!open && target == EditTarget::Setup)
                                    || (open
                                        && !matches!(
                                            target,
                                            EditTarget::Setup
                                                | EditTarget::SetupPreview
                                                | EditTarget::SetupWeights
                                        ))
                                {
                                    if open {
                                        o.show_panel(PanelKind::FunctionEditor, w, cx);
                                    }
                                    return;
                                }
                                let result =
                                    o.editor.switch_viewport_context(token.document, context);
                                if open && result.is_ok() {
                                    o.show_panel(PanelKind::FunctionEditor, w, cx);
                                }
                                o.complete_edit(result, cx);
                            });
                        })
                }),
        )
}

/// Controls must not arm native window dragging or double-click zooming.
fn control_region(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(|_, _, cx| cx.stop_propagation())
}

fn render_project_select(
    view: &EditorView,
    modal: bool,
    width: Pixels,
    cx: &mut Context<EditorView>,
) -> impl IntoElement {
    let documents = view.editor.documents();
    let active_id = view.editor.active_id();
    let active = documents.iter().find(|doc| Some(doc.id) == active_id);
    let empty = active.is_none();
    let title = active
        .map(|doc| {
            doc.title
                .clone()
                .unwrap_or_else(|| t!("editor.untitled_project").into_owned())
        })
        .unwrap_or_else(|| t!("editor.project_empty").into_owned());
    let modified = active.is_some_and(|doc| doc.modified);
    let tooltip = active
        .and_then(|doc| doc.path.as_ref())
        .map(|path| path.display().to_string())
        .unwrap_or_else(|| title.clone());
    let [can_new, can_open, can_close] = [CommandId::New, CommandId::Open, CommandId::Close]
        .map(|id| !modal && view.editor.command_available(view.editor.command(id)));
    let recent_files = cx
        .global::<crate::settings::Settings>()
        .recent_files
        .paths
        .clone();
    let owner = cx.weak_entity();
    compact::button(Button::new("project-select"))
        .ghost()
        .h(compact::rem(24.))
        .w(width)
        .min_w_0()
        .icon(if empty {
            IconName::FolderOpen
        } else {
            IconName::File
        })
        .dropdown_caret(true)
        .accessibility_label(format!(
            "{}: {title}{}",
            t!("editor.select_project"),
            if modified {
                t!("editor.unsaved").into_owned()
            } else {
                String::new()
            }
        ))
        .tooltip(tooltip)
        .disabled(modal)
        .when(empty, |button| {
            button.text_color(cx.theme().muted_foreground)
        })
        .child(
            div()
                .id("project-select-title")
                .test_support()
                .flex_1()
                .min_w_0()
                .text_size(compact::rem(compact::BODY))
                .overflow_hidden()
                .text_ellipsis()
                .child(title),
        )
        .when(modified, |button| {
            button.child(
                div()
                    .id("project-select-modified")
                    .test_support()
                    .flex_shrink_0()
                    .size(compact::rem(5.))
                    .rounded_full()
                    .bg(crate::theme::modified(cx.theme())),
            )
        })
        .dropdown_menu(move |mut menu, window, cx| {
            menu = crate::ui::compact::menu(menu);
            menu = menu
                .min_w(compact::scaled(240., cx))
                .max_w(compact::scaled(360., cx))
                .scrollable(true);
            for document in &documents {
                let id = document.id;
                let active = Some(id) == active_id;
                let title = document
                    .title
                    .clone()
                    .unwrap_or_else(|| t!("editor.untitled_project").into_owned());
                let close_label = format!("{}: {title}", t!("editor.close_project"));
                let title = if document.modified {
                    format!("{title}{}", t!("editor.unsaved"))
                } else {
                    title
                };
                let path = document
                    .path
                    .as_ref()
                    .map(|path| path.display().to_string());
                let owner = owner.clone();
                let close_owner = owner.clone();
                menu = menu.item(
                    PopupMenuItem::element(move |_, cx| {
                        let close_owner = close_owner.clone();
                        div()
                            .id(SharedString::from(format!("project-select-{id:?}")))
                            .test_support()
                            .w(compact::scaled(280., cx))
                            .flex_shrink_1()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap(compact::rem(compact::PADDING))
                            .py(compact::rem(2.))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .truncate()
                                            .when(active, |label| {
                                                label.font_weight(FontWeight::SEMIBOLD)
                                            })
                                            .child(title.clone()),
                                    )
                                    .when_some(path.clone(), |labels, path| {
                                        labels.child(
                                            div()
                                                .truncate()
                                                .text_size(compact::rem(compact::CAPTION))
                                                .text_color(cx.theme().muted_foreground)
                                                .child(path),
                                        )
                                    }),
                            )
                            .child(
                                compact::button(Button::new(SharedString::from(format!(
                                    "project-item-close-{id:?}"
                                ))))
                                .ghost()
                                .icon(IconName::Close)
                                .accessibility_label(close_label.clone())
                                .tooltip(t!("editor.close_project"))
                                .on_click(
                                    move |_, window, cx| {
                                        cx.stop_propagation();
                                        window.dispatch_action(Box::new(Cancel), cx);
                                        _ = close_owner.update(cx, |view, cx| {
                                            if !view.modal {
                                                view.close_document(id, window, cx);
                                            }
                                        });
                                    },
                                ),
                            )
                    })
                    .icon(IconName::File)
                    .highlighted(active)
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| view.activate_document(id, window, cx));
                    }),
                );
            }
            if !documents.is_empty() {
                menu = menu.separator();
            }
            for (id, command, label, icon, enabled) in [
                (
                    "project-new",
                    CommandId::New,
                    t!("editor.new_project"),
                    IconName::Plus,
                    can_new,
                ),
                (
                    "project-open",
                    CommandId::Open,
                    t!("editor.open_project"),
                    IconName::FolderOpen,
                    can_open,
                ),
            ] {
                menu = menu.item(
                    PopupMenuItem::element(move |_, _| {
                        div().id(id).test_support().child(label.clone())
                    })
                    .icon(icon)
                    .action(Box::new(crate::actions::RunCommand::new(command)))
                    .disabled(!enabled),
                );
            }
            let recent_owner = owner.clone();
            let recent_files = recent_files.clone();
            menu = menu.submenu(t!("menu.open_recent"), window, cx, move |menu, _, cx| {
                let mut menu = compact::menu(menu)
                    .min_w(compact::scaled(240., cx))
                    .max_w(compact::scaled(360., cx))
                    .scrollable(true);
                if recent_files.is_empty() {
                    return menu
                        .item(PopupMenuItem::new(t!("menu.no_recent_files")).disabled(true));
                }
                for (index, path) in recent_files.iter().enumerate() {
                    let title = crate::menus::path_title(path);
                    let display_path = path.display().to_string();
                    let path = path.clone();
                    let owner = recent_owner.clone();
                    menu = menu.item(
                        PopupMenuItem::element(move |_, cx| {
                            div()
                                .id(SharedString::from(format!("project-recent-{index}")))
                                .test_support()
                                .w(compact::scaled(280., cx))
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .py(compact::rem(2.))
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .child(title.clone()),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_ellipsis()
                                        .text_size(compact::rem(compact::CAPTION))
                                        .text_color(cx.theme().muted_foreground)
                                        .child(display_path.clone()),
                                )
                        })
                        .icon(IconName::File)
                        .on_click(move |_, window, cx| {
                            _ = owner.update(cx, |view, cx| view.open_recent(&path, window, cx));
                        }),
                    );
                }
                let owner = recent_owner.clone();
                menu.separator().item(
                    PopupMenuItem::element(|_, _| {
                        div()
                            .id("project-clear-recent")
                            .test_support()
                            .child(t!("menu.clear_recent"))
                    })
                    .on_click(move |_, window, cx| {
                        _ = owner.update(cx, |view, cx| view.clear_recent(window, cx));
                    }),
                )
            });
            if active_id.is_some() {
                menu = menu.separator().item(
                    PopupMenuItem::element(|_, _| {
                        div()
                            .id("project-close")
                            .test_support()
                            .child(t!("editor.close_project"))
                    })
                    .icon(IconName::Close)
                    .action(Box::new(crate::actions::RunCommand::new(CommandId::Close)))
                    .disabled(!can_close),
                );
            }
            menu
        })
        .anchor(Anchor::TopLeft)
}
