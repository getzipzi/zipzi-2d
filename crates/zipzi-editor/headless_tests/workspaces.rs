use super::setup;
use crate::docking::LayoutConfig;
use gpui_kit::component::dock::{DockPlacement, PanelId};
use gpui_kit::test::TestWindowExt;
use gpui_kit::{
    AppContext as _, InputEvent as _, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ScrollDelta, ScrollWheelEvent, TestAppContext, point, px,
};
use zipzi_editor_core::{CommandId, ToolId, WorkspaceKind};

#[gpui_kit::test]
fn timeline_dock_size_and_hidden_state_restore_in_new_windows(cx: &mut TestAppContext) {
    use crate::EditorView;
    use gpui_kit::{Bounds, WindowBounds, WindowOptions, size};
    use zipzi_editor_core::PanelKind;
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        let area = harness.view.read(cx).dock.as_ref().unwrap().area.clone();
        area.update(cx, |area, cx| {
            area.set_dock_size(DockPlacement::Bottom, px(330.), window, cx)
        });
        window.render_frame(cx);
        window.simulate_next_frame(cx);
    })
    .unwrap();
    let open = |cx: &mut gpui_kit::App| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(1100.), px(740.)),
                ))),
                ..crate::workspace::title_bar::window_options()
            },
            cx,
            |window, cx| cx.new(|cx| EditorView::new(window, cx)),
        )
        .unwrap()
    };
    let (second_window, second) = cx.update(open);
    cx.update_window(second_window, |_, window, cx| {
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        let dock = second.read(cx).dock.as_ref().unwrap();
        assert!(dock.contains(PanelKind::AnimationTimeline, cx));
        assert_eq!(
            dock.area.read(cx).dock_size(DockPlacement::Bottom),
            Some(px(330.))
        );
        second.update(cx, |view, cx| {
            view.dismiss_welcome(window, cx);
            view.run_command(CommandId::AnimationTimeline, window, cx)
        });
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        assert!(
            !second
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .contains(PanelKind::AnimationTimeline, cx)
        );
    })
    .unwrap();
    let (third_window, third) = cx.update(open);
    cx.update_window(third_window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(third.read(cx).editor.workspace(), WorkspaceKind::Animation);
        assert!(
            !third
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .contains(PanelKind::AnimationTimeline, cx)
        );
        assert!(window.try_find("animation-timeline").is_none());
        third.update(cx, |view, cx| {
            view.dismiss_welcome(window, cx);
            view.run_command(CommandId::AnimationTimeline, window, cx)
        });
        window.render_frame(cx);
        assert!(window.find("animation-timeline").visible());
    })
    .unwrap();
}

