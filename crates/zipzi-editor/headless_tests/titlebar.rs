use super::setup;
use gpui_kit::{
    AppContext as _, BorrowAppContext as _, TestAppContext, point, px, size, test::TestWindowExt,
};
use zipzi_editor_core::CommandId;

#[gpui_kit::test]
fn titlebar_combines_projects_and_more(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        let title = window.find("workspace-titlebar").bounds();
        let project = window.find("project-select").bounds();
        let more = window.find("workspace-layout-menu").bounds();
        let drag = window.find("window-titlebar-drag-region").bounds();
        assert_eq!(title.top(), px(0.));
        assert_eq!(window.find("edit-setup").label(), Some("Setup"));
        assert_eq!(window.find("edit-function").label(), Some("Choose target"));
        assert_eq!(window.find("edit-target").bounds().size.width, px(248.));
        if cfg!(target_os = "macos") {
            assert!(
                project.left() >= px(80.),
                "project must clear traffic lights"
            );
        } else {
            assert!(project.left() >= window.find("application-menu").bounds().right());
        }
        assert!(title.contains(&project.origin));
        assert!(project.right() <= drag.left());
        assert!(drag.size.width >= px(12.));
        assert!(window.try_find("workspace-switcher").is_none());
        assert!(drag.right() <= more.left() + px(0.5));
        assert!(more.right() <= title.right());
        assert!(title.bottom() <= window.find("dock-area").bounds().top());
        assert!(window.try_find("workspace-top-bar").is_none());
        assert!(window.try_find("project-new-or-open").is_none());

        window.toggle_fullscreen();
        window.render_frame(cx);
        if cfg!(target_os = "macos") {
            assert!(window.find("project-select").bounds().left() < project.left());
        }
        window.toggle_fullscreen();
        window.render_frame(cx);
        assert_eq!(
            window.find("project-select").bounds().left(),
            project.left()
        );
    })
    .unwrap();
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn inline_application_menu_replaces_project_bar_until_dismissed(cx: &mut TestAppContext) {
    use crate::settings::{Settings, UiScale};
    use gpui_kit::component::ThemeMode;

    let harness = setup(cx);
    for width in [800., 1100.] {
        cx.simulate_window_resize(harness.window, size(px(width), px(740.)));
        for scale in UiScale::ALL {
            let original_focus = cx
                .update_window(harness.window, |_, window, cx| {
                    cx.update_global::<Settings, _>(|settings, _| {
                        settings.set_ui_scale(scale).unwrap()
                    });
                    crate::theme::change(ThemeMode::Dark, cx);
                    window.refresh();
                    window.render_frame(cx);
                    let project = window.find("project-select").bounds();
                    let more = window.find("workspace-layout-menu").bounds();
                    window.click("application-menu", cx);
                    assert!(window.try_find("application-menu").is_none());
                    assert!(window.try_find("project-select").is_none());
                    assert!(window.try_find("popup-menu").is_none());
                    let bar = window.find("application-menu-bar").bounds();
                    assert!(bar.right() <= more.left(), "scale={scale:?}, width={width}");
                    assert_eq!(window.find("workspace-layout-menu").bounds(), more);
                    let count = cx.get_menus().unwrap().len();
                    let mut previous_right = bar.left();
                    for index in 0..count {
                        let entry = window.find(("application-menu-entry", index)).bounds();
                        assert!(entry.left() >= previous_right);
                        assert_eq!(entry.center().y, bar.center().y);
                        previous_right = entry.right();
                    }
                    window.press("escape", cx);
                    assert!(window.try_find("application-menu-items").is_none());
                    assert_eq!(window.find("project-select").bounds(), project);

                    window.click("application-menu", cx);
                    crate::workspace::choose_layout(window, "layout-modeling", cx);
                    assert!(window.try_find("application-menu-items").is_none());
                    assert!(window.find("project-select").visible());

                    let original_focus = window.focused(cx);
                    window.click("application-menu", cx);
                    for index in [1usize, 2] {
                        window.hover(("application-menu-entry", index), cx);
                        window.render_frame(cx);
                        assert!(
                            window
                                .within(("application-menu-item", index))
                                .find("popup-menu")
                                .visible()
                        );
                    }
                    assert!(window.try_find("project-select").is_none());
                    window.press("escape", cx);
                    original_focus
                })
                .unwrap();
            cx.run_until_parked();
            cx.update_window(harness.window, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find("popup-menu").is_none());
                assert!(window.find("project-select").visible());
                assert_eq!(window.focused(cx), original_focus);

                window.click("application-menu", cx);
                window.hover(("application-menu-entry", 1usize), cx);
                crate::workspace::choose_layout(window, "layout-modeling", cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.update_window(harness.window, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find("popup-menu").is_none());
                assert!(window.try_find("application-menu-items").is_none());
                assert!(window.find("application-menu").visible());
                assert!(window.find("project-select").visible());
            })
            .unwrap();
        }
    }
}

