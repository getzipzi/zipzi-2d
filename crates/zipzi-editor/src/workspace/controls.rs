use crate::{EditorView, t, ui::compact};
use gpui_kit::component::{
    Disableable, IconName,
    button::{Button, ButtonVariants},
    menu::{DropdownMenu, PopupMenu},
};
use gpui_kit::{prelude::*, *};
use zipzi_editor_core::{LayoutId, LayoutTemplate};

pub(super) fn render_more_menu(owner: &Entity<EditorView>, modal: bool) -> impl IntoElement {
    compact::button(Button::new("workspace-layout-menu"))
        .ghost()
        .icon(IconName::Ellipsis)
        .accessibility_label(t!("dock.layout_actions"))
        .tooltip(t!("dock.layout_actions"))
        .disabled(modal)
        .dropdown_menu({
            let owner = owner.downgrade();
            move |mut menu, window, cx| {
                let layout_owner = owner.clone();
                menu = compact::menu(menu)
                    .submenu(t!("dock.layouts"), window, cx, move |menu, _, cx| {
                        layout_menu(menu, layout_owner.clone(), cx)
                    })
                    .separator();
                let node = owner.upgrade().and_then(|view| {
                    let dock = view.read(cx).dock.as_ref()?;
                    dock.canvas_node(cx)
                });
                if let Some(node) = node {
                    menu = crate::docking::add_panel::menu(
                        menu,
                        owner.clone(),
                        node,
                        false,
                        window,
                        cx,
                    )
                    .separator();
                }
                let selected_theme = crate::theme::current(cx);
                let theme_owner = owner.clone();
                menu = menu.submenu(
                    t!("editor.color_theme"),
                    window,
                    cx,
                    move |mut menu, _, _| {
                        for choice in crate::theme::ColorTheme::ALL {
                            let owner = theme_owner.clone();
                            menu = menu.item(
                                gpui_kit::component::menu::PopupMenuItem::new(choice.label())
                                    .checked(choice == selected_theme)
                                    .on_click(move |_, _, cx| {
                                        if let Err(error) = crate::theme::set_preference(choice, cx)
                                        {
                                            _ = owner.update(cx, |owner, cx| {
                                                owner.set_edit_error(error.to_string(), cx);
                                            });
                                        }
                                    }),
                            );
                        }
                        menu
                    },
                );
                let scale = cx.global::<crate::settings::Settings>().ui_scale;
                let scale_owner = owner.clone();
                menu = menu.submenu(t!("editor.ui_scale"), window, cx, move |mut menu, _, _| {
                    for choice in crate::settings::UiScale::ALL {
                        let owner = scale_owner.clone();
                        menu = menu.item(
                            gpui_kit::component::menu::PopupMenuItem::new(choice.label())
                                .checked(choice == scale)
                                .on_click(move |_, window, cx| {
                                    let result = cx.update_global::<crate::settings::Settings, _>(
                                        |settings, _| settings.set_ui_scale(choice),
                                    );
                                    if let Err(error) = result {
                                        _ = owner.update(cx, |owner, cx| {
                                            owner.set_edit_error(error.to_string(), cx);
                                        });
                                        return;
                                    }
                                    crate::theme::change(crate::theme::current(cx), cx);
                                    window.refresh();
                                }),
                        );
                    }
                    menu
                });
                menu
            }
        })
        .anchor(Anchor::TopRight)
}

fn layout_menu(menu: PopupMenu, owner: WeakEntity<EditorView>, cx: &App) -> PopupMenu {
    use crate::docking::library::{LayoutAction, layout_name, show_layout_dialog};
    use gpui_kit::component::menu::PopupMenuItem;
    let Some(view) = owner.upgrade() else {
        return menu;
    };
    let active = view.read(cx).editor.layout_id();
    let mut menu = compact::menu(menu)
        .min_w(compact::scaled(210., cx))
        .max_w(compact::scaled(320., cx))
        .scrollable(true);
    let layouts = &cx.global::<crate::settings::Settings>().layouts;
    for id in [
        LayoutId::default(),
        LayoutId::BuiltIn(LayoutTemplate::Modeling),
    ]
    .into_iter()
    .chain(layouts.named.iter().map(|(id, _)| *id))
    {
        let key = SharedString::from(match id {
            LayoutId::BuiltIn(LayoutTemplate::Animation) => "layout-default".to_owned(),
            LayoutId::BuiltIn(LayoutTemplate::Modeling) => "layout-modeling".to_owned(),
            LayoutId::Named { id, .. } => format!("layout-{id}"),
        });
        let name = layout_name(id, cx);
        let owner = owner.clone();
        menu = menu.item(
            PopupMenuItem::element(move |_, _| {
                div()
                    .id(key.clone())
                    .test_support()
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .child(name.clone())
            })
            .checked(active == id)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |view, cx| {
                    if cx
                        .global::<crate::settings::Settings>()
                        .layouts
                        .contains(id)
                    {
                        view.switch_layout(id, window, cx);
                    }
                });
            }),
        );
    }
    menu = menu.separator();
    for (key, action) in [
        ("layout-save", LayoutAction::Save),
        ("layout-rename", LayoutAction::Rename),
        ("layout-delete", LayoutAction::Delete),
        ("layout-restore", LayoutAction::Restore),
    ] {
        if matches!(action, LayoutAction::Rename | LayoutAction::Delete)
            && matches!(active, LayoutId::BuiltIn(_))
        {
            continue;
        }
        if action == LayoutAction::Restore {
            menu = menu.separator();
        }
        let owner = owner.clone();
        menu = menu.item(
            PopupMenuItem::element(move |_, _| div().id(key).test_support().child(action.label()))
                .on_click(move |_, w, cx| {
                    let owner = owner.clone();
                    w.defer(cx, move |w, cx| {
                        show_layout_dialog(owner, active, action, w, cx)
                    });
                }),
        );
    }
    menu
}