#[gpui_kit::test]
fn switching_uses_distinct_viewport_types_and_keeps_document_and_modeling_tool(
    cx: &mut TestAppContext,
) {
    let harness = setup(cx);
    let (document, canvas) = harness.view.read_with(cx, |view, _| {
        (
            view.editor.active_id(),
            view.dock.as_ref().unwrap().active_viewport().entity_id(),
        )
    });
    cx.update_window(harness.window, |_, window, cx| {
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::GlueTool, window, cx)
        });
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        assert!(window.try_find("tool_select").is_none());
        assert!(window.try_find("tool_glue").is_none());
        assert!(window.try_find("tool_generate_mesh").is_none());
        assert!(window.try_find("tool_hand").is_none());
        assert!(window.try_find("animation-timeline").is_some());
        assert!(window.try_find("AnimationMotions").is_some());
        assert!(window.try_find("properties-panel").is_some());
        assert!(window.try_find("animation-open-parameters").is_none());
        let motions = window.find("AnimationMotions").bounds();
        let expressions = window.find("AnimationExpressions").bounds();
        let info = window.find("properties-panel").bounds();
        let canvas_bounds = window.find("canvas-body").bounds();
        let playback = window.find("animation-timeline").bounds();
        assert!(playback.left() <= motions.left());
        assert!(playback.right() >= info.right());
        assert!(info.bottom() <= playback.top());
        assert!(canvas_bounds.bottom() <= playback.top());
        assert!(motions.bottom() <= expressions.top());
        assert!(
            window.find("AnimationMotions").visible()
                && window.find("AnimationExpressions").visible()
        );
        assert!(motions.right() <= canvas_bounds.left());
        assert!(info.left() >= canvas_bounds.right());
        harness.view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let tree = dock.area.read(cx).layout(DockPlacement::Center).unwrap();
            assert!(
                tree.find_panel_node(PanelId::from(dock.properties.entity_id()))
                    .is_some()
            );
            assert!(dock.area.read(cx).layout(DockPlacement::Right).is_none());
        });
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.workspace(), WorkspaceKind::Animation);
            assert_eq!(view.editor.active_id(), document);
            assert_eq!(view.editor.document_count(), 1);
            assert_ne!(
                view.dock.as_ref().unwrap().active_viewport().entity_id(),
                canvas
            );
            assert!(view.modeling_frame().is_none());
            assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
        });
        window.click("animation-play-pause", cx);
        window.press("space", cx);
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
        assert!(window.try_find("animation-timeline").is_none());
        assert!(window.try_find("tool_select").is_some());
        harness.view.read_with(cx, |view, _| {
            assert_eq!(view.editor.workspace(), WorkspaceKind::Modeling);
            assert_eq!(view.editor.active_id(), document);
            assert_eq!(view.editor.active_tool(), ToolId::Glue);
            assert_eq!(
                view.dock.as_ref().unwrap().active_viewport().entity_id(),
                canvas
            );
            assert!(!view.editor.document().unwrap().modified());
            assert!(view.edit_error.is_none(), "{:?}", view.edit_error);
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn project_select_restores_mode_tools_and_layout(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let second = cx
        .update_window(harness.window, |_, window, cx| {
            let first = harness.view.read(cx).editor.active_id().unwrap();
            harness.view.update(cx, |view, cx| {
                view.run_command(CommandId::GlueTool, window, cx)
            });
            harness
                .view
                .update(cx, |view, cx| view.run_command(CommandId::New, window, cx));
            let second = harness.view.read(cx).editor.active_id().unwrap();
            assert_ne!(first, second);
            window.click("workspace-animation", cx);
            window.render_frame(cx);
            window.click("project-select", cx);
            window.click(format!("project-select-{first:?}"), cx);
            window.render_frame(cx);
            harness.view.read_with(cx, |view, _| {
                assert_eq!(view.editor.workspace(), WorkspaceKind::Modeling);
                assert_eq!(view.editor.active_tool(), ToolId::Glue);
            });
            assert!(window.try_find("tool_glue").is_some());
            assert!(window.try_find("tool_select").is_some());
            assert!(window.try_find("animation-timeline").is_none());
            second
        })
        .unwrap();
    cx.run_until_parked();
    cx.update_window(harness.window, |_, window, cx| {
        let first = harness.view.read(cx).editor.active_id().unwrap();
        window.click("project-select", cx);
        window.click(format!("project-select-{second:?}"), cx);
        window.render_frame(cx);
        assert_eq!(
            harness.view.read(cx).editor.workspace(),
            WorkspaceKind::Animation
        );
        assert!(window.try_find("AnimationMotions").is_some());
        assert!(window.try_find("animation-timeline").is_some());
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::Close, window, cx)
        });
        window.render_frame(cx);
        assert_eq!(harness.view.read(cx).editor.active_id(), Some(first));
        assert_eq!(
            harness.view.read(cx).editor.workspace(),
            WorkspaceKind::Modeling
        );
        assert!(window.try_find("tool_glue").is_some());
        assert!(window.try_find("tool_select").is_some());
        assert!(window.try_find("animation-timeline").is_none());
    })
    .unwrap();
}