#[cfg(not(target_os = "macos"))]
#[gpui_kit::test]
fn application_menu_view_shows_shortcuts_without_scrolling(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let height = px(420.);
    cx.simulate_window_resize(harness.window, size(px(800.), height));
    cx.update_window(harness.window, |_, window, cx| {
        let menus = cx.get_menus().unwrap();
        let view = menus.iter().position(|menu| menu.name == "View").unwrap();
        let color_theme = menus[view]
            .items
            .iter()
            .position(|item| {
                matches!(item, gpui_kit::OwnedMenuItem::Submenu(menu) if menu.name == "Color Theme")
            })
            .unwrap();
        let shortcuts = ["Keyboard Shortcuts", "Reset Shortcuts"].map(|label| {
            menus[view]
                .items
                .iter()
                .position(|item| {
                    matches!(item, gpui_kit::OwnedMenuItem::Action { name, .. } if name == label)
                })
                .unwrap()
        });

        window.click("application-menu", cx);
        window.hover(("application-menu-entry", view), cx);
        window.render_frame(cx);
        let popup = window.find("popup-menu").bounds();
        assert!(popup.top() >= px(0.) && popup.bottom() <= height);
        let menu = window.within("popup-menu");
        assert!(menu.find(color_theme).visible());
        for index in shortcuts {
            let item = menu.find(index);
            assert!(item.visible());
            assert!(item.bounds().bottom() <= popup.bottom());
        }
    })
    .unwrap();
}