#[gpui_kit::test]
fn middle_button_and_trackpad_pan_both_workspaces_and_hand_tool_only_pans_modeling(
    cx: &mut TestAppContext,
) {
    let harness = setup(cx);
    for workspace in [WorkspaceKind::Modeling, WorkspaceKind::Animation] {
        cx.update_window(harness.window, |_, window, cx| {
            harness
                .view
                .update(cx, |view, cx| view.switch_workspace(workspace, window, cx));
            window.render_frame(cx);
            let initial_pan = harness.view.read_with(cx, |view, _| view.editor.view().pan);
            let from = window.find("canvas-body").bounds().center();
            window.dispatch_event(
                MouseDownEvent {
                    button: MouseButton::Middle,
                    position: from,
                    modifiers: Default::default(),
                    click_count: 1,
                    first_mouse: false,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(
                MouseMoveEvent {
                    position: from + point(px(40.), px(20.)),
                    pressed_button: Some(MouseButton::Middle),
                    modifiers: Default::default(),
                }
                .to_platform_input(),
                cx,
            );
            window.dispatch_event(
                MouseUpEvent {
                    button: MouseButton::Middle,
                    position: from + point(px(40.), px(20.)),
                    modifiers: Default::default(),
                    click_count: 1,
                }
                .to_platform_input(),
                cx,
            );
            window.render_frame(cx);
            window.dispatch_event(
                ScrollWheelEvent {
                    position: from,
                    delta: ScrollDelta::Pixels(point(px(10.), px(-5.))),
                    ..Default::default()
                }
                .to_platform_input(),
                cx,
            );
            let navigated = zipzi_editor_core::ViewportPoint {
                x: initial_pan.x + 50.,
                y: initial_pan.y + 15.,
            };
            assert_eq!(harness.view.read(cx).editor.view().pan, navigated);
            window.hover("canvas-body", cx);
            window.press("h", cx);
            window.render_frame(cx);
            let from = window.find("canvas-body").bounds().center();
            window.drag(from, from + point(px(12.), px(8.)), cx);
            harness.view.read_with(cx, |view, _| {
                assert_eq!(
                    view.editor.view().pan,
                    if workspace == WorkspaceKind::Modeling {
                        zipzi_editor_core::ViewportPoint {
                            x: navigated.x + 12.,
                            y: navigated.y + 8.,
                        }
                    } else {
                        navigated
                    }
                );
                assert_eq!(view.editor.document().unwrap().history_lengths(), (0, 0));
                assert!(!view.editor.document().unwrap().modified());
            });
        })
        .unwrap();
    }
}

#[gpui_kit::test]
fn old_pan_and_wheel_callbacks_cannot_continue_after_switching(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let initial_zoom = harness
        .view
        .read_with(cx, |view, _| view.editor.view().zoom);
    cx.update_window(harness.window, |_, window, cx| {
        let from = window.find("canvas-body").bounds().center();
        window.dispatch_event(
            ScrollWheelEvent {
                position: from,
                delta: ScrollDelta::Lines(point(0., 4.)),
                ..Default::default()
            }
            .to_platform_input(),
            cx,
        );
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx);
            view.run_command(CommandId::ModelingWorkspace, window, cx);
        });
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        assert_eq!(harness.view.read(cx).editor.view().zoom, initial_zoom);
        let from = window.find("canvas-body").bounds().center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Middle,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::AnimationWorkspace, window, cx)
        });
        window.render_frame(cx);
        let initial_pan = harness.view.read(cx).editor.view().pan;
        window.dispatch_event(
            MouseMoveEvent {
                position: from + point(px(100.), px(20.)),
                pressed_button: Some(MouseButton::Middle),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(harness.view.read(cx).editor.view().pan, initial_pan);
    })
    .unwrap();
}