#[gpui_kit::test]
fn project_menu_switches_closes_and_does_not_trigger_window_drag(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let [first, second, third] = cx
        .update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                let first = view.editor.active_id().unwrap();
                let [second, third] = std::array::from_fn(|_| {
                    view.run_command(CommandId::New, window, cx);
                    view.editor.active_id().unwrap()
                });
                [first, second, third]
            })
        })
        .unwrap();
    for id in [first, second] {
        cx.update_window(harness.window, |_, window, cx| {
            window.click("project-select", cx);
            window.click(format!("project-select-{id:?}"), cx);
        })
        .unwrap();
        cx.run_until_parked();
        assert_eq!(
            harness
                .view
                .read_with(cx, |view, _| view.editor.active_id()),
            Some(id)
        );
    }
    cx.update_window(harness.window, |_, window, cx| {
        window.click("project-select", cx);
        let first_close = window.find(format!("project-item-close-{first:?}"));
        let second_close = window.find(format!("project-item-close-{second:?}"));
        assert!(first_close.visible() && second_close.visible());
        assert_eq!(first_close.bounds().right(), second_close.bounds().right());
        window.click(format!("project-item-close-{third:?}"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        assert_eq!(harness.view.read(cx).editor.active_id(), Some(second));
        assert_eq!(harness.view.read(cx).editor.document_count(), 2);

        window.click("project-select", cx);
        assert!(
            window
                .try_find(format!("project-select-{third:?}"))
                .is_none()
        );
        window.click(format!("project-item-close-{second:?}"), cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.try_find("popup-menu").is_none());
        assert_eq!(harness.view.read(cx).editor.document_count(), 1);
        assert_eq!(harness.view.read(cx).editor.active_id(), Some(first));
        let runtime = harness.view.read(cx).editor.runtime_host();
        assert_eq!(
            runtime
                .read()
                .session_catalog(runtime.client_id())
                .unwrap()
                .len(),
            1
        );
        assert!(!harness.view.read(cx).editor.exiting());
    })
    .unwrap();
    for id in [
        "project-select",
        "workspace-layout-menu",
        "edit-setup",
        "edit-function",
    ] {
        cx.update_window(harness.window, |_, window, cx| {
            // TestWindow panics if a control arms TitleBar's window drag handler.
            let from = window.find(id).bounds().center();
            window.drag(from, from + point(px(20.), px(0.)), cx);
            window.press("escape", cx);
        })
        .unwrap();
        cx.run_until_parked();
    }
}

#[gpui_kit::test]
fn many_projects_fit_at_minimum_width_and_every_ui_scale(cx: &mut TestAppContext) {
    use crate::settings::{Settings, UiScale};
    use gpui_kit::component::ThemeMode;
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            for _ in 0..16 {
                view.editor.new_document().unwrap();
            }
            view.refresh_document(window, cx);
        });
    })
    .unwrap();
    for width in [800., 1100.] {
        cx.simulate_window_resize(harness.window, size(px(width), px(740.)));
        for scale in UiScale::ALL {
            cx.update_window(harness.window, |_, window, cx| {
                cx.update_global::<Settings, _>(|settings, _| {
                    settings.set_ui_scale(scale).unwrap()
                });
                crate::theme::change(ThemeMode::Dark, cx);
                window.refresh();
                window.render_frame(cx);
                let title = window.find("workspace-titlebar").bounds();
                let drag = window.find("window-titlebar-drag-region").bounds();
                let project = window.find("project-select").bounds();
                let more = window.find("workspace-layout-menu").bounds();
                assert!(window.find("project-select").visible());
                assert!(project.size.width >= px(100.));
                assert!(
                    project.right() <= drag.left(),
                    "project={project:?}, drag={drag:?}, scale={scale:?}, width={width}"
                );
                assert!(drag.size.width + px(0.5) >= px(12. * scale.factor()));
                assert!(window.try_find("workspace-switcher").is_none());
                assert!(drag.right() <= more.left() + px(0.5));
                assert!(more.right() <= title.right());
                assert_eq!(title.size.width, px(width));
                let modes = window.find("edit-target").bounds();
                let setup = window.find("edit-setup").bounds();
                let function = window.find("edit-function").bounds();
                assert!((title.center().x - modes.center().x).abs() <= px(0.5));
                assert_eq!(title.center().y, modes.center().y);
                assert!(project.right() <= modes.left() && modes.right() <= more.left());
                assert!(setup.right() <= function.left());
                assert!((setup.size.width - function.size.width).abs() <= px(1.));
            })
            .unwrap();
        }
    }
}

#[gpui_kit::test]
fn project_select_creates_and_opens_from_an_empty_window(cx: &mut TestAppContext) {
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::Close, window, cx)
        });
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).editor.document_count(), 0);
        assert!(window.find("project-select").visible());
        assert_ne!(window.find("project-select").disabled(), Some(true));
        assert!(window.try_find("project-select-modified").is_none());
        window.click("project-select", cx);
        assert!(window.try_find("project-close").is_none());
        window.click("project-new", cx);
    })
    .unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        assert_eq!(harness.view.read(cx).editor.document_count(), 1);
        window.click("project-select", cx);
        window.click("project-close", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).editor.document_count(), 0);
        window.click("project-select", cx);
        window.click("project-open", cx);
    })
    .unwrap();
    assert!(cx.did_prompt_for_paths());
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("project-select").visible());
        assert!(!harness.view.read(cx).modal);
        assert_eq!(harness.view.read(cx).editor.document_count(), 0);
    })
    .unwrap();
}