#[gpui_kit::test]
fn layouts_are_independent_and_pending_reset_captures_its_workspace(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let store = harness.view.read_with(cx, |_, cx| {
        cx.global::<crate::settings::Settings>().store.clone()
    });
    let mesh = harness.view.read_with(cx, |view, _| {
        PanelId::from(view.dock.as_ref().unwrap().part_tree.entity_id())
    });
    cx.update_window(harness.window, |_, window, cx| {
        window.simulate_next_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::PartsTree, window, cx)
        });
        window.render_frame(cx);
        assert!(
            harness
                .view
                .read(cx)
                .dock
                .as_ref()
                .unwrap()
                .area
                .read(cx)
                .panel(mesh)
                .is_none()
        );
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::ResetLayout, window, cx)
        });
        // Switch before the reset's measurement callback. It must not write
        // the Modeling layout into the Animation config (or vice versa).
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::ModelingWorkspace, window, cx)
        });
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        harness.view.read_with(cx, |view, cx| {
            assert!(
                view.dock
                    .as_ref()
                    .unwrap()
                    .area
                    .read(cx)
                    .panel(mesh)
                    .is_none()
            );
            assert!(view.edit_error.is_none(), "{:?}", view.edit_error);
        });
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        harness.view.read_with(cx, |view, cx| {
            let area = view.dock.as_ref().unwrap().area.read(cx);
            assert!(area.layout(DockPlacement::Left).is_none());
            crate::docking::validate_layout(&area.dump(cx), WorkspaceKind::Animation).unwrap();
        });
    })
    .unwrap();
    let modeling = store
        .read::<LayoutConfig>("layout-modeling.json")
        .unwrap()
        .unwrap();
    let animation = store
        .read::<LayoutConfig>("layout-animation.json")
        .unwrap()
        .unwrap();
    assert_eq!(modeling.workspace, WorkspaceKind::Modeling);
    assert_eq!(animation.workspace, WorkspaceKind::Animation);
    crate::docking::validate_layout(&modeling.layout, WorkspaceKind::Modeling).unwrap();
    crate::docking::validate_layout(&animation.layout, WorkspaceKind::Animation).unwrap();
    assert_ne!(modeling.layout, animation.layout);
    assert!(!store.root().join("layout.json").exists());
}