#[gpui_kit::test]
fn project_select_opens_and_clears_recent_projects(cx: &mut TestAppContext) {
    use crate::settings::Settings;

    let harness = setup(cx);
    let project = harness._config_dir.path().join("recent.zipzi");
    let mut session = crate::test_fixture::fixture_session(
        &uuid::Uuid::new_v4().to_string(),
        zipzi_core::Canvas::new(42., 42., Default::default(), 1.),
    )
    .unwrap();
    crate::test_fixture::save_fixture(&mut session, &project).unwrap();
    let missing = harness._config_dir.path().join("missing.zipzi");

    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.record_recent_file(project.clone(), cx);
            view.record_recent_file(missing.clone(), cx);
        });
        window.render_frame(cx);
        window.click("project-select", cx);
        assert!(window.try_find("project-recent-0").is_none());
        window.within("popup-menu").hover(4usize, cx);
        window.click("project-recent-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        assert!(
            !cx.global::<Settings>()
                .recent_files
                .paths
                .contains(&missing)
        );
        assert!(
            harness
                .view
                .read(cx)
                .feedback
                .error
                .as_ref()
                .unwrap()
                .contains("missing.zipzi")
        );
        window.render_frame(cx);
        window.click("project-select", cx);
        window.within("popup-menu").hover(4usize, cx);
        window.click("project-recent-0", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        assert_eq!(harness.view.read(cx).editor.document_count(), 2);
        window.render_frame(cx);
        window.click("project-select", cx);
        window.within("popup-menu").hover(5usize, cx);
        window.click("project-clear-recent", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        assert!(cx.global::<Settings>().recent_files.is_empty());
        window.render_frame(cx);
        window.click("project-select", cx);
        window.within("popup-menu").hover(5usize, cx);
        assert!(window.try_find("project-recent-0").is_none());
        assert!(window.try_find("project-clear-recent").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn closing_modified_inactive_project_preserves_the_active_project(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let (modified, active) = cx
        .update_window(harness.window, |_, window, cx| {
            harness.view.update(cx, |view, cx| {
                view.editor
                    .execute(zipzi_editor_core::EditorCommand::CreateParameter(
                        zipzi_editor_core::NewParameter {
                            name: "Test".into(),
                            runtime_id: "ParamTest".into(),
                            minimum: -1.,
                            maximum: 1.,
                            default_value: 0.,
                            ..Default::default()
                        },
                    ))
                    .unwrap();
                view.redraw(cx);
            });
            window.render_frame(cx);
            assert!(harness.view.read(cx).editor.document().unwrap().modified());
            assert!(window.find("project-select-modified").visible());
            let modified = harness.view.read(cx).editor.active_id().unwrap();
            harness
                .view
                .update(cx, |view, cx| view.run_command(CommandId::New, window, cx));
            let active = harness.view.read(cx).editor.active_id().unwrap();
            window.render_frame(cx);
            window.click("project-select", cx);
            window.click(format!("project-item-close-{modified:?}"), cx);
            (modified, active)
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        assert!(harness.view.read(cx).modal);
        assert_eq!(harness.view.read(cx).editor.active_id(), Some(active));
        assert_eq!(harness.view.read(cx).editor.document_count(), 2);
        let runtime = harness.view.read(cx).editor.runtime_host();
        let sessions = runtime.read().session_catalog(runtime.client_id()).unwrap();
        assert_eq!(sessions.len(), 2);
        assert!(sessions.iter().any(|session| session.dirty));
        window.click("project-select", cx);
        assert!(window.try_find("popup-menu").is_none());
    })
    .unwrap();
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        window.render_frame(cx);
        let view = harness.view.read(cx);
        assert!(!view.modal);
        assert_eq!(view.editor.active_id(), Some(active));
        assert!(
            view.editor
                .documents()
                .iter()
                .any(|doc| doc.id == modified && doc.modified)
        );
        assert!(!view.editor.exiting());
        window.click("project-select", cx);
        window.click(format!("project-item-close-{modified:?}"), cx);
    })
    .unwrap();
    cx.simulate_prompt_answer("Discard and Close");
    cx.run_until_parked();
    harness.view.update(cx, |view, _| {
        assert!(!view.modal);
        assert_eq!(view.editor.active_id(), Some(active));
        assert_eq!(view.editor.document_count(), 1);
        let host = view.editor.runtime_host();
        assert_eq!(
            host.read().session_catalog(host.client_id()).unwrap().len(),
            1
        );
        view.editor.attach_resident_sessions().unwrap();
        assert_eq!(view.editor.document_count(), 1);
        assert!(!view.editor.exiting());
    });
}