#[gpui_kit::test]
fn invalid_animation_layout_falls_back_without_resetting_modeling(cx: &mut TestAppContext) {
    let harness = setup(cx);
    let store = harness.view.read_with(cx, |_, cx| {
        cx.global::<crate::settings::Settings>().store.clone()
    });
    std::fs::write(store.root().join("layout-animation.json"), "{").unwrap();
    // The retired layout is ignored, even when malformed.
    std::fs::write(store.root().join("layout.json"), "{").unwrap();
    cx.update_window(harness.window, |_, window, cx| {
        window.simulate_next_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::PartsTree, window, cx)
        });
        window.render_frame(cx);
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        assert!(harness.view.read(cx).edit_error.is_some());
        assert!(window.try_find("animation-timeline").is_some());
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
        harness.view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            assert!(
                dock.area
                    .read(cx)
                    .panel(PanelId::from(dock.part_tree.entity_id()))
                    .is_none()
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn workspace_and_layout_restore_in_a_new_window_and_transport_fits_small_windows(
    cx: &mut TestAppContext,
) {
    use gpui_kit::{Bounds, WindowBounds, WindowOptions, size};
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.simulate_next_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::PartsTree, window, cx)
        });
        window.render_frame(cx);
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        harness.view.update(cx, |view, cx| {
            view.dock.as_ref().unwrap().show(
                zipzi_editor_core::PanelKind::AnimationPhysics,
                None,
                window,
                cx,
            );
            view.run_command(CommandId::Expressions, window, cx);
        });
        window.render_frame(cx);
        window.simulate_next_frame(cx);
    })
    .unwrap();
    let (window, view) = cx.update(|cx| {
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(0.), px(0.)),
                    size(px(640.), px(480.)),
                ))),
                ..crate::workspace::title_bar::window_options()
            },
            cx,
            |window, cx| cx.new(|cx| crate::EditorView::new(window, cx)),
        )
        .unwrap()
    });
    cx.update_window(window, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).editor.workspace(), WorkspaceKind::Animation);
        view.update(cx, |view, cx| view.dismiss_welcome(window, cx));
        view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let area = dock.area.read(cx);
            assert!(
                area.panel(PanelId::from(
                    dock.animation_inspectors[&zipzi_editor_core::PanelKind::AnimationPhysics]
                        .entity_id()
                ))
                .is_some()
            );
            assert!(
                area.panel(PanelId::from(dock.animation_expressions.entity_id()))
                    .is_none()
            );
            crate::docking::validate_layout(&area.dump(cx), WorkspaceKind::Animation).unwrap();
            assert!(
                crate::docking::validate_layout(&area.dump(cx), WorkspaceKind::Modeling).is_err()
            );
        });
        for id in [
            "workspace-modeling",
            "workspace-animation",
            "animation-play-pause",
        ] {
            let button = window.find(id);
            assert!(button.visible());
            assert!(button.bounds().right() <= px(640.));
            assert!(button.bounds().bottom() <= px(480.));
        }
        window.click("workspace-modeling", cx);
        window.render_frame(cx);
        view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            assert!(
                dock.area
                    .read(cx)
                    .panel(PanelId::from(dock.part_tree.entity_id()))
                    .is_none()
            );
            assert!(
                dock.area
                    .read(cx)
                    .panel(PanelId::from(dock.parameters.entity_id()))
                    .is_some()
            );
        });
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        view.update(cx, |view, cx| {
            view.run_command(CommandId::ResetLayout, window, cx)
        });
        window.render_frame(cx);
        window.simulate_next_frame(cx);
        view.read_with(cx, |view, cx| {
            let dock = view.dock.as_ref().unwrap();
            let area = dock.area.read(cx);
            assert!(
                area.panel(PanelId::from(
                    dock.animation_inspectors[&zipzi_editor_core::PanelKind::AnimationPhysics]
                        .entity_id()
                ))
                .is_some()
            );
            assert!(
                area.panel(PanelId::from(dock.animation_expressions.entity_id()))
                    .is_some()
            );
            assert!(
                area.panel(PanelId::from(dock.properties.entity_id()))
                    .is_some()
            );
        });
    })
    .unwrap();
}

#[gpui_kit::test]
fn modal_blocks_space_workspace_switch_and_clears_pan_capture(cx: &mut TestAppContext) {
    use gpui_kit::component::WindowExt;
    let harness = setup(cx);
    cx.update_window(harness.window, |_, window, cx| {
        window.click("workspace-animation", cx);
        window.render_frame(cx);
        let from = window.find("canvas-body").bounds().center();
        window.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Middle,
                position: from,
                modifiers: Default::default(),
                click_count: 1,
                first_mouse: false,
            }
            .to_platform_input(),
            cx,
        );
        window.render_frame(cx);
        window.open_dialog(cx, |dialog, _, _| dialog.title("Modal"));
        window.render_frame(cx);
        window.press("space", cx);
        harness.view.update(cx, |view, cx| {
            view.run_command(CommandId::ModelingWorkspace, window, cx)
        });
        assert_eq!(
            harness.view.read(cx).editor.workspace(),
            WorkspaceKind::Animation
        );
        window.close_dialog(cx);
        window.render_frame(cx);
        let initial_pan = harness.view.read(cx).editor.view().pan;
        window.dispatch_event(
            MouseMoveEvent {
                position: from + point(px(100.), px(20.)),
                pressed_button: Some(MouseButton::Middle),
                modifiers: Default::default(),
            }
            .to_platform_input(),
            cx,
        );
        assert_eq!(harness.view.read(cx).editor.view().pan, initial_pan);
    })
    .unwrap();
}
